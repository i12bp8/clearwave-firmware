// SPDX-License-Identifier: Apache-2.0
//! Access to a radio's channels and settings in the Fusion v7.0.0 SPI flash
//! layout, which ClearWave also uses, and read-only access to Quansheng's stock
//! 7.x layout ([`stock`]) until the first-start [`setup`] converts the radio.
//!
//! The layout facts come from the pinned Fusion v7.0.0 source (Apache-2.0):
//! `App/settings.c`, `App/radio.c`, `App/driver/eeprom_compat.c` and the
//! Multiboot state in `App/driver/mb_flash.{c,h}`. The code is ClearWave's own.
//! Nothing in this crate writes.
#![no_std]

#[cfg(test)]
extern crate std;

use core::cell::RefCell;

use clearwave_ui::{ChannelCatalog, ChannelRow, Modulation};

/// Byte reads from the radio's 2 MiB SPI flash. Returns false on an I/O error.
pub trait FlashRead {
    fn read(&mut self, address: u32, out: &mut [u8]) -> bool;
}

impl<F: FlashRead + ?Sized> FlashRead for &mut F {
    fn read(&mut self, address: u32, out: &mut [u8]) -> bool {
        (**self).read(address, out)
    }
}

pub const MR_CHANNELS: u16 = 1024;
pub const FREQ_CHANNEL_FIRST: u16 = MR_CHANNELS;
pub const FREQ_CHANNEL_LAST: u16 = MR_CHANNELS + 6;
/// Fusion's default frequency channel: the 400–470 MHz band.
const DEFAULT_FREQ_CHANNEL: u16 = FREQ_CHANNEL_FIRST + 6;

const NAMES: u32 = 0x4000;
const ATTRIBUTES: u32 = 0x8000;
const VFO_RECORDS: u32 = 0x9000;
const SETTINGS: u32 = 0xA000;
const BATTERY_CALIBRATION: u32 = 0x01_0146; // shared calibration sector, entry 3

const STATE_A: u32 = 0x10_0000;
const STATE_B: u32 = 0x10_1000;
const BANK1: u32 = 0x0C_0000;
const BANK_SIZE: u32 = 0x1_0000;
const BANKS: u8 = 5;
const APP_REGION: u32 = 0x1_D800;

/// Fusion's step table, in 10 Hz units, indexed by the stored step number.
pub const STEPS_10HZ: [u32; 24] = [
    250, 500, 625, 1000, 1250, 2500, 833, 1, 5, 10, 25, 50, 100, 125, 900, 1500, 2000, 3000, 5000,
    10000, 12500, 20000, 25000, 50000,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The flash did not answer.
    Io,
    /// The Multiboot state is present but damaged. Like Fusion, ClearWave does
    /// not guess which settings bank is active.
    Corrupt,
}

/// Which firmware's map the storage uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Fusion v7.0.0, and ClearWave after Fusion: five banks of 1024 channels.
    Fusion,
    /// Quansheng stock 7.x: one bank of 200 channels, never seen by Fusion.
    Stock,
}

impl Layout {
    pub fn channels(self) -> u16 {
        match self {
            Layout::Fusion => MR_CHANNELS,
            Layout::Stock => stock::CHANNELS,
        }
    }

    fn names(self) -> u32 {
        match self {
            Layout::Fusion => NAMES,
            Layout::Stock => stock::NAMES,
        }
    }

    /// Sectors a channel edit may rewrite in the bank at `base`. Stock
    /// storage is read only until the first-start setup converts it.
    pub fn editable(self, base: u32, sector: u32) -> bool {
        self == Layout::Fusion && editable(base, sector)
    }
}

/// Stock storage, decided only where Fusion's own state says nothing: Fusion
/// writes its version at 0xA160 on its first boot (stock never maps that
/// byte), and stock firmware keeps its logo magic in sector 0x011000.
fn is_stock(flash: &mut impl FlashRead) -> Result<bool, Problem> {
    let mut version = [0u8; 16];
    let mut logo = [0u8; 4];
    if !flash.read(SETTINGS + 0x160, &mut version) || !flash.read(stock::LOGO, &mut logo) {
        return Err(Problem::Io);
    }
    Ok(version == [0xFF; 16] && logo == stock::LOGO_MAGIC)
}

