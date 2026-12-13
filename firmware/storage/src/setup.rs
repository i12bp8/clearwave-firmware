// SPDX-License-Identifier: Apache-2.0
//! First-start setup: the owner presses M on the welcome screen and the radio
//! is wiped to one clean ClearWave layout, the same on every radio whatever it
//! ran before. The installer has already required a downloaded backup.
//!
//! Erased: configuration bank 0 (`0x000000`), the old boot logo, ClearWave's
//! staging and journal, the previous firmware's RF log (`0x011000`–`0x01FFFF`
//! except the setup sector), banks 1–4, the bank marker, installed apps and
//! stock voice prompts (`0x0C0000`–`0x1C9FFF`). Never touched: calibration
//! (`0x010000`), Fusion's stored firmware copies (`0x020000`–`0x0BFFFF`) and its
//! assets and reserve (`0x1CA000` on). Then PMR446 channels 1–16 are written
//! and the setup record goes last, so a power cut simply asks again.

use crate::{FlashRead, edit::FlashWrite, edit::channel_record};

/// ClearWave's setup record. Unassigned by Fusion and blank on stock.
pub const SETUP: u32 = 0x01_3000;
const MAGIC: &[u8; 8] = b"CWSETUP1";
const SECTOR: u32 = 0x1000;

/// Ranges the setup erases, half-open and sector aligned.
pub const WIPE: [(u32, u32); 4] = [
    (0x00_0000, 0x01_0000),
    (0x01_1000, SETUP),
    (0x01_4000, 0x02_0000),
    (0x0C_0000, 0x1C_A000),
];

/// Sectors the setup may erase.
pub fn wipe_sector(sector: u32) -> bool {
    sector.is_multiple_of(SECTOR)
        && (sector == SETUP || WIPE.iter().any(|&(a, b)| (a..b).contains(&sector)))
}

/// Pages the setup programs: bank 0's records, names, attributes and list
/// names, its screen selection, and the setup record.
pub fn program_target(address: u32) -> bool {
    matches!(
        address & !(SECTOR - 1),
        0x0000 | 0x4000 | 0x8000 | 0xA000 | SETUP
    )
}

fn record() -> [u8; 16] {
    let mut r = [0xFF; 16];
    r[..8].copy_from_slice(MAGIC);
    r[8..12].copy_from_slice(&1u32.to_le_bytes());
    let crc = crate::crc32(&r[..12]);
    r[12..].copy_from_slice(&crc.to_le_bytes());
    r
}

/// Whether this radio has been set up. `None` when the flash does not answer.
pub fn is_set_up(flash: &mut impl FlashRead) -> Option<bool> {
    let mut found = [0u8; 16];
    flash.read(SETUP, &mut found).then(|| found == record())
}

fn blank(flash: &mut impl FlashRead, sector: u32) -> Option<bool> {
    let mut chunk = [0u8; 64];
    for offset in (0..SECTOR).step_by(64) {
        if !flash.read(sector + offset, &mut chunk) {
            return None;
        }
        if chunk != [0xFF; 64] {
            return Some(false);
        }
    }
    Some(true)
}

/// Erase a sector unless it is already blank, then check it reads blank.
fn clear(f: &mut impl FlashWrite, sector: u32) -> bool {
    blank(f, sector) == Some(true) || (f.erase(sector) && blank(f, sector) == Some(true))
}

/// PMR446 channel `n` (0–15): 446.00625 MHz + n × 12.5 kHz.
pub fn pmr(n: u16) -> u32 {
    44_600_625 + u32::from(n) * 1_250
}

/// Wipe and write the starter channels. `progress` receives 0–100. One
/// attempt for every operation: the first failure returns false and the
/// setup record stays absent.
pub fn set_up(f: &mut impl FlashWrite, progress: &mut dyn FnMut(u8)) -> bool {
    if !clear(f, SETUP) {
        return false;
    }
    let total: u32 = WIPE.iter().map(|(a, b)| (b - a) / SECTOR).sum();
    let mut done = 0;
    for &(start, end) in &WIPE {
        for sector in (start..end).step_by(SECTOR as usize) {
            if !clear(f, sector) {
                return false;
            }
            done += 1;
            progress((done * 95 / total) as u8);
        }
    }
    // PMR446 1–16: narrow FM, 6.25 kHz steps, list 1 "PMR", global power.
    let mut page = [0xFFu8; 256];
    for n in 0..16u16 {
        let r = channel_record(
            pmr(n),
            clearwave_ui::Modulation::Fm,
            true,
            2,
            clearwave_ui::repeater::Repeater::NONE,
            clearwave_ui::repeater::TxOptions::DEFAULT,
        );
        page[usize::from(n) * 16..][..16].copy_from_slice(&r);
    }
    if !f.program(0x0000, &page) {
        return false;
    }
    page = [0; 256];
    for n in 0..16u8 {
        let name = &mut page[usize::from(n) * 16..][..6];
        name[..4].copy_from_slice(b"PMR ");
        if n < 9 {
            name[4] = b'1' + n;
        } else {
            name[4] = b'1';
            name[5] = b'0' + n - 9;
        }
    }
    let mut attributes = [0u8; 32];
    for pair in attributes.chunks_exact_mut(2) {
        pair.copy_from_slice(&[5, 1]); // 400–470 MHz band, scan list 1
    }
    // Screen A and B: memory channel 0 (PMR 1), frequency channel 400–470 MHz.
    let mut screens = [0u8; 12];
    for (i, word) in [0u16, 0, 1030, 1030, 0, 1030].iter().enumerate() {
        screens[i * 2..][..2].copy_from_slice(&word.to_le_bytes());
    }
    let ok = f.program(0x4000, &page)
        && f.program(0x8000, &attributes)
        && f.program(0x880E, b"PMR\0")
        && f.program(0xA00C, &[0]) // dual watch off: listen on PMR 1 only
        && f.program(0xA010, &screens)
        && f.program(SETUP, &record())
        && is_set_up(f) == Some(true);
    if ok {
        progress(100);
    }
    ok
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wipe_keeps_calibration_firmware_copies_and_assets() {
        assert!(!wipe_sector(0x01_0000), "calibration");
        for kept in [0x02_0000, 0x0B_F000, 0x1C_A000, 0x1F_F000] {
            assert!(!wipe_sector(kept), "{kept:#x}");
        }
        for wiped in [
            0, 0xA000, 0x01_1000, 0x01_6000, 0x01_8000, 0x0C_0000, 0x10_0000, 0x10_2000, 0x19_6000,
        ] {
            assert!(wipe_sector(wiped), "{wiped:#x}");
        }
        assert!(!wipe_sector(0x0100), "unaligned");
        assert!(!program_target(0x01_0000) && program_target(0x880E) && program_target(SETUP + 8));
        assert_eq!(pmr(15), 44_619_375);
    }
}
