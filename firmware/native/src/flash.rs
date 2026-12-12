// SPDX-License-Identifier: Apache-2.0
//! Driver for the PY25Q16 SPI flash on SPI2 (PA0 clock, PA1 data out, PA2 data
//! in, PA3 chip select). Reads anywhere. Erase and program are confined to
//! [`Journal`]'s two settings sectors, the channel-edit staging sectors, the
//! active bank's channel sectors and the installed-app area. Calibration,
//! settings, the logo and Fusion's own apps are never written.

use clearwave_storage::FlashRead;

use crate::board::{clear, set};
use crate::regs::*;

const CS: u32 = 1 << 3;

pub struct SpiFlash(());

fn transfer(byte: u8) -> u8 {
    while read(SPI2 + SPI_SR) & (1 << 1) == 0 {}
    write8(SPI2 + SPI_DR, byte);
    while read(SPI2 + SPI_SR) & 1 == 0 {}
    read8(SPI2 + SPI_DR)
}

impl SpiFlash {
    /// Configure SPI2 and check that a flash chip answers. Chip select (PA3) is
    /// already an idle-high output from `board::init`.
    pub fn open() -> Option<Self> {
        modify(RCC_APBENR1, 0, 1 << 14);
        for pin in 0..3 {
            modify(GPIOA + PUPDR, 0b11 << (pin * 2), 0b01 << (pin * 2));
            modify(GPIOA + OSPEEDR, 0b11 << (pin * 2), 0b11 << (pin * 2));
        }
        // PA0 = AF8 (SPI2 clock), PA1 and PA2 = AF9 (SPI2 data).
        modify(GPIOA + AFRL, 0xFFF, 0x998);
        for pin in 0..3 {
            modify(GPIOA + MODER, 0b11 << (pin * 2), 0b10 << (pin * 2));
        }
        // Master, clock idle high, second edge, software chip select, 48 MHz / 4.
        let cr1 = 0b11 | (1 << 2) | (0b001 << 3) | (1 << 8) | (1 << 9);
        write(SPI2 + SPI_CR1, cr1);
        write(SPI2 + SPI_CR1, cr1 | (1 << 6));

        clear(GPIOA, CS);
        transfer(0x9F);
        let id = [transfer(0xFF), transfer(0xFF), transfer(0xFF)];
        set(GPIOA, CS);
        // No chip, or a stuck bus, reads as all zeros or all ones.
        let present = id != [0x00; 3] && id != [0xFF; 3];
        present.then_some(Self(()))
    }
}

impl FlashRead for SpiFlash {
    fn read(&mut self, address: u32, out: &mut [u8]) -> bool {
        if address >= 0x20_0000 || out.len() > 0x20_0000 - address as usize {
            return false;
        }
        clear(GPIOA, CS);
        transfer(0x03);
        for byte in address.to_be_bytes()[1..].iter() {
            transfer(*byte);
        }
        for slot in out.iter_mut() {
            *slot = transfer(0xFF);
        }
        set(GPIOA, CS);
        true
    }
}

/// Channel edits: only ClearWave's two staging sectors and a configuration
/// bank's channel, name and attribute sectors can be erased or programmed.
/// `clearwave_storage::edit` stages every rewrite so a power cut cannot lose
/// a sector.
fn edit_allowed(address: u32) -> bool {
    let sector = address & !0xFFF;
    sector == clearwave_storage::STAGE_DATA
        || sector == clearwave_storage::STAGE_INTENT
        || (0..5).any(|bank| clearwave_storage::editable(clearwave_storage::bank_base(bank), sector))
        || app_sector(sector)
}

/// Any sector of the installed-app area. The installer chooses only slots that
/// do not hold a Fusion app; this guard keeps writes inside the area.
fn app_sector(sector: u32) -> bool {
    use clearwave_ui::app::{REGION, SLOT_BYTES, SLOTS};
    (REGION..REGION + u32::from(SLOTS) * SLOT_BYTES).contains(&sector)
}

