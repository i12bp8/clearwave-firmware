// SPDX-License-Identifier: Apache-2.0
//! Driver for the PY25Q16 SPI flash on SPI2 (PA0 clock, PA1 data out, PA2 data
//! in, PA3 chip select). Reads anywhere. Erase and program are confined to
//! [`Journal`]'s two settings sectors, the channel-edit staging sectors, the
//! active bank configuration, boot logo sector and installed-app area. The owner's
//! first-start setup ([`Setup`]) alone may wipe the old firmware's data; it
//! never touches calibration.

use clearwave_storage::FlashRead;

use crate::board::{clear, set};
use crate::regs::*;

const CS: u32 = 1 << 3;
const RXNE: u32 = 1;
const TXE: u32 = 1 << 1;
const BSY: u32 = 1 << 7;
const WIP: u8 = 1;
const WEL: u8 = 2;

pub struct SpiFlash(());

fn transfer(byte: u8) -> u8 {
    while read(SPI2 + SPI_SR) & TXE == 0 {}
    write8(SPI2 + SPI_DR, byte);
    while read(SPI2 + SPI_SR) & RXNE == 0 {}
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

        let id = select(|| {
            transfer(0x9F);
            [transfer(0xFF), transfer(0xFF), transfer(0xFF)]
        })?;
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
        read_bytes(address, out)
    }
}

fn read_bytes(address: u32, out: &mut [u8]) -> bool {
    select(|| {
        command(0x03, address);
        for slot in out {
            *slot = transfer(0xFF);
        }
    })
    .is_some()
}

/// Channel edits: only ClearWave's two staging sectors and a configuration
/// bank's channel, name and attribute sectors can be erased or programmed.

/// `clearwave_storage::edit` stages every rewrite so a power cut cannot lose
/// a sector.
fn edit_allowed(address: u32) -> bool {
    let sector = address & !0xFFF;
    sector == clearwave_storage::STAGE_DATA
        || sector == clearwave_storage::STAGE_INTENT
        || (0..5)
            .any(|bank| clearwave_storage::editable(clearwave_storage::bank_base(bank), sector))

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
        erase_sector(address)
    }

    fn program(&mut self, address: u32, data: &[u8]) -> bool {
        edit_allowed(address) && program_page(address, data)
    }
}

/// The first-start setup's own handle. Only the owner's M on the welcome
/// screen creates one. It may erase the ranges in
/// [`clearwave_storage::setup::WIPE`] and the setup sector, and program only
/// the starter pages and the setup record; calibration is outside both.
pub struct Setup(SpiFlash);

impl Setup {
    pub fn open() -> Option<Self> {
        SpiFlash::open().map(Self)
    }
}

impl FlashRead for Setup {
    fn read(&mut self, address: u32, out: &mut [u8]) -> bool {
        self.0.read(address, out)
    }
}

impl clearwave_storage::FlashWrite for Setup {
    fn erase(&mut self, address: u32) -> bool {
        clearwave_storage::setup::wipe_sector(address) && erase_sector(address)
    }

    fn program(&mut self, address: u32, data: &[u8]) -> bool {
        clearwave_storage::setup::program_target(address) && program_page(address, data)
    }
}

/// ClearWave's settings journal: two 4 KiB sectors in shared flash that Fusion
/// v7.0.0 leaves unused (its map ends the boot logo at 0x11FFF and starts the
/// RF log at 0x18000). Each sector holds one 256-byte copy. These two
/// addresses are the only ones the journal can erase or program.
pub const JOURNAL: [u32; 2] = [0x01_6000, 0x01_7000];

/// Write access confined to [`JOURNAL`]. A failed operation is never retried.
pub struct Journal(());

// SPI2 is full duplex. Drain any old replies with CS high so that the
// status byte always belongs to the command we just clocked out.
fn select<R>(f: impl FnOnce() -> R) -> Option<R> {
    let mut remaining = 4;
    while read(SPI2 + SPI_SR) & RXNE != 0 {
        if remaining == 0 {
            return None;
        }
        read8(SPI2 + SPI_DR);
        remaining -= 1;
    }
    clear(GPIOA, CS);
    let r = f();
    // Keep CS low through the last clock edge, even if RXNE came first.
    let idle = (0..256).any(|_| read(SPI2 + SPI_SR) & BSY == 0);
    set(GPIOA, CS);
    idle.then_some(r)
}

