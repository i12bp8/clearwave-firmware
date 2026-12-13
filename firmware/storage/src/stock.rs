// SPDX-License-Identifier: Apache-2.0
//! Quansheng's own 7.x firmware for the UV-K5 V3 and UV-K1 keeps the original
//! UV-K5 EEPROM map on SPI flash. These facts come from the logical-address
//! table the stock 0x051B read handler uses (17 ranges at 0x08012D08 in K5 V3
//! 7.00.11 and 0x08012B2C in K1 7.03.01, identical) and from the reconstructed
//! factory flash UV Studio publishes. Read only: records are translated to
//! Fusion's encoding at this boundary, and the first-start setup converts the
//! radio to ClearWave's own layout before anything is written.

use crate::FREQ_CHANNEL_FIRST;

/// 200 memory channels, then seven frequency channels (200–206).
pub const CHANNELS: u16 = 200;
/// Logical 0x0C80: 7 bands × 2 VFOs × 16 bytes, Fusion's arrangement.
pub const VFO_RECORDS: u32 = 0x1000;
/// Logical 0x0D60: one attribute byte per channel.
pub const ATTRIBUTES: u32 = 0x2000;
/// Logical 0x0E70: squelch, dual watch and backlight, as Fusion's 0xA000.
pub const GENERAL: u32 = 0x4000;
/// Logical 0x0E80: screen, memory and frequency channel of A, then of B.
pub const SCREEN: u32 = 0x5000;
/// Logical 0x0E90: keys, scan resume, keypad lock, then at +0x1B the
/// transmitting VFO and battery type.
pub const OPTIONS: u32 = 0x7000;
/// Logical 0x0F50: 16-byte names, up to 10 characters.
pub const NAMES: u32 = 0xE000;
/// The first word of the stock boot-logo sector (`0x9ABC5A5A`).
pub const LOGO_MAGIC: [u8; 4] = [0x5A, 0x5A, 0xBC, 0x9A];
pub const LOGO: u32 = 0x01_1000;

/// Logical start and physical address of each range, for serial reads.
const MAP: [(u16, u32); 16] = [
    (0x0000, 0x00_0000),
    (0x0C80, 0x00_1000),
    (0x0D60, 0x00_2000),
    (0x0E40, 0x00_3000),
    (0x0E70, 0x00_4000),
    (0x0E80, 0x00_5000),
    (0x0E88, 0x00_6000),
    (0x0E90, 0x00_7000),
    (0x0EE0, 0x00_8000),
    (0x0F18, 0x00_9000),
    (0x0F30, 0x00_A000),
    (0x0F40, 0x00_B000),
    (0x0F50, 0x00_E000),
    (0x1C00, 0x00_F000),
    (0x1E00, 0x01_0000),
    (0x3000, 0x01_1000),
];

/// Where a stock logical address lives. Above 0x3000 the stock window runs
/// across ClearWave's own sectors; only the logo sector is served.
pub fn physical(logical: u16) -> Option<u32> {
    if logical >= 0x4000 {
        return None;
    }
    let i = MAP.iter().rposition(|&(start, _)| start <= logical)?;
    Some(MAP[i].1 + u32::from(logical - MAP[i].0))
}

/// A stock attribute byte as Fusion's pair: band, then scan list (1, 2, or
/// 25 for both; 0 for neither). Bits 7 and 6 are lists 1 and 2.
pub fn attribute(byte: u8) -> [u8; 2] {
    if byte == 0xFF {
        return [0xFF, 0xFF];
    }
    let list = match byte >> 6 {
        0b11 => 25,
        0b10 => 1,
        0b01 => 2,
        _ => 0,
    };
    [byte & 0x3F, list]
}

/// Stock byte 12: reverse (bit 0), narrow (1), power Low/Mid/High (bits 2–3)
/// and busy lock (4). Fusion: power 1–7 in bits 2–4, busy lock at 5, and a
/// transmit lock at 6 that stock does not have (it always obeys its band).
pub fn record_in(mut r: [u8; 16]) -> [u8; 16] {
    let f = r[12];
    if f != 0xFF {
        // Stock Low is the least power ClearWave offers: never more than asked.
        let power = [1, 6, 7][usize::from(f >> 2 & 3).min(2)];
        r[12] = f & 3 | power << 2 | (f >> 4 & 1) << 5 | 1 << 6;
    }
    r
}

/// A stock screen-channel byte in ClearWave's numbering.
pub fn screen(value: u8) -> Option<u16> {
    match u16::from(value) {
        v if v < CHANNELS => Some(v),
        v @ 200..=206 => Some(FREQ_CHANNEL_FIRST + v - 200),
        _ => None,
    }
}

/// Stock backlight steps (off, 5 s, 10 s, 20 s, 1 min, 2 min, 4 min, on) in
/// ClearWave's five-second units.
pub fn backlight(value: u8) -> u8 {
    *[0, 1, 2, 4, 12, 24, 48, 61]
        .get(usize::from(value))
        .unwrap_or(&12)
}

/// Stock scan resume: time operated (5 s), carrier operated, search (stop).
pub fn scan_resume(value: u8) -> u8 {
    match value {
        0 => 81,
        1 => 4,
        2 => 0,
        _ => 14,
    }
}