/// Squelch 0, open on anything: Fusion's fixed values.
pub const SQUELCH_OPEN: [u8; 6] = [0, 0, 127, 127, 255, 255];

/// One level from both factory tables. Keep these twelve bytes in RAM so
/// scanning and dual watch never need calibration reads on a retune.
#[derive(Clone, Copy)]
pub struct Squelch {
    low: [u8; 6],
    high: [u8; 6],
}

impl Squelch {
    pub const OPEN: Self = Self { low: SQUELCH_OPEN, high: SQUELCH_OPEN };

    pub fn at(&self, frequency_10hz: u32) -> [u8; 6] {
        if frequency_10hz < 17_400_000 { self.low } else { self.high }
    }
}

/// Fusion v7.0.0, ENABLE_SQUELCH_MORE_SENSITIVE. Adjust equal thresholds
/// before clipping doubled noise and glitch values to their register widths.
fn squelch_thresholds(raw: [u8; 6]) -> [u8; 6] {
    let [open, mut close, noise, mut noise_close, mut glitch_close, glitch] = raw;
    let open = open / 2;
    let noise = noise.saturating_mul(2);
    let glitch = glitch.saturating_mul(2);
    if close == open && close >= 2 {
        close -= 2;
    }
    if noise_close == noise && noise_close <= 125 {
        noise_close += 2;
    }
    if glitch_close == glitch && glitch_close <= 253 {
        glitch_close += 2;
    }
    [open, close, noise.min(127), noise_close.min(127), glitch_close, glitch]
}

/// A bank's base, valid and scannable channel bitmaps, mixed-list mask and
/// scan-list counts.
type Parts = (u32, [u32; 32], [u32; 32], u32, [u16; 26]);

fn ones(valid: &[u32; 32]) -> usize {
    valid.iter().map(|word| word.count_ones() as usize).sum()
}

/// A 16-byte channel or VFO record in Fusion's encoding.
fn read_record(flash: &mut dyn FlashRead, layout: Layout, address: u32) -> Option<[u8; 16]> {
    let mut raw = [0u8; 16];
    if !flash.read(address, &mut raw) {
        return None;
    }
    Some(match layout {
        Layout::Fusion => raw,
        Layout::Stock => stock::record_in(raw),
    })
}

/// Up to 10 printable characters, trailing spaces trimmed.
fn read_name(flash: &mut dyn FlashRead, address: u32) -> [u8; 12] {
    let mut name = [0u8; 12];
    let mut raw = [0u8; 10];
    if flash.read(address, &mut raw) {
        for (out, &c) in name
            .iter_mut()
            .zip(raw.iter().take_while(|&&c| (32..=127).contains(&c)))
        {
            *out = c;
        }
    }
    let mut end = name.iter().position(|&b| b == 0).unwrap_or(10);
    while end > 0 && name[end - 1] == b' ' {
        end -= 1;
        name[end] = 0;
    }
    name
}

/// A bank's channel count and first receivable channel, without building a
/// second catalog.
fn preview_of(
    flash: &mut dyn FlashRead,
    layout: Layout,
    base: u32,
    valid: &[u32; 32],
) -> clearwave_ui::BankPreview {
    let first = valid
        .iter()
        .enumerate()
        .find(|(_, w)| **w != 0)
        .and_then(|(i, w)| {
            let id = (i * 32) as u16 + w.trailing_zeros() as u16;
            let record = Record::decode(&read_record(flash, layout, base + u32::from(id) * 16)?)?;
            (1_800_000..=130_000_000)
                .contains(&record.frequency_10hz)
                .then(|| ChannelRow {
                    id,
                    name: read_name(flash, base + layout.names() + u32::from(id) * 16),
                    frequency_10hz: record.frequency_10hz,
                })
        });
    clearwave_ui::BankPreview {
        count: ones(valid),
        first,
    }
}

