// SPDX-License-Identifier: Apache-2.0

pub const WIDTH: usize = 128;
pub const HEIGHT: usize = 64;
pub const FRAME_BYTES: usize = WIDTH * HEIGHT / 8;

#[repr(transparent)]
pub struct Framebuffer {
    pages: [u8; FRAME_BYTES],
}

impl Framebuffer {
    pub const fn new() -> Self {
        Self {
            pages: [0; FRAME_BYTES],
        }
    }

    /// ST7565 layout: eight vertical pixels per byte, lowest bit at the top.
    pub fn pages(&self) -> &[u8; FRAME_BYTES] {
        &self.pages
    }

    pub fn pixel(&self, x: usize, y: usize) -> bool {
        x < WIDTH && y < HEIGHT && self.pages[y / 8 * WIDTH + x] & (1 << (y % 8)) != 0
    }

    pub(crate) fn clear(&mut self) {
        self.pages.fill(0);
    }

    pub(crate) fn invert(&mut self) {
        for byte in &mut self.pages {
            *byte = !*byte;
        }
    }

    pub(crate) fn fill(&mut self, x: usize, y: usize, w: usize, h: usize, ink: bool) {
        let right = x.saturating_add(w).min(WIDTH);
        let bottom = y.saturating_add(h).min(HEIGHT);
        if x >= right || y >= bottom {
            return;
        }
        for page in y / 8..=(bottom - 1) / 8 {
            let top_bit = y.saturating_sub(page * 8);
            let bottom_bit = (bottom - page * 8).min(8);
            let mask = ((1_u16 << bottom_bit) - (1_u16 << top_bit)) as u8;
            let start = page * WIDTH;
            for byte in &mut self.pages[start + x..start + right] {
                if ink {
                    *byte |= mask;
                } else {
                    *byte &= !mask;
                }
            }
        }
    }
}

impl Default for Framebuffer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clips_edges_and_preserves_lcd_page_order() {
        let mut frame = Framebuffer::new();
        frame.fill(127, 62, usize::MAX, usize::MAX, true);
        frame.fill(4, 7, 1, 2, true);
        assert_eq!(frame.pages()[4], 0b1000_0000);
        assert_eq!(frame.pages()[128 + 4], 0b0000_0001);
        assert_eq!(frame.pages()[1023], 0b1100_0000);
        frame.fill(127, 62, 1, 1, false);
        assert!(frame.pixel(127, 63));
        assert!(!frame.pixel(127, 62));
        assert!(!frame.pixel(128, 63));
    }
}