fn command(op: u8, address: u32) {
    transfer(op);
    for byte in address.to_be_bytes()[1..].iter() {
        transfer(*byte);
    }
}

fn status() -> Option<u8> {
    select(|| {
        transfer(0x05);
        transfer(0xFF)
    })
}

/// A completed program or erase also clears the write-enable latch.
fn wait_ready() -> bool {
    let start = crate::board::millis();
    loop {
        let Some(sr) = status() else { return false };
        if sr & WIP == 0 {
            return sr & WEL == 0;
        }
        if crate::board::millis().wrapping_sub(start) >= 2_000 {
            return false;
        }
        crate::board::delay_us(10);
    }
}

fn write_enable() -> bool {
    wait_ready()
        && select(|| transfer(0x06)).is_some()
        && status().is_some_and(|sr| sr & (WIP | WEL) == WEL)
}

fn erase_sector(address: u32) -> bool {
    write_enable()
        && select(|| command(0x20, address)).is_some()
        && wait_ready()
        && select(|| {
            command(0x03, address);
            (0..0x1000).all(|_| transfer(0xFF) == 0xFF)
        }) == Some(true)
}

fn program_page(address: u32, data: &[u8]) -> bool {
    if data.is_empty() || data.len() > 256 - (address as usize & 255) || !write_enable() {
        return false;
    }
    select(|| {
        command(0x02, address);
        for &byte in data {
            transfer(byte);
        }
    })
    .is_some()
        && wait_ready()
        // The chip may silently ignore a command. Compare in place before
        // advancing the caller's offset, without a second page on the stack.
        && select(|| {
            command(0x03, address);
            data.iter().all(|&byte| transfer(0xFF) == byte)
        }) == Some(true)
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
    }) == Some(true)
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
        if let Some(&base) = JOURNAL.get(index)
            && !read_bytes(base, &mut page)
        {
            page.fill(0xFF);
        }
        page
    }

    fn replace(&mut self, index: usize, page: &clearwave_ui::preferences::Page) -> bool {
        let Some(&base) = JOURNAL.get(index) else {
            return false;
        };
        ours(base) && erase_sector(base) && program_page(base, page)
    }
}

// Fusion's boot artwork sector. Never expose this to general channel writes.
// Commit the magic last. The trailer lets us detect torn or damaged records.
const ART: u32 = 0x011000;
const MAGIC: &[u8; 8] = b"F4HWNLGO";

pub fn boot_art(pixels: &mut [u8; 1024]) -> bool {
    let mut tag = [0; 8];
    read_bytes(ART, &mut tag) && &tag == MAGIC
        && read_bytes(ART + 8, pixels)
        && read_bytes(ART + 1032, &mut tag)
        && (tag == [255; 8] || (&tag[..4] == b"CWB1"
            && tag[4..] == clearwave_ui::app::crc32(pixels).to_le_bytes()))
}

pub fn save_art(pixels: &[u8; 1024]) -> bool {
    let mut tag = [0; 8];
    let mut header = [0; 8];
    if !read_bytes(ART, &mut header) || !read_bytes(ART + 1032, &mut tag) {
        return false;
    }
    let ours = &tag[..4] == b"CWB1";
    if !(ours || tag == [255; 8]) || !(header == [255; 8] || &header == MAGIC
        || (ours && header.iter().zip(MAGIC).all(|(&x, &m)| x == 255 || x == m))) {
        return false;
    }
    // Never erase unrecognised data elsewhere in this sector.
    let used = if ours || &header == MAGIC { 1040 } else { 0 };
    if select(|| {
        command(0x03, ART + used);
        (used..4096).all(|_| transfer(0xff) == 0xff)
    }) != Some(true) || !erase_sector(ART) {
        return false;
    }
    tag[..4].copy_from_slice(b"CWB1");
    tag[4..].copy_from_slice(&clearwave_ui::app::crc32(pixels).to_le_bytes());
    if !program_page(ART + 1032, &tag) { return false; }
    let mut pos = 0;
    while pos < pixels.len() {
        let address = ART + 8 + pos as u32;
        let end = (pos + 256 - (address as usize & 255)).min(pixels.len());
        if !program_page(address, &pixels[pos..end]) { return false; }
        pos = end;
    }
    program_page(ART, MAGIC)
}
