// SPDX-License-Identifier: Apache-2.0
//! Channel editing in Fusion v7.0.0's own format, so CHIRP, UV Studio and a
//! return to Fusion keep working. Records, names and attributes follow
//! `SETTINGS_SaveChannel`, `SETTINGS_SaveChannelName` and
//! `ChannelAttributes_t`; the code is ClearWave's own.
//!
//! NOR flash erases 4 KiB at a time, and one sector holds 256 channels, so a
//! power cut while rewriting it in place could lose all of them. Every change
//! is therefore staged: the new sector goes to ClearWave's staging sector,
//! an intent record names the target, the target is rewritten, then the
//! intent is cleared. [`recover`] finishes an interrupted rewrite at startup.
//! Only the active bank's channel, name and attribute sectors can be targets.

use super::{ATTRIBUTES, FlashRead, Layout, MR_CHANNELS, NAMES, Storage, crc32};
use clearwave_ui::repeater::{Code, Repeater, Shift, TxOptions};
use clearwave_ui::tones::{CTCSS, DCS};

/// Erase and program on top of reads. A failed operation is never retried.
pub trait FlashWrite: FlashRead {
    /// Erase the 4 KiB sector at a sector-aligned `address`.
    fn erase(&mut self, address: u32) -> bool;
    /// Program `data` within one 256-byte page.
    fn program(&mut self, address: u32, data: &[u8]) -> bool;
}

impl<F: FlashWrite> FlashWrite for &mut F {
    fn erase(&mut self, address: u32) -> bool {
        (**self).erase(address)
    }
    fn program(&mut self, address: u32, data: &[u8]) -> bool {
        (**self).program(address, data)
    }
}

/// ClearWave's staging sectors, in shared flash Fusion leaves unassigned.
pub const STAGE_DATA: u32 = 0x01_4000;
pub const STAGE_INTENT: u32 = 0x01_5000;
const SECTOR: usize = 0x1000;
const MAGIC: &[u8; 4] = b"CWS1";

/// An installed app's header sector, whose last 32 bytes are its settings store.
pub fn app_header_sector(target: u32) -> bool {
    use clearwave_ui::app::{REGION, SLOT_BYTES, SLOTS};
    (REGION..REGION + u32::from(SLOTS) * SLOT_BYTES).contains(&target)
        && (target - REGION).is_multiple_of(SLOT_BYTES)
}

/// Everything a staged rewrite may target: a bank's records, names,
/// attributes and list names, its VFO records and its settings block. Every
/// sector stays below the bank's 0xB000 end; calibration is never a target.
pub fn editable(bank_base: u32, target: u32) -> bool {
    target.is_multiple_of(SECTOR as u32) && (bank_base..bank_base + BANK_EDITABLE).contains(&target)
}

/// One past the last logical sector a cable import or edit may rewrite.
pub const BANK_EDITABLE: u32 = 0xB000;

/// Fusion's 14 VFO records at 0x9000, 16 bytes each.
const VFO_START: usize = 0x9000;
const VFO_END: usize = 0x9000 + 14 * 16;

const PAGE: usize = 256;

use clearwave_ui::app::crc32_update as crc_update;

/// Erase `to` and copy the sector at `from` into it, one 256-byte page at a
/// time, replacing `patch.1` at sector offset `patch.0`. Each page is read
/// back. Returns the CRC-32 of what was written. Uses 512 bytes of stack,
/// not a 4 KiB sector buffer: the radio has 16 KiB of RAM in all.
fn copy_sector(
    f: &mut impl FlashWrite,
    from: u32,
    to: u32,
    patch: Option<(usize, &[u8])>,
) -> Option<u32> {
    if !f.erase(to) {
        return None;
    }
    let mut crc = !0u32;
    let mut page = [0u8; PAGE];
    let mut check = [0u8; PAGE];
    for p in 0..SECTOR / PAGE {
        let at = p * PAGE;
        if !f.read(from + at as u32, &mut page) {
            return None;
        }
        if let Some((offset, bytes)) = patch {
            for (i, &b) in bytes.iter().enumerate() {
                if (at..at + PAGE).contains(&(offset + i)) {
                    page[offset + i - at] = b;
                }
            }
        }
        if page.iter().any(|&b| b != 0xFF) && !f.program(to + at as u32, &page) {
            return None;
        }
        if !f.read(to + at as u32, &mut check) || check != page {
            return None;
        }
        crc = crc_update(crc, &page);
    }
    Some(!crc)
}