/// The channel bitmaps, scan-list counts and mixed mask of one bank. Not
/// generic, so the firmware carries one copy for both of its flash handles.
#[allow(clippy::type_complexity)]
/// Read one bank's catalog straight into its destination, so the deepest
/// path at boot holds a single copy. Not generic: the firmware carries one
/// copy for both of its flash handles.
fn scan_into(
    flash: &mut dyn FlashRead,
    bank: u8,
    layout: Layout,
    valid: &mut [u32; 32],
    all: &mut [u32; 32],
    mix: &mut u32,
    groups: &mut [u16; 26],
) -> Result<u32, Problem> {
    if bank >= BANKS || (layout == Layout::Stock && bank != 0) {
        return Err(Problem::Corrupt);
    }
    let base = bank_base(bank);
    *valid = [0; 32];
    *all = [0; 32];
    let mut mask = [0; 8];
    if layout == Layout::Fusion && !flash.read(base + 0xa170, &mut mask) {
        return Err(Problem::Io);
    }
    let found = u32::from_le_bytes([mask[0], mask[1], mask[2], 0]);
    *mix = if &mask[3..7] == b"MIX\x01" && found != 0 {
        found
    } else {
        0xffffff
    };
    *groups = [0; 26];
    let mut shared = 0u16;
    let channels = usize::from(layout.channels());
    for block in 0..channels.div_ceil(32) as u32 {
        let chunk = attribute_block(flash, layout, base, block).ok_or(Problem::Io)?;
        for (i, pair) in chunk.iter().enumerate() {
            let attribute = u16::from_le_bytes([pair[0], pair[1]]);
            let channel = block as usize * 32 + i;
            // Erased attributes and band 7 mark an empty channel.
            if channel < channels && attribute != 0xFFFF && attribute & 0b111 != 7 {
                if pair[0] & 0x80 == 0 && (1..=25).contains(&pair[1]) {
                    groups[24] += 1;
                    if pair[1] == 25 && layout == Layout::Stock {
                        // Stock's "both lists" is a member of each list.
                        groups[0] += 1;
                        groups[1] += 1;
                    } else if pair[1] == 25 {
                        shared += 1;
                    } else {
                        let index = usize::from(pair[1] - 1);
                        groups[index] += 1;
                        if *mix & (1 << index) != 0 {
                            groups[25] += 1;
                        }
                    }
                    all[channel / 32] |= 1 << (channel % 32);
                }
                valid[channel / 32] |= 1 << (channel % 32);
            }
        }
    }
    for count in &mut groups[..24] {
        // Shared channels belong to each populated list, but should not
        // turn an otherwise empty directory into 24 identical choices.
        if *count > 0 {
            *count += shared;
        }
    }
    groups[25] += shared;
    Ok(base)
}

/// A complete index of another bank, built before anything is replaced.
fn scan_index(flash: &mut dyn FlashRead, bank: u8, layout: Layout) -> Result<Parts, Problem> {
    let mut parts: Parts = (0, [0; 32], [0; 32], 0, [0; 26]);
    let (base, valid, all, mix, groups) = &mut parts;
    *base = scan_into(flash, bank, layout, valid, all, mix, groups)?;
    Ok(parts)
}

