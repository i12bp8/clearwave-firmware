// SPDX-License-Identifier: Apache-2.0
//! Versioned, fixed-size settings records. Only committed controls are encoded.
//! The host owns the two independent pages and the write permission boundary.
use super::{ChannelCatalog, Ui};

pub type Page = [u8; 256];
const MAGIC: &[u8; 4] = b"CWP1";
const CRC: usize = 252;
const PINS: usize = 32;
const HISTORY: usize = 162;
const CHECKPOINT: usize = 246;

pub trait Pages {
    fn read(&self, index: usize) -> Page;
    /// Replace exactly one inactive page. A failed operation is never retried.
    fn replace(&mut self, index: usize, page: &Page) -> bool;
}

#[derive(Debug, PartialEq, Eq)]
pub enum Save {
    Unchanged,
    Saved(usize),
    Failed,
}

fn crc(bytes: &[u8]) -> u32 {
    let mut sum = !0u32;
    for b in bytes {
        sum ^= u32::from(*b);
        for _ in 0..8 {
            sum = (sum >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(sum & 1));
        }
    }
    !sum
}
fn word(p: &Page, at: usize) -> u32 {
    u32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]])
}
fn valid(p: &Page) -> bool {
    &p[..4] == MAGIC
        && word(p, CRC) == crc(&p[..CRC])
        && p[8] <= 1
        && p[9] <= 2
        && p[10] < super::scan::LIGHT_COUNT as u8
        && p[11] < super::scan::RESUME_COUNT as u8
        && p[12] < super::keys::LOCK_COUNT as u8
        && p[13..15]
            .iter()
            .all(|n| usize::from(*n) < super::keys::ACTIONS.len())
        && p[15] <= 2
        && p[16] <= 1
        && p[17] <= 2
        && (1..=27).contains(&p[18])
        && p[19] <= 16
        && p[20] < 5
        && p[21] <= 9
        && usize::from(p[22] & 0x7F) < crate::bandplan::REGIONS.len()
        && usize::from(p[23] & 7) < crate::txpower::LEVELS.len()
        && usize::from(p[23] >> 4 & 7) < super::TIMEOUTS_S.len()
        // Sound: zero is a record written before the Sound page existed.
        && p[128] <= super::sound::LEVELS as u8
        && usize::from(p[129] & 15) < super::sound::FM_PROFILES.len()
        && usize::from(p[129] >> 4) < super::sound::AM_PROFILES.len()
        && p[130] <= 1
        && p[131] <= super::BRIGHTNESS_STEPS as u8
        && p[132] & 7 <= 4
        && matches!(u16::from_le_bytes([p[133], p[134]]), 0 | 875..=1080)
        && usize::from(p[132] >> 4) < crate::saver::AUTO_OFF_MIN.len()
        && (word(p, 24) == 0 && word(p, 28) == 0
            || word(p, 24) >= 1_800_000 && word(p, 24) < word(p, 28) && word(p, 28) <= 130_000_000)
}
fn newest(pages: &impl Pages) -> Option<(usize, Page)> {
    let a = pages.read(0);
    let b = pages.read(1);
    let newer = word(&b, 4).wrapping_sub(word(&a, 4));
    match (valid(&a), valid(&b)) {
        (false, false) => None,
        (false, true) => Some((1, b)),
        (true, true) if (1..0x80000000).contains(&newer) => Some((1, b)),
        _ => Some((0, a)),
    }
}