fn sector_crc(f: &mut impl FlashRead, address: u32) -> Option<u32> {
    let mut page = [0u8; PAGE];
    let mut crc = !0u32;
    for p in 0..SECTOR / PAGE {
        if !f.read(address + (p * PAGE) as u32, &mut page) {
            return None;
        }
        crc = crc_update(crc, &page);
    }
    Some(!crc)
}

fn sectors_equal(f: &mut impl FlashRead, a: u32, b: u32) -> bool {
    let mut x = [0u8; PAGE];
    let mut y = [0u8; PAGE];
    (0..SECTOR / PAGE).all(|p| {
        let at = (p * PAGE) as u32;
        f.read(a + at, &mut x) && f.read(b + at, &mut y) && x == y
    })
}

fn intent(target: u32, crc: u32) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(MAGIC);
    r[4..8].copy_from_slice(&target.to_le_bytes());
    r[8..12].copy_from_slice(&crc.to_le_bytes());
    let check = crc32(&r[..12]);
    r[12..].copy_from_slice(&check.to_le_bytes());
    r
}

/// The staging sectors hold nothing but ClearWave data (or are blank).
fn staging_is_ours(f: &mut impl FlashRead) -> bool {
    let mut head = [0u8; 4];
    f.read(STAGE_INTENT, &mut head)
        && (head == [0xFF; 4] || head.iter().zip(MAGIC).all(|(&h, &m)| h == m || h == 0xFF))
}