/// One block of 32 channels' attributes as Fusion pairs (band, scan list).
fn attribute_block(
    flash: &mut dyn FlashRead,
    layout: Layout,
    base: u32,
    block: u32,
) -> Option<[[u8; 2]; 32]> {
    let mut pairs = [[0xFF; 2]; 32];
    match layout {
        Layout::Fusion => {
            let mut raw = [0u8; 64];
            if !flash.read(base + ATTRIBUTES + block * 64, &mut raw) {
                return None;
            }
            for (pair, bytes) in pairs.iter_mut().zip(raw.chunks_exact(2)) {
                *pair = [bytes[0], bytes[1]];
            }
        }
        Layout::Stock => {
            let mut raw = [0u8; 32];
            if !flash.read(stock::ATTRIBUTES + block * 32, &mut raw) {
                return None;
            }
            for (pair, &byte) in pairs.iter_mut().zip(&raw) {
                *pair = stock::attribute(byte);
            }
        }
    }
    Some(pairs)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BankSource {
    Session,
    /// A valid FMP2 or FMP3 state record.
    Marker,
    /// A legacy FMP1 record.
    Legacy,
    /// No Multiboot state: the historical bank 0.
    None,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

enum Copy {
    Valid { generation: u32, bank: u8 },
    Legacy { bank: u8 },
    Missing,
    Corrupt,
}

fn read_copy(flash: &mut impl FlashRead, base: u32) -> Result<Copy, Problem> {
    let mut record = [0u8; 24];
    if !flash.read(base, &mut record) {
        return Err(Problem::Io);
    }
    let word = |at: usize| {
        u32::from_le_bytes([record[at], record[at + 1], record[at + 2], record[at + 3]])
    };
    Ok(match word(0) {
        0xFFFF_FFFF => Copy::Missing,
        0x3150_4D46 => {
            // FMP1: { magic, index, ~index } where index is slot and bank.
            let (index, inverse) = (record[4], record[5]);
            if !inverse == index && index < BANKS {
                Copy::Legacy { bank: index }
            } else {
                Copy::Corrupt
            }
        }
        magic @ (0x3250_4D46 | 0x3350_4D46) => {
            let version2 = magic == 0x3250_4D46;
            let (slot, slot_inv, bank, bank_inv) = (record[16], record[17], record[18], record[19]);
            let image = word(8);
            let valid = !slot_inv == slot
                && slot < BANKS
                && (version2 || (!bank_inv == bank && bank < BANKS))
                && image != 0
                && image <= APP_REGION
                && crc32(&record[..20]) == word(20);
            if valid {
                Copy::Valid {
                    generation: word(4),
                    bank: if version2 { slot } else { bank },
                }
            } else {
                Copy::Corrupt
            }
        }
        _ => Copy::Corrupt,
    })
}

/// The active settings bank, resolved like Fusion's boot: the newest valid record
/// of the two redundant copies, then a legacy record, else bank 0 when both are
/// erased. A damaged or unreadable state is an error, never a guess.
pub fn resolve_bank(flash: &mut impl FlashRead) -> Result<(u8, BankSource), Problem> {
    let a = read_copy(flash, STATE_A)?;
    let b = read_copy(flash, STATE_B)?;
    match (&a, &b) {
        (
            Copy::Valid {
                generation: ga,
                bank: ba,
            },
            Copy::Valid {
                generation: gb,
                bank: bb,
            },
        ) => {
            let b_newer = (gb.wrapping_sub(*ga) as i32) > 0;
            Ok((if b_newer { *bb } else { *ba }, BankSource::Marker))
        }
        (Copy::Valid { bank, .. }, _) | (_, Copy::Valid { bank, .. }) => {
            Ok((*bank, BankSource::Marker))
        }
        (Copy::Legacy { bank }, _) | (_, Copy::Legacy { bank }) => Ok((*bank, BankSource::Legacy)),
        (Copy::Missing, Copy::Missing) => Ok((0, BankSource::None)),
        _ => Err(Problem::Corrupt),
    }
}

pub fn bank_base(bank: u8) -> u32 {
    if bank == 0 || bank >= BANKS {
        0
    } else {
        BANK1 + u32::from(bank - 1) * BANK_SIZE
    }
}

/// Settings ClearWave uses, with Fusion's fallbacks for erased or invalid values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub squelch: u8,
    pub dual_watch: u8,
    /// 0 is off, 1..=60 are five-second intervals, 61 is always on.
    pub backlight: u8,
    /// Fifteen-second intervals. Zero disables locking.
    pub auto_lock: u8,
    /// 0 stops, 1..=80 wait for silence, 81..=104 use a fixed timer.
    pub scan_resume: u8,
    pub active_vfo: u8,
    pub battery_type: u8,
    pub battery_mode: u8,
    pub light_on_receive: bool,
    /// What each VFO shows: a memory channel (0..1024) or a frequency channel (1024..=1030).
    pub screen: [u16; 2],
}

/// The parts of a 16-byte channel or VFO record ClearWave shows today.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Record {
    pub frequency_10hz: u32,
    pub modulation: Modulation,
    pub narrow: bool,
    pub step_10hz: u32,
    /// Shift, offset, codes and reverse.
    pub repeater: clearwave_ui::repeater::Repeater,
    /// Per-channel power, busy lock and transmit lock.
    pub tx: clearwave_ui::repeater::TxOptions,
}