impl Ui {
    fn encode(&self, catalog: &(impl ChannelCatalog + ?Sized), squelch: u8) -> Option<Page> {
        let mut p = [0u8; 256];
        p[..4].copy_from_slice(MAGIC);
        p[8..24].copy_from_slice(&[
            self.settings.inverted as u8,
            self.settings.dual_watch_layout as u8 + self.full_watch as u8,
            self.scan.light as u8,
            self.scan.resume as u8,
            self.keys.values[0] as u8,
            self.keys.values[1] as u8,
            self.keys.values[2] as u8,
            self.power.mode as u8,
            self.power.wake as u8,
            self.scan.priority as u8,
            self.scan.list,
            self.scan.fav_len as u8,
            catalog.active_bank(),
            squelch,
            self.transmit.region as u8 | u8::from(!self.scan.fast) << 7,
            self.transmit.level as u8
                | u8::from(self.transmit.roger) << 3
                | (self.transmit.timeout as u8) << 4
                | u8::from(!self.transmit.limits) << 7,
        ]);
        p[128] = self.sound.level;
        p[129] = self.sound.fm | self.sound.am << 4;
        p[130] = u8::from(self.sound.gate);
        p[131] = self.brightness;
        // Bit 3 marks the saver as set, so 0 (off) differs from an old record.
        p[132] = self.power.saver | 8 | self.power.auto_off << 4;
        p[133..135].copy_from_slice(&self.fm.committed().to_le_bytes());
        p[135..161].copy_from_slice(&self.fm.saved);
        let d = &self.discovery;
        p[161] = d.spacing as u8 | (u8::from(d.peaks) << 7);
        // Twelve 7-byte rows: 27 frequency bits, four peak bits, channel
        // plus one in 11 bits (zero means VFO), 13 bits of whole seconds.
        for (row, hit) in p[HISTORY..CHECKPOINT]
            .chunks_exact_mut(7)
            .zip(&d.hits[..d.count])
        {
            let signal = hit.freq | (u32::from(hit.peak) << 27);
            let seconds = (hit.last.wrapping_sub(hit.start) / 1000).min(8191);
            let channel = hit
                .channel
                .filter(|&id| id < 1024)
                .map_or(0, |id| u32::from(id) + 1);
            row[..4].copy_from_slice(&signal.to_le_bytes());
            row[4..].copy_from_slice(&(channel | seconds << 11).to_le_bytes()[..3]);
        }
        if self.scanning() {
            self.scan.checkpoint(&mut p[CHECKPOINT..CRC], catalog);
        }
        if let Some((lo, hi)) = self.scan.custom {
            p[24..28].copy_from_slice(&lo.to_le_bytes());
            p[28..32].copy_from_slice(&hi.to_le_bytes());
        }
        for (i, &rank) in self.scan.favorites[..self.scan.fav_len].iter().enumerate() {
            let row = catalog.get(usize::from(rank))?;
            let at = PINS + 6 * i;
            p[at..at + 2].copy_from_slice(&row.id.to_le_bytes());
            p[at + 2..at + 6].copy_from_slice(&row.frequency_10hz.to_le_bytes());
        }
        Some(p)
    }

    pub fn save_preferences(
        &self,
        pages: &mut impl Pages,
        catalog: &(impl ChannelCatalog + ?Sized),
        squelch: u8,
    ) -> Save {
        let Some(mut page) = self.encode(catalog, squelch) else {
            return Save::Failed;
        };
        let (target, generation) = if let Some((index, last)) = newest(pages) {
            if page[8..CRC] == last[8..CRC] {
                return Save::Unchanged;
            }
            (1 - index, word(&last, 4).wrapping_add(1))
        } else {
            (0, 1)
        };
        page[4..8].copy_from_slice(&generation.to_le_bytes());
        let check = crc(&page[..CRC]);
        page[CRC..].copy_from_slice(&check.to_le_bytes());
        if valid(&page) && pages.replace(target, &page) && pages.read(target) == page {
            Save::Saved(target)
        } else {
            Save::Failed
        }
    }