/// Rewrite `bytes` at `offset` within the sector at `target`, safely: stage
/// the whole new sector, record the intent, rewrite the target, clear the
/// intent. On any failure the target keeps its old contents or the intent
/// lets [`recover`] finish the job.
pub fn commit_patch(f: &mut impl FlashWrite, target: u32, offset: usize, bytes: &[u8]) -> bool {
    // A previous interrupted operation owns its intent until recovery.
    let mut pending = [0; 16];
    if !f.read(STAGE_INTENT, &mut pending)
        || pending != [255; 16]
        || bytes.len() > SECTOR
        || offset > SECTOR - bytes.len()
    {
        return false;
    }
    let Some(crc) = copy_sector(f, target, STAGE_DATA, Some((offset, bytes))) else {
        return false;
    };
    let record = intent(target, crc);
    if !f.erase(STAGE_INTENT) || !f.program(STAGE_INTENT, &record) {
        return false;
    }
    let mut check = [0u8; 16];
    if !f.read(STAGE_INTENT, &mut check) || check != record {
        return false;
    }
    copy_sector(f, STAGE_DATA, target, None) == Some(crc) && f.erase(STAGE_INTENT)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovery {
    /// Nothing was pending.
    Clean,
    /// An interrupted rewrite of this sector was completed.
    Finished(u32),
    /// A damaged intent was discarded; its target was never touched.
    Discarded,
    /// The staging area holds data ClearWave does not recognise.
    Foreign,
    Failed,
}

/// Call at startup with the active bank's base, before reading channels.
pub fn recover(f: &mut impl FlashWrite, bank_base: u32, layout: Layout) -> Recovery {
    let mut r = [0u8; 16];
    if !f.read(STAGE_INTENT, &mut r) {
        return Recovery::Failed;
    }
    if r == [0xFF; 16] {
        return Recovery::Clean;
    }
    if !staging_is_ours(f) {
        return Recovery::Foreign;
    }
    let word = |at: usize| u32::from_le_bytes([r[at], r[at + 1], r[at + 2], r[at + 3]]);
    let target = word(4);
    let discard = |f: &mut _| -> Recovery {
        if FlashWrite::erase(f, STAGE_INTENT) {
            Recovery::Discarded
        } else {
            Recovery::Failed
        }
    };
    // A torn intent means the target was not yet touched.
    if &r[..4] != MAGIC
        || word(12) != crc32(&r[..12])
        || !(layout.editable(bank_base, target) || app_header_sector(target))
    {
        return discard(f);
    }
    if sector_crc(f, STAGE_DATA) != Some(word(8)) {
        return discard(f);
    }
    let done = sectors_equal(f, target, STAGE_DATA);
    if (done || copy_sector(f, STAGE_DATA, target, None) == Some(word(8))) && f.erase(STAGE_INTENT)
    {
        Recovery::Finished(target)
    } else {
        Recovery::Failed
    }
}

/// A channel record in Fusion's 16-byte layout.
pub fn channel_record(
    frequency_10hz: u32,
    modulation: clearwave_ui::Modulation,
    narrow: bool,
    step_index: u8,
    repeater: Repeater,
    tx: TxOptions,
) -> [u8; 16] {
    fn code(c: Code) -> (u8, u8) {
        let index = |list: &[u16], v: u16| list.iter().position(|&x| x == v).unwrap_or(0) as u8;
        match c {
            Code::Off => (0, 0),
            Code::Ctcss(t) => (1, index(&CTCSS, t)),
            Code::Dcs(d) => (2, index(&DCS, d)),
            Code::DcsInverted(d) => (3, index(&DCS, d)),
        }
    }
    let mut r = [0u8; 16];
    r[..4].copy_from_slice(&frequency_10hz.to_le_bytes());
    let offset = if repeater.shift == Shift::Off {
        0
    } else {
        repeater.offset_10hz
    };
    r[4..8].copy_from_slice(&offset.to_le_bytes());
    let (rx_kind, rx_index) = code(repeater.rx);
    let (tx_kind, tx_index) = code(repeater.tx);
    r[8] = rx_index;
    r[9] = tx_index;
    r[10] = rx_kind | tx_kind << 4;
    let shift = match repeater.shift {
        Shift::Off => 0,
        Shift::Plus => 1,
        Shift::Minus => 2,
    };
    let modulation = match modulation {
        clearwave_ui::Modulation::Fm => 0,
        clearwave_ui::Modulation::Am => 1,
        clearwave_ui::Modulation::Usb => 2,
    };
    r[11] = modulation << 4 | shift;
    let power = tx.power.map_or(0, |l| {
        clearwave_ui::txpower::LEVELS
            .iter()
            .position(|&x| x == l)
            .unwrap_or(0) as u8
            + 1
    });
    r[12] = u8::from(tx.tx_lock) << 6
        | u8::from(tx.busy_lock) << 5
        | power << 2
        | u8::from(narrow) << 1
        | u8::from(repeater.reverse);
    r[14] = step_index;
    r
}

/// What to change on one channel.
#[derive(Clone, Copy, Debug)]
pub enum ChannelEdit<'a> {
    /// Write a whole channel: record, name (up to 10 bytes) and scan list.
    Save {
        record: [u8; 16],
        name: &'a [u8],
        list: u8,
    },
    Rename(&'a [u8]),
    /// 0 off, 1–24 a list, 25 all lists.
    ScanList(u8),
    Delete,
}

impl<F: FlashWrite> Storage<F> {
    /// Finish any interrupted edit, then re-read the channel index.
    pub fn recover(&mut self) -> Recovery {
        let base = self.base;
        let result = recover(self.flash.get_mut(), base, self.layout);
        if matches!(result, Recovery::Finished(_)) {
            self.reindex();
        }
        result
    }

    /// Direct flash access for the app installer, whose writes the flash
    /// driver confines to the app area. Channel data is not re-read.
    pub fn with_flash<R>(&mut self, f: impl FnOnce(&mut F) -> R) -> R {
        f(self.flash.get_mut())
    }

    /// The first channel number with no data, if any.
    pub fn free_channel(&self) -> Option<u16> {
        (0..MR_CHANNELS).find(|&id| !self.is_channel(id))
    }

    /// Apply one edit through staged sector rewrites. Attributes go last on a
    /// save and first on a delete, so an interrupted edit leaves the channel
    /// either complete or absent.
    pub fn edit(&mut self, channel: u16, edit: ChannelEdit<'_>) -> bool {
        // Stock storage is read only: the first-start setup converts it.
        if channel >= MR_CHANNELS || self.layout == Layout::Stock {
            return false;
        }
        let id = u32::from(channel);
        let ok = match edit {
            ChannelEdit::Save { record, name, list } => {
                let Some(band) = clearwave_ui::txpower::Band::of(u32::from_le_bytes([
                    record[0], record[1], record[2], record[3],
                ])) else {
                    return false;
                };
                self.patch(id * 16, &record)
                    && self.patch(NAMES + id * 16, &padded_name(name))
                    && self.patch(ATTRIBUTES + id * 2, &[band.index() as u8, list.min(25)])
            }
            ChannelEdit::Rename(name) => {
                self.is_channel(channel) && self.patch(NAMES + id * 16, &padded_name(name))
            }
            ChannelEdit::ScanList(list) => {
                let mut attr = [0u8; 2];
                self.is_channel(channel)
                    && self
                        .flash
                        .get_mut()
                        .read(self.base + ATTRIBUTES + id * 2, &mut attr)
                    && self.patch(ATTRIBUTES + id * 2, &[attr[0] & !0x80, list.min(25)])
            }
            ChannelEdit::Delete => {
                self.is_channel(channel)
                    && self.patch(ATTRIBUTES + id * 2, &[0xFF, 0xFF])
                    && self.patch(id * 16, &[0xFF; 16])
                    && self.patch(NAMES + id * 16, &[0xFF; 16])
            }
        };
        self.reindex();
        ok
    }

    /// Change the bytes at a bank offset through a staged sector commit.
    /// CHIRP sends every block, including holes, up to 0xA178. Channel and
    /// VFO records are checked; names, attributes, list names and the
    /// settings block are stored as written. The caller applies the settings
    /// ClearWave uses (`clearwave_ui::chirp`) after the last block.
    pub fn import_block(&mut self, offset: u16, bytes: &[u8]) -> bool {
        let start = usize::from(offset);
        // Cable import speaks Fusion's map; stock storage is read only.
        if self.layout == Layout::Stock
            || !start.is_multiple_of(128)
            || start >= 0xa178
            || bytes.len() != 128.min(0xa178 - start)
        {
            return false;
        }
        let mut old = [0; 128];
        if !self.read_logical(offset, &mut old[..bytes.len()]) {
            return false;
        }
        if &old[..bytes.len()] == bytes {
            return true;
        }
        let records = start < 0x4000 || (VFO_START..VFO_END).contains(&start);
        if records {
            for (i, (record, prior)) in bytes.chunks_exact(16).zip(old.chunks_exact(16)).enumerate() {
                if start >= VFO_START && start + i * 16 >= VFO_END {
                    break;
                }
                if record == prior || record == [255; 16] {
                    continue;
                }
                // Remote edits cannot clear a channel's transmit lock. An empty
                // slot (all 0xFF) is not a locked channel: CHIRP may fill it.
                if prior != [255; 16] && prior[12] & 0x40 != 0 && record[12] & 0x40 == 0 {
                    return false;
                }
                let freq = u32::from_le_bytes([record[0], record[1], record[2], record[3]]);
                if !(1_800_000..=130_000_000).contains(&freq) {
                    return false;
                }
            }
        }
        if !self.patch(u32::from(offset), bytes) {
            return false;
        }
        self.reindex();
        self.read_logical(offset, &mut old[..bytes.len()]) && &old[..bytes.len()] == bytes
    }

    fn patch(&mut self, offset: u32, bytes: &[u8]) -> bool {
        let address = self.base + offset;
        let sector = address & !(SECTOR as u32 - 1);
        if !self.layout.editable(self.base, sector) {
            return false;
        }
        let flash = self.flash.get_mut();
        let mut current = [0u8; 16];
        let n = bytes.len().min(16);
        if flash.read(address, &mut current[..n]) && current[..n] == bytes[..n] && n == bytes.len()
        {
            return true;
        }
        commit_patch(flash, sector, (address - sector) as usize, bytes)
    }
}

/// Fusion stores up to 10 name bytes followed by zeros.
fn padded_name(name: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let n = name.len().min(10);
    out[..n].copy_from_slice(&name[..n]);
    out
}