impl Record {
    /// Decode a record; `None` for an erased or zero frequency.
    pub fn decode(bytes: &[u8; 16]) -> Option<Self> {
        let frequency_10hz = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
        if frequency_10hz == 0 || frequency_10hz == u32::MAX {
            return None;
        }
        let modulation = match bytes[11] >> 4 {
            1 => Modulation::Am,
            2 => Modulation::Usb,
            _ => Modulation::Fm,
        };
        let narrow = bytes[12] != 0xFF && bytes[12] & 0b10 != 0;
        let step = *STEPS_10HZ.get(usize::from(bytes[14])).unwrap_or(&1250);
        Some(Self {
            frequency_10hz,
            modulation,
            narrow,
            step_10hz: step,
            repeater: clearwave_ui::repeater::Repeater::from_record(bytes),
            tx: clearwave_ui::repeater::TxOptions::from_record(bytes),
        })
    }
}

/// What one VFO is showing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VfoState {
    pub record: Record,
    /// The memory channel, when the VFO shows one.
    pub channel: Option<u16>,
    pub name: [u8; 12],
}

impl VfoState {
    pub fn name(&self) -> &[u8] {
        let end = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        &self.name[..end]
    }
}

/// A radio's storage, opened read-only on the active bank.
pub struct Storage<F: FlashRead> {
    flash: RefCell<F>,
    layout: Layout,
    base: u32,
    bank: u8,
    source: BankSource,
    valid: [u32; 32],
    scan: RefCell<(u8, [u32; 32])>,
    mix: u32,
    groups: [u16; 26],
    count: usize,
}

