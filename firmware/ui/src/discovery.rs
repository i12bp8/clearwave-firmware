// SPDX-License-Identifier: Apache-2.0
//! RF activity. Keep the existing app view receive-only.
use super::Ui;

const LOW: u32 = 1_800_000;
const HIGH: u32 = 130_000_000;
const EVENTS: usize = 32;
#[derive(Clone, Copy, Default)]
pub(super) struct Hit {
    pub freq: u32,
    pub channel: Option<u16>,
    pub start: u32,
    pub last: u32,
    pub peak: u8,
    pub previous: bool,
    pub tx: bool,
}

pub(super) struct Discovery {
    pub hits: [Hit; EVENTS],
    pub count: usize,
    pub index: u8,
    pub filter: u8,
    pub sequence: u8,
}

impl Discovery {
    pub const fn new() -> Self {
        Self {
            hits: [Hit {
                freq: 0,
                channel: None,
                start: 0,
                last: 0,
                peak: 0,
                previous: false,
                tx: false,
            }; EVENTS],
            count: 0,
            index: 0, filter: 0, sequence: 0,
        }
    }

}

impl Ui {
    pub fn activity(&self, index: usize) -> Option<u32> {
        let h = self.discovery.hits[..self.discovery.count].iter().filter(|h| !h.tx).nth(index)?;
        Some(h.freq)
    }

    pub fn observe(&mut self, freq: u32, channel: Option<u16>, bars: u8) {
        self.log_signal(freq, channel, bars, false);
    }

    pub fn log_signal(&mut self, freq: u32, channel: Option<u16>, bars: u8, tx: bool) {
        if !(LOW..=HIGH).contains(&freq)
        {
            return;
        }
        let d = &mut self.discovery;
        let head = &mut d.hits[0];
        if d.count > 0
            && !head.previous
            && head.tx == tx
            && head.freq == freq
            && head.channel == channel
            && self.now.wrapping_sub(head.last) <= 1500
        {
            head.last = self.now;
            head.peak = head.peak.max(bars.min(8));
            return;
        }
        d.sequence = d.sequence.wrapping_add(1);
        if self.screen == super::Screen::Log && d.index > 0 && (d.filter == 0 || d.filter == 1 + tx as u8) {
            d.index = (d.index + 1).min(31);
        }
        d.count = (d.count + 1).min(EVENTS);
        d.hits.copy_within(..d.count - 1, 1);
        d.hits[0] = Hit {
            freq,
            tx,
            channel,
            start: self.now,
            last: self.now,
            peak: bars.min(8),
            previous: false,
        };
    }
}

impl Discovery {
    pub fn filtered(&self) -> impl Iterator<Item = &Hit> {
        self.hits[..self.count].iter().filter(|h| self.filter == 0 || self.filter == 1 + h.tx as u8)
    }
    pub fn selected(&self) -> Option<&Hit> {
        self.filtered().nth(usize::from(self.index)).or_else(|| self.filtered().last())
    }
}

impl Ui {
    pub(super) fn open_log(&mut self) {
        self.screen = super::Screen::Log;
        self.discovery.index = 0;
        self.discovery.filter = 0;
    }

    pub(super) fn log_key(&mut self, key: super::Key, channels: &(impl super::ChannelCatalog + ?Sized)) -> Option<super::RadioRequest> {
        use super::{Key, Screen, RadioRequest};
        let d = &mut self.discovery;
        match key {
            Key::Exit | Key::Function => self.screen = Screen::Radio,
            Key::Up | Key::Down => {
                let count = d.filtered().count();
                d.index = super::move_selection(usize::from(d.index), count, key) as u8;
            }
            Key::Star => {
                d.filter = (d.filter + 1) % 3;
                d.index = 0;
            }
            Key::Menu => {
                let hit = *d.selected()?;
                self.screen = Screen::Radio;
                if let Some(id) = hit.channel && channels.by_id(id).is_some_and(|c| c.frequency_10hz == hit.freq) {
                    return Some(RadioRequest::TuneChannel { id });
                }
                return Some(RadioRequest::TuneFrequency { frequency_10hz: hit.freq });
            }
            _ => {}
        }
        None
    }

    /// Four pages of eight records. A new event changes the sequence so
    /// Lab can reject a mixed snapshot while the log is rolling.
    pub fn log_page(&self, page: u8, out: &mut [u8; 84]) {
        let d = &self.discovery;
        out[..4].copy_from_slice(&[1, page, d.sequence, d.count as u8]);
        for (row, h) in out[4..].chunks_exact_mut(10).zip(d.hits[..d.count].iter().skip(usize::from(page)*8)) {
            row[..4].copy_from_slice(&h.freq.to_le_bytes());
            row[4..6].copy_from_slice(&h.channel.unwrap_or(u16::MAX).to_le_bytes());
            let seconds = (h.last.wrapping_sub(h.start)/1000).min(65535) as u16;
            row[6..8].copy_from_slice(&seconds.to_le_bytes());
            row[8] = h.peak;
            row[9] = h.tx as u8 | (h.previous as u8) << 1;
        }
    }
}