impl clearwave_storage::FlashWrite for SpiFlash {
    fn erase(&mut self, address: u32) -> bool {
        if address & 0xFFF != 0 || !edit_allowed(address) {
            return false;
        }
        select(|| transfer(0x06));
        select(|| command(0x20, address));
        wait_ready()
    }

    fn program(&mut self, address: u32, data: &[u8]) -> bool {
        let page_end = (address | 0xFF) + 1;
        if !edit_allowed(address) || data.is_empty() || address + data.len() as u32 > page_end {
            return false;
        }
        select(|| transfer(0x06));
        select(|| {
            command(0x02, address);
            for byte in data {
                transfer(*byte);
            }
        });
        wait_ready()
    }
}

/// ClearWave's settings journal: two 4 KiB sectors in shared flash that Fusion
/// v7.0.0 leaves unused (its map ends the boot logo at 0x11FFF and starts the
/// RF log at 0x18000). Each sector holds one 256-byte copy. These two
/// addresses are the only flash this firmware can erase or program.
pub const JOURNAL: [u32; 2] = [0x01_6000, 0x01_7000];

/// Write access confined to [`JOURNAL`]. A failed operation is never retried.
pub struct Journal(());

fn select<R>(f: impl FnOnce() -> R) -> R {
    clear(GPIOA, CS);
    let r = f();
    set(GPIOA, CS);
    r
}

fn command(op: u8, address: u32) {
    transfer(op);
    for byte in address.to_be_bytes()[1..].iter() {
        transfer(*byte);
    }
}

/// Poll the status register until the write-in-progress bit clears. Sector
/// erase takes up to a few hundred milliseconds; give up after two seconds.
fn wait_ready() -> bool {
    let start = crate::board::millis();
    loop {
        let status = select(|| {
            transfer(0x05);
            transfer(0xFF)
        });
        if status & 1 == 0 {
            return true;
        }
        if crate::board::millis().wrapping_sub(start) > 2_000 {
            return false;
        }
    }
}

/// True when a journal sector is blank or holds a ClearWave record (possibly
/// torn by a power cut) in its first page and nothing after it. Anything else
/// came from another firmware or tool, so ClearWave refuses to erase it.
fn ours(base: u32) -> bool {
    select(|| {
        command(0x03, base);
        let mut empty_record = true;
        for offset in 0..0x1000usize {
            let byte = transfer(0xFF);
            if offset < 4 {
                // Programming only clears bits, so a torn header is a prefix.
                if byte != b"CWP1"[offset] && byte != 0xFF {
                    return false;
                }
                empty_record &= byte == 0xFF;
            } else if (offset >= 0x100 || empty_record) && byte != 0xFF {
                return false;
            }
        }
        true
    })
}

impl Journal {
    /// Only use after [`SpiFlash::open`] has configured SPI2 and found a chip.
    pub fn new() -> Self {
        Self(())
    }
}

impl clearwave_ui::preferences::Pages for Journal {
    fn read(&self, index: usize) -> clearwave_ui::preferences::Page {
        let mut page = [0xFF; 256];
        if let Some(&base) = JOURNAL.get(index) {
            select(|| {
                command(0x03, base);
                for slot in page.iter_mut() {
                    *slot = transfer(0xFF);
                }
            });
        }
        page
    }

    fn replace(&mut self, index: usize, page: &clearwave_ui::preferences::Page) -> bool {
        let Some(&base) = JOURNAL.get(index) else {
            return false;
        };
        if !ours(base) {
            return false;
        }
        // Write enable, 4 KiB sector erase, write enable, 256-byte page program.
        select(|| transfer(0x06));
        select(|| command(0x20, base));
        if !wait_ready() {
            return false;
        }
        select(|| transfer(0x06));
        select(|| {
            command(0x02, base);
            for byte in page {
                transfer(*byte);
            }
        });
        wait_ready()
    }
}