impl<F: FlashRead> Storage<F> {
    pub fn open(mut flash: F) -> Result<Self, Problem> {
        // Stock storage has no Fusion state, or stock audio where it would be.
        let resolved = resolve_bank(&mut flash);
        if matches!(resolved, Ok((_, BankSource::None)) | Err(Problem::Corrupt))
            && is_stock(&mut flash)?
        {
            return Self::index(flash, 0, BankSource::None, Layout::Stock);
        }
        let (bank, source) = resolved?;
        Self::index(flash, bank, source, Layout::Fusion)
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    fn index(flash: F, bank: u8, source: BankSource, layout: Layout) -> Result<Self, Problem> {
        let mut s = Self {
            flash: RefCell::new(flash),
            layout,
            base: 0,
            bank,
            source,
            valid: [0; 32],
            scan: RefCell::new((25, [0; 32])),
            mix: 0,
            groups: [0; 26],
            count: 0,
        };
        let flash = s.flash.get_mut();
        let all = &mut s.scan.get_mut().1;
        s.base = scan_into(
            flash,
            bank,
            layout,
            &mut s.valid,
            all,
            &mut s.mix,
            &mut s.groups,
        )?;
        s.count = ones(&s.valid);
        Ok(s)
    }

    fn preview(&self) -> clearwave_ui::BankPreview {
        preview_of(
            &mut *self.flash.borrow_mut(),
            self.layout,
            self.base,
            &self.valid,
        )
    }

    /// Replace the catalog index with a freshly read one.
    fn adopt(&mut self, (base, valid, all, mix, groups): Parts) {
        self.base = base;
        self.valid = valid;
        self.scan = RefCell::new((25, all));
        self.mix = mix;
        self.groups = groups;
        self.count = ones(&valid);
    }

    /// Re-read the active bank, after an edit.
    fn reindex(&mut self) {
        if let Ok(next) = scan_index(self.flash.get_mut(), self.bank, self.layout) {
            self.adopt(next);
        }
    }

    /// Build a complete index before replacing the current one. No state record is written.
    pub fn select_bank(&mut self, bank: u8) -> bool {
        if bank == self.bank {
            return true;
        }
        let flash = self.flash.get_mut();
        let Ok(next) = scan_index(flash, bank, self.layout) else {
            return false;
        };
        if preview_of(flash, self.layout, next.0, &next.1)
            .first
            .is_none()
        {
            return false;
        }
        self.adopt(next);
        self.bank = bank;
        self.source = BankSource::Session;
        true
    }

    pub fn bank(&self) -> (u8, BankSource) {
        (self.bank, self.source)
    }

    fn read<const N: usize>(&self, address: u32) -> Option<[u8; N]> {
        let mut out = [0u8; N];
        self.flash
            .borrow_mut()
            .read(address, &mut out)
            .then_some(out)
    }

    fn banked<const N: usize>(&self, offset: u32) -> Option<[u8; N]> {
        self.read(self.base + offset)
    }

    pub fn is_channel(&self, channel: u16) -> bool {
        channel < self.layout.channels()
            && self.valid[usize::from(channel) / 32] & (1 << (channel % 32)) != 0
    }

    /// Count preceding channels in the bitmap once, even on a full radio.
    pub fn channel_rank(&self, channel: u16) -> Option<usize> {
        if !self.is_channel(channel) {
            return None;
        }
        let word = usize::from(channel) / 32;
        let before = self.valid[word] & ((1u32 << (channel % 32)) - 1);
        let rank = self.valid[..word]
            .iter()
            .map(|w| w.count_ones() as usize)
            .sum::<usize>()
            + before.count_ones() as usize;
        Some(rank)
    }

    pub fn neighbour(&self, channel: u16, up: bool) -> Option<u16> {
        let rank = self.channel_rank(channel)?;
        let next = if up { rank + 1 } else { rank + self.count - 1 };
        self.channel_at(next % self.count)
    }

    /// The `rank`-th saved channel, in channel order.
    pub fn channel_at(&self, rank: usize) -> Option<u16> {
        let mut seen = 0;
        for (word_index, &word) in self.valid.iter().enumerate() {
            let here = word.count_ones() as usize;
            if rank < seen + here {
                let mut bits = word;
                for _ in 0..(rank - seen) {
                    bits &= bits - 1;
                }
                return Some((word_index * 32) as u16 + bits.trailing_zeros() as u16);
            }
            seen += here;
        }
        None
    }

    /// Up to 10 printable characters, as Fusion stores them.
    pub fn name(&self, channel: u16) -> [u8; 12] {
        let address = self.base + self.layout.names() + u32::from(channel) * 16;
        read_name(&mut *self.flash.borrow_mut(), address)
    }

    pub fn channel(&self, channel: u16) -> Option<Record> {
        if !self.is_channel(channel) {
            return None;
        }
        Record::decode(&self.record_bytes(u32::from(channel) * 16)?)
    }

    /// A 16-byte channel or VFO record at a bank offset, in Fusion's encoding.
    fn record_bytes(&self, offset: u32) -> Option<[u8; 16]> {
        read_record(
            &mut *self.flash.borrow_mut(),
            self.layout,
            self.base + offset,
        )
    }

    pub fn settings(&self) -> Settings {
        if self.layout == Layout::Stock {
            return self.stock_settings();
        }
        let [display] = self.banked(SETTINGS + 0x157).unwrap_or([0]);
        let general: [u8; 16] = self.banked(SETTINGS).unwrap_or([0xFF; 16]);
        let selection: [u8; 12] = self.banked(SETTINGS + 0x10).unwrap_or([0xFF; 12]);
        let timers: [u8; 2] = self.banked(SETTINGS + 0xAD).unwrap_or([0xff; 2]);
        let more: [u8; 2] = self.banked(SETTINGS + 0xC3).unwrap_or([0xFF; 2]);
        let word = |i: usize| u16::from_le_bytes([selection[i * 2], selection[i * 2 + 1]]);
        let screen = |vfo: usize| {
            let channel = word(vfo * 3);
            if channel <= FREQ_CHANNEL_LAST {
                channel
            } else {
                DEFAULT_FREQ_CHANNEL
            }
        };
        Settings {
            squelch: if general[1] < 10 { general[1] } else { 1 },
            backlight: if general[13] <= 61 { general[13] } else { 12 },
            auto_lock: if timers[1] <= 40 { timers[1] } else { 0 },
            scan_resume: if timers[0] <= 104 { timers[0] } else { 14 },
            dual_watch: if general[12] <= 3 { general[12] } else { 1 },
            active_vfo: if more[0] < 2 { more[0] } else { 0 },
            battery_mode: ((display >> 2) & 3).min(2),
            light_on_receive: display & 0x80 != 0,
            battery_type: if more[1] < 5 { more[1] } else { 0 },
            screen: [screen(0), screen(1)],
        }
    }

    /// The same settings from stock storage. Stock stores single-byte channel
    /// numbers and its own step tables; fields stock lacks keep defaults.
    fn stock_settings(&self) -> Settings {
        let general: [u8; 16] = self.read(stock::GENERAL).unwrap_or([0xFF; 16]);
        let screen: [u8; 6] = self.read(stock::SCREEN).unwrap_or([0xFF; 6]);
        let options: [u8; 0x1D] = self.read(stock::OPTIONS).unwrap_or([0xFF; 0x1D]);
        let pick = |v| stock::screen(v).unwrap_or(DEFAULT_FREQ_CHANNEL);
        Settings {
            squelch: if general[1] < 10 { general[1] } else { 1 },
            backlight: stock::backlight(general[13]),
            // Stock locks the keypad after a fixed delay when this is on.
            auto_lock: if options[6] == 1 { 2 } else { 0 },
            scan_resume: stock::scan_resume(options[5]),
            dual_watch: if general[12] <= 3 { general[12] } else { 1 },
            active_vfo: if options[0x1B] < 2 { options[0x1B] } else { 0 },
            battery_mode: 0,
            light_on_receive: false,
            battery_type: if options[0x1C] < 5 { options[0x1C] } else { 0 },
            screen: [pick(screen[0]), pick(screen[3])],
        }
    }

    /// What `vfo` shows: its memory channel, or its frequency-channel record.
    pub fn vfo(&self, vfo: usize, settings: &Settings) -> Option<VfoState> {
        let screen = settings.screen[vfo.min(1)];
        if screen < MR_CHANNELS {
            let record = self.channel(screen)?;
            return Some(VfoState {
                record,
                channel: Some(screen),
                name: self.name(screen),
            });
        }
        let band = u32::from(screen - FREQ_CHANNEL_FIRST);
        let records = match self.layout {
            Layout::Fusion => VFO_RECORDS,
            Layout::Stock => stock::VFO_RECORDS,
        };
        let record =
            Record::decode(&self.record_bytes(records + band * 32 + vfo.min(1) as u32 * 16)?)?;
        Some(VfoState {
            record,
            channel: None,
            name: [0; 12],
        })
    }

    /// The raw battery ADC reading at 7.60 V from the shared calibration sector,
    /// with Fusion's nominal fallback outside its accepted range.
    /// Read a logical (EEPROM-compatible) range for the serial protocol,
    /// through Fusion's address map and the active bank. Unmapped bytes read
    /// as 0xFF. Read-only.
    pub fn read_logical(&self, offset: u16, out: &mut [u8]) -> bool {
        use clearwave_ui::serial::{Physical, physical};
        let locate = |i: usize| {
            let logical = u16::try_from(usize::from(offset) + i).ok()?;
            if self.layout == Layout::Stock {
                return stock::physical(logical);
            }
            Some(match physical(logical)? {
                Physical::Banked(a) => self.base + a,
                Physical::Shared(a) => a,
            })
        };
        let mut i = 0;
        while i < out.len() {
            let Some(start) = locate(i) else {
                out[i] = 0xFF;
                i += 1;
                continue;
            };
            // One flash transaction for each physically contiguous run.
            let mut end = i + 1;
            while end < out.len() && locate(end) == Some(start + (end - i) as u32) {
                end += 1;
            }
            if !self.flash.borrow_mut().read(start, &mut out[i..end]) {
                return false;
            }
            i = end;
        }
        true
    }

    /// A channel's scan list: 0 off, 1–24, 25 all lists.
    pub fn scan_list(&self, channel: u16) -> u8 {
        let block = u32::from(channel) / 32;
        attribute_block(&mut *self.flash.borrow_mut(), self.layout, self.base, block).map_or(
            0,
            |a| {
                let list = a[usize::from(channel) % 32][1];
                if list <= 25 { list } else { 0 }
            },
        )
    }

    /// The nine factory power-amplifier bias bytes for a transmit band, from
    /// the shared calibration sector. Read-only; ClearWave never writes it.
    pub fn tx_calibration(&self, band: clearwave_ui::txpower::Band) -> Option<[u8; 9]> {
        self.read::<9>(clearwave_ui::txpower::calibration_address(band))
    }

    /// RSSI open/close, noise open/close and glitch close/open. Each
    /// threshold occupies a separate 16-byte row of the calibration sector.
    pub fn squelch(&self, level: u8) -> Squelch {
        if level == 0 {
            return Squelch::OPEN;
        }
        let table = |base: u32| {
            let mut raw = [0; 6];
            for (i, value) in raw.iter_mut().enumerate() {
                let address = base + u32::from(level.min(9)) + i as u32 * 0x10;
                *value = self.read::<1>(address).unwrap_or([0xff])[0];
            }
            squelch_thresholds(raw)
        };
        Squelch { low: table(0x01_0060), high: table(0x01_0000) }
    }

    pub fn vox_thresholds(&self) -> Option<(u16, u16)> {
        // Fusion VOX level 5 (index 4).
        let on = u16::from_le_bytes(self.read::<2>(0x10158)?);
        let off = u16::from_le_bytes(self.read::<2>(0x10170)?);
        (on > off && on <= 2047 && off > 0).then_some((on, off))
    }

    pub fn battery_calibration(&self) -> u16 {
        match self.read::<2>(BATTERY_CALIBRATION) {
            Some(raw) => match u16::from_le_bytes(raw) {
                value @ 1500..=3500 => value,
                _ => 2000,
            },
            None => 2000,
        }
    }
}

impl<F: FlashRead> ChannelCatalog for Storage<F> {
    fn rank_of(&self, id: u16) -> Option<usize> {
        self.channel_rank(id)
    }
    fn active_bank(&self) -> u8 {
        self.bank
    }
    fn preview_bank(&self, bank: u8) -> Option<clearwave_ui::BankPreview> {
        if bank == self.bank {
            return Some(self.preview());
        }
        let mut flash = self.flash.borrow_mut();
        let (base, valid, ..) = scan_index(&mut *flash, bank, self.layout).ok()?;
        Some(preview_of(&mut *flash, self.layout, base, &valid))
    }
    fn count(&self) -> usize {
        self.count
    }