    /// Call on fresh boot after loading defaults. Returns the saved squelch.
    pub fn restore_preferences(
        &mut self,
        pages: &impl Pages,
        catalog: &(impl ChannelCatalog + ?Sized),
    ) -> Option<u8> {
        let (_, p) = newest(pages)?;
        self.settings.inverted = p[8] != 0;
        self.settings.dual_watch_layout = p[9] != 0;
        self.scan.light = p[10] as usize;
        self.scan.resume = p[11] as usize;
        self.keys.values = [p[12] as usize, p[13] as usize, p[14] as usize];
        self.power.mode = p[15] as usize;
        self.power.wake = p[16] != 0;
        self.transmit.region = usize::from(p[22] & 0x7F);
        self.scan.fast = p[22] & 0x80 == 0;
        // Records written before transmit settings existed hold zero here.
        if p[23] != 0 {
            self.transmit.level = usize::from(p[23] & 7);
            self.transmit.roger = p[23] & 8 != 0;
            self.transmit.timeout = usize::from(p[23] >> 4 & 7);
            self.transmit.limits = p[23] & 0x80 == 0;
        }
        self.scan.custom = (word(&p, 24) != 0).then(|| (word(&p, 24), word(&p, 28)));
        if p[128] != 0 {
            self.sound.level = p[128];
            self.sound.fm = p[129] & 15;
            self.sound.am = p[129] >> 4;
            self.sound.gate = p[130] == 1;
        }
        if p[131] != 0 {
            self.brightness = p[131];
        }
        let fm = u16::from_le_bytes([p[133], p[134]]);
        if (875..=1080).contains(&fm) {
            self.fm.station = fm;
            self.fm.saved.copy_from_slice(&p[135..161]);
        }
        if p[132] & 8 != 0 {
            self.power.saver = p[132] & 7;
            self.power.auto_off = p[132] >> 4;
        }
        let d = &mut self.discovery;
        d.spacing = usize::from(p[161] & 127);
        if d.spacing >= super::discovery::LABELS.len() {
            d.spacing = 0;
        }
        d.peaks = p[161] & 128 != 0;
        d.count = 0;
        d.selected = 0;
        self.scan.fav_len = 0;
        self.scan.list = 25;
        if p[20] == catalog.active_bank() {
            for at in (HISTORY..CHECKPOINT).step_by(7) {
                let signal = word(&p, at);
                let freq = signal & 0x07ff_ffff;
                let peak = (signal >> 27) as u8;
                if !(1_800_000..=130_000_000).contains(&freq) || peak > 8 {
                    break;
                }
                let detail = word(&p, at + 3) >> 8;
                let channel = ((detail & 2047) as u16).checked_sub(1).filter(|&id| {
                    id < 1024 && catalog.by_id(id).is_some_and(|c| c.frequency_10hz == freq)
                });
                d.hits[d.count] = super::discovery::Hit {
                    freq,
                    channel,
                    peak,
                    previous: true,
                    start: 0,
                    last: (detail >> 11) * 1000,
                };
                d.count += 1;
            }
            for i in 0..usize::from(p[19]) {
                let at = PINS + i * 6;
                let id = u16::from_le_bytes([p[at], p[at + 1]]);
                let frequency = word(&p, at + 2);
                if let Some(rank) = catalog.rank_of(id)
                    && let Some(row) = catalog.get(rank)
                    && row.frequency_10hz == frequency
                    && (1_800_000..=130_000_000).contains(&frequency)
                    && !self.scan.favorites[..self.scan.fav_len].contains(&(rank as u16))
                {
                    self.scan.pin(rank as u16);
                }
            }
            if self.scan.size(catalog, p[18]) > 0 {
                self.scan.list = p[18];
            }
        }
        // Never silently promote a different favorite to watch or priority.
        let intact = self.scan.fav_len == usize::from(p[19]) && self.scan.fav_len > 0;
        self.full_watch = intact && p[9] == 2;
        self.scan.priority = if intact {
            usize::from(p[17]).min(self.scan.fav_len)
        } else {
            0
        };
        if p[20] == catalog.active_bank()
            && (p[CHECKPOINT] & 3 != 0
                || (self.scan.list == p[18] && (self.scan.list != 27 || intact)))
            && self.scan.restore_checkpoint(&p[CHECKPOINT..CRC], catalog)
        {
            self.shortcut = true;
            self.screen = super::Screen::Scan;
        }
        Some(p[21])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Channel, DisplaySettings, Key, RadioRequest, Screen};
    const ROWS: &[Channel<'static>] = &[Channel {
        id: 12,
        name: b"A",
        frequency_10hz: 14_552_500,
    }];
    #[derive(Clone)]
    struct Memory {
        pages: [Page; 2],
        limit: usize,
        writes: usize,
    }
    impl Pages for Memory {
        fn read(&self, index: usize) -> Page {
            self.pages[index]
        }
        fn replace(&mut self, index: usize, page: &Page) -> bool {
            self.writes += 1;
            self.pages[index].fill(255);
            self.pages[index][..self.limit].copy_from_slice(&page[..self.limit]);
            true // even a controller reporting success must pass readback
        }
    }
    fn ui() -> Ui {
        Ui::new(DisplaySettings::default())
    }
    fn memory() -> Memory {
        Memory {
            pages: [[255; 256]; 2],
            limit: 256,
            writes: 0,
        }
    }
    #[test]
    fn interrupted_save_never_replaces_the_only_good_copy() {
        let mut m = memory();
        let radio = ui();
        assert_eq!(radio.save_preferences(&mut m, ROWS, 3), Save::Saved(0));
        assert_eq!(radio.save_preferences(&mut m, ROWS, 4), Save::Saved(1));
        assert_eq!(radio.save_preferences(&mut m, ROWS, 4), Save::Unchanged);
        assert_eq!(m.writes, 2);
        for n in 0..256 {
            let mut torn = m.clone();
            torn.limit = n;
            let result = radio.save_preferences(&mut torn, ROWS, 5);
            let restored = ui().restore_preferences(&torn, ROWS);
            if result == Save::Failed {
                assert_eq!(restored, Some(4));
            } else {
                assert_eq!(restored, Some(5));
            }
            assert_eq!(torn.pages[1], m.pages[1]);
            assert_eq!(torn.writes, 3);
        }
        m.pages[1][12] ^= 1;
        assert_eq!(ui().restore_preferences(&m, ROWS), Some(3));
        m.pages[0][15] ^= 1;
        assert_eq!(ui().restore_preferences(&m, ROWS), None);
    }
    #[test]
    fn restore_keeps_preferences_but_drops_reassigned_pins() {
        let mut m = memory();
        let mut a = ui();
        a.settings.inverted = true;
        a.settings.dual_watch_layout = true;
        a.full_watch = true;
        a.scan.pin(0);
        a.scan.priority = 1;
        a.scan.list = 27;
        a.keys.values = [40, 6, 5];
        a.scan.custom = Some((14_400_000, 14_600_000));
        a.power_defaults(2, true, 1);
        a.transmit.region = 3;
        a.transmit.level = 1;
        a.transmit.timeout = 4;
        a.transmit.limits = false;
        a.transmit.roger = true;
        a.scan.fast = false;
        a.sound.level = 3;
        a.sound.fm = 4;
        a.sound.am = 2;
        a.sound.gate = true;
        a.brightness = 4;
        a.power.saver = 0;
        a.power.auto_off = 3;
        assert_eq!(a.save_preferences(&mut m, ROWS, 0), Save::Saved(0));
        let mut b = ui();
        assert_eq!(b.restore_preferences(&m, ROWS), Some(0));
        assert_eq!(b.encode(ROWS, 0), a.encode(ROWS, 0));
        assert_eq!(b.tx_plan(), a.tx_plan());
        let other = &[Channel {
            frequency_10hz: 14_560_000,
            ..ROWS[0]
        }][..];
        b.restore_preferences(&m, other);
        assert_eq!(b.scan.fav_len, 0);
        assert_eq!(b.scan.list, 25);
        assert!(!b.full_watch);
        assert_eq!(b.scan.priority, 0);
        assert_eq!(b.keys.values, [40, 6, 5]);
    }

    #[test]
    fn history_handles_reassigned_channels_new_calls_and_confirmed_clear() {
        let mut m = memory();
        let mut a = ui();
        for n in 0..12 {
            a.observe(130_000_000 - n, None, 7);
        }
        a.observe(14_552_500, Some(12), 8);
        a.tick(1250);
        a.observe(14_552_500, Some(12), 4);
        assert_eq!(a.save_preferences(&mut m, ROWS, 3), Save::Saved(0));
        let mut b = ui();
        b.restore_preferences(&m, ROWS);
        assert_eq!(b.discovery.count, 12);
        assert_eq!(b.discovery.hits[11].freq, 129_999_999);
        let hit = b.discovery.hits[0];
        assert!(hit.previous);
        assert_eq!((hit.channel, hit.peak, hit.last), (Some(12), 8, 1000));
        assert_eq!(b.save_preferences(&mut m, ROWS, 3), Save::Unchanged);
        b.tick(1100);
        b.observe(hit.freq, hit.channel, 1);
        assert!(!b.discovery.hits[0].previous && b.discovery.hits[1].previous);
        b.open_tool(3, 1250);
        b.tool_key(Key::Digit(0));
        b.tool_key(Key::Exit);
        assert_eq!(b.discovery.count, 13);
        b.tool_key(Key::Digit(0));
        b.tool_key(Key::Menu);
        b.tool_key(Key::Function);
        b.observe(hit.freq, hit.channel, 1);
        assert_eq!(b.discovery.count, 1);
        let mut c = ui();
        c.restore_preferences(
            &m,
            &[Channel {
                frequency_10hz: 14_560_000,
                ..ROWS[0]
            }][..],
        );
        assert_eq!(c.discovery.hits[0].channel, None);
    }

    #[test]
    fn scan_resume_requires_confirmation_and_preserves_direction_and_step() {
        let mut m = memory();
        let mut a = ui();
        a.screen = Screen::Scan;
        a.scan.row = 1;
        a.scan_key(Key::Menu, 500, ROWS);
        let expected = a.scan_key(Key::Down, 500, ROWS);
        assert_eq!(a.save_preferences(&mut m, ROWS, 3), Save::Saved(0));
        let mut b = ui();
        b.restore_preferences(&m, ROWS);
        assert!(b.scan.interrupted && !b.scanning());
        assert_eq!(b.scan_key(Key::Scan, 1250, ROWS), None);
        assert_eq!(b.scan_key(Key::Menu, 1250, ROWS), expected);
        assert_eq!(
            b.scan_skip_quiet(ROWS),
            Some(RadioRequest::TuneFrequency {
                frequency_10hz: 14_599_500
            })
        );
        let mut c = ui();
        c.restore_preferences(&m, ROWS);
        c.scan_key(Key::Exit, 1250, ROWS);
        assert_eq!(c.screen(), Screen::Radio);
        assert_eq!(c.save_preferences(&mut m, ROWS, 3), Save::Saved(1));
        let mut d = ui();
        d.restore_preferences(&m, ROWS);
        assert_eq!(d.screen(), Screen::Radio);
    }

    #[test]
    fn invalid_or_missing_scan_positions_never_start_a_scan() {
        let mut a = ui();
        assert!(!a.scan.restore_checkpoint(&[0x80, 1, 1, 0, 0, 0], ROWS));
        assert!(!a.scan.restore_checkpoint(&[0x81, 255, 0, 0, 0, 0], ROWS));
        assert!(!a.scan.restore_checkpoint(&[0x83, 1, 0, 0, 0, 0], ROWS));
        assert!(a.scan.restore_checkpoint(&[0x80, 1, 12, 0, 0, 0], ROWS));
        assert_eq!(
            a.scan_key(Key::Menu, 500, ROWS),
            Some(RadioRequest::TuneChannel { id: 12 })
        );
    }

    #[test]
    fn scope_maxima_survive_sweeps_but_only_options_survive_reboot() {
        let mut m = memory();
        let mut a = ui();
        a.set_center(14_552_500);
        a.open_tool(2, 1250);
        a.tool_key(Key::Digit(1));
        a.tool_key(Key::Digit(2));
        a.spectrum_sample(7);
        for _ in 0..31 {
            a.spectrum_sample(2);
        }
        assert_eq!(a.discovery.levels[15], 7);
        assert_eq!(a.save_preferences(&mut m, ROWS, 3), Save::Saved(0));
        let mut b = ui();
        b.restore_preferences(&m, ROWS);
        b.set_center(14_552_500);
        b.open_tool(2, 1250);
        assert!(b.discovery.peaks && b.discovery.levels.iter().all(|&x| x == 0));
        b.spectrum_sample(1);
        assert_eq!(b.spectrum_probe(), Some(14_553_000));
    }
}
