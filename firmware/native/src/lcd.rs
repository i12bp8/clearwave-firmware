// SPDX-License-Identifier: Apache-2.0
//! ST7565 128×64 LCD on SPI1. The init sequence and the 4-column offset are the
//! panel facts from Fusion v7.0.0 (App/driver/st7565.c).

use crate::board::{clear, delay_ms, set, spi1_transfer};
use crate::regs::{GPIOA, GPIOB};

const A0: u32 = 1 << 6; // PA6: low = command, high = data
const CS: u32 = 1 << 2; // PB2

fn command(byte: u8) {
    clear(GPIOA, A0);
    spi1_transfer(byte);
}

fn data(byte: u8) {
    set(GPIOA, A0);
    spi1_transfer(byte);
}

/// Contrast (electronic volume), 0–63.
pub const CONTRAST: u8 = 31;

pub fn contrast(level: u8) {
    clear(GPIOB, CS);
    command(0x81);
    command(21 + level.clamp(1, 15));
    set(GPIOB, CS);
}

pub fn init() {
    clear(GPIOB, CS);
    command(0xAE); // display off while the controller RAM is undefined
    command(0xE2); // software reset
    delay_ms(120);
    for byte in [
        0xA2, // bias 1/9
        0xC0, // COM normal
        0xA1, // SEG reversed
        0xA6, // not inverted
        0xA4, // normal display
        0x24, // regulation ratio 5.0
        0x81, // electronic volume follows
        CONTRAST,
    ] {
        command(byte);
    }
    // Bring up the booster, regulator and follower in steps.
    command(0x2B);
    delay_ms(1);
    command(0x2E);
    delay_ms(1);
    for _ in 0..4 {
        command(0x2F);
    }
    delay_ms(40);
    command(0x40); // start line 0
    set(GPIOB, CS);
    blit(&[0; 1024]);
    clear(GPIOB, CS);
    command(0xAF); // display on
    set(GPIOB, CS);
}

/// Turn the panel off for auto-off sleep, or back on. Its RAM is kept.
pub fn power(on: bool) {
    clear(GPIOB, CS);
    command(if on { 0xAF } else { 0xAE });
    set(GPIOB, CS);
}

/// Send a full frame: 8 pages of 128 columns, bit 0 at the top of each page.
pub fn blit(pages: &[u8; 1024]) {
    clear(GPIOB, CS);
    command(0x40);
    for (page, row) in pages.chunks_exact(128).enumerate() {
        command(0xB0 | page as u8);
        command(0x10); // column 4: high nibble 0
        command(0x04); // low nibble 4
        for &byte in row {
            data(byte);
        }
    }
    set(GPIOB, CS);
}

/// Mirror the last displayed pixels. The caller initializes this from the
/// boot logo, which is already on screen before the first UI update.
pub struct Display {
    // While Lab stages an image, bypass the diff cache and blit whole frames.
    pub(crate) shown: [u8; 1024],
    pub(crate) staging: bool,
}

impl Display {
    /// A blank screen, for restarts into and out of app mode.
    pub fn blank() -> Self {
        Self::start(false)
    }

    /// One constructor for both starts, so a caller choosing at run time
    /// reserves a single 1 KiB frame: the logo, or a blank screen.
    pub fn start(logo: bool) -> Self {
        let mut shown = [0; 1024];
        if logo && (crate::flash::SpiFlash::open().is_none() || !crate::flash::boot_art(&mut shown)) {
            crate::logo::unpack(&mut shown);
        }
        blit(&shown);
        Self { shown, staging: false }
    }

    pub fn present(&mut self, next: &[u8; 1024]) {
        if self.staging {
            blit(next);
            return;
        }
        let mut selected = false;
        for (page, (old, new)) in self
            .shown
            .chunks_exact_mut(128)
            .zip(next.chunks_exact(128))
            .enumerate()
        {
            let mut first_span = true;
            let mut x = 0;
            while x < 128 {
                if old[x] == new[x] {
                    x += 1;
                    continue;
                }
                let start = x;
                let mut end = x + 1;
                // Only the two column commands repeat on this page. Bridge ties.
                while end < 128 && end - x <= 3 {
                    if old[end] != new[end] {
                        x = end;
                    }
                    end += 1;
                }
                x += 1;
                if !selected {
                    clear(GPIOB, CS);
                    selected = true;
                }
                let column = (start + 4) as u8;
                if first_span {
                    command(0xb0 | page as u8);
                    first_span = false;
                }
                command(0x10 | (column >> 4));
                command(column & 15);
                set(GPIOA, A0);
                for i in start..x {
                    spi1_transfer(new[i]);
                    old[i] = new[i];
                }
            }
        }
        if selected {
            set(GPIOB, CS);
        }
    }
}