    fn by_id(&self, id: u16) -> Option<ChannelRow> {
        let record = self.channel(id)?;
        Some(ChannelRow {
            id,
            name: self.name(id),
            frequency_10hz: record.frequency_10hz,
        })
    }

    fn list_count(&self, list: u8) -> usize {
        list.checked_sub(1)
            .and_then(|i| self.groups.get(usize::from(i)))
            .copied()
            .unwrap_or(0) as usize
    }

    fn list_label(&self, list: u8) -> [u8; 3] {
        if !(1..=24).contains(&list) || self.layout == Layout::Stock {
            return [0; 3];
        }
        self.banked(0x880e + u32::from(list - 1) * 4)
            .unwrap_or_default()
    }

    fn scan_id(&self, index: usize, list: u8) -> Option<u16> {
        let id = self.channel_at(index)?;
        if !(1..=26).contains(&list) {
            return None;
        }
        // Keep only the selected list. The default All mask is built at boot.
        let mut scan = self.scan.borrow_mut();
        if scan.0 != list {
            let mut selected = [0u32; 32];
            for (word, bits) in selected.iter_mut().enumerate() {
                if self.valid[word] == 0 {
                    continue;
                }
                let attrs = attribute_block(
                    &mut *self.flash.borrow_mut(),
                    self.layout,
                    self.base,
                    word as u32,
                )?;
                for (i, pair) in attrs.iter().enumerate() {
                    let member = pair[1];
                    if pair[0] & 0x80 != 0 || !(1..=25).contains(&member) {
                        continue;
                    }
                    if member == 25
                        || list == 25
                        || member == list
                        || (list == 26 && self.mix & (1 << (member - 1)) != 0)
                    {
                        *bits |= 1 << i;
                    }
                }
            }
            *scan = (list, selected);
        }
        if scan.1[usize::from(id) / 32] & (1 << (id % 32)) == 0 {
            return None;
        }
        let record = self.channel(id)?;
        (1_800_000..=130_000_000)
            .contains(&record.frequency_10hz)
            .then_some(id)
    }

    fn get(&self, index: usize) -> Option<ChannelRow> {
        let id = self.channel_at(index)?;
        let record = self.channel(id)?;
        Some(ChannelRow {
            id,
            name: self.name(id),
            frequency_10hz: record.frequency_10hz,
        })
    }
}

pub use clearwave_ui::battery_percent;

mod edit;
pub mod setup;
pub mod stock;
pub use edit::{
    ChannelEdit, FlashWrite, Recovery, STAGE_DATA, STAGE_INTENT, app_header_sector, channel_record,
    commit_patch, editable,
};

#[cfg(test)]
mod tests;
