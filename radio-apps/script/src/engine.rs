// SPDX-License-Identifier: Apache-2.0
//! Shared by the radio and the browser. Each 32-byte instruction is fetched
//! from the package assets. No dynamic allocation, native calls or raw I/O
//! are exposed to programs. Yield to EXIT even on a loop without SHOW.
pub trait Device {
    fn fetch(&self, offset: u16, line: &mut [u8; 32]) -> bool;
    fn clear(&mut self);
    fn text(&mut self, x: u8, y: u8, text: &[u8]);
    fn bar(&mut self, x: u8, y: u8, width: u8);
    fn tune(&mut self, frequency: u32) -> bool;
    fn strength(&self) -> u32;
    fn sound(&mut self, on: bool);
}

pub struct Machine {
    pc: u16,
    vars: [u32; 8],
    home: u32,
}

impl Machine {
    pub const fn new(home: u32) -> Self {
        Self {
            pc: 0,
            vars: [0; 8],
            home,
        }
    }

    /// Return milliseconds until the next frame, zero for an invalid program.
    pub fn run(&mut self, device: &mut impl Device, key: u8) -> u32 {
        for _ in 0..96 {
            let mut line = [0; 32];
            if self.pc >= 125 || !device.fetch(self.pc * 32, &mut line) {
                return 0;
            }
            self.pc += 1;
            let [op, reg, x, y, a, b, c, d, ..] = line;
            let value = u32::from_le_bytes([a, b, c, d]);
            let Some(v) = self.vars.get_mut(reg as usize) else {
                return 0;
            };
            match op {
                1 => *v = value,
                2 => *v = v.wrapping_add(value),
                3 => self.pc = x.into(),
                4..=6 => {
                    if match op {
                        4 => *v == value,
                        5 => *v < value,
                        _ => *v > value,
                    } {
                        self.pc = x.into();
                    }
                }
                7 => {
                    if y == key {
                        self.pc = x.into();
                    }
                }
                8 => *v = self.home,
                9 => {
                    if !(1_800_000..=130_000_000).contains(v) || !device.tune(*v) {
                        return 0;
                    }
                }
                10 => *v = device.strength(),
                11 => device.sound(value == 1),
                12 => device.clear(),
                13 => {
                    let Some(text) = line.get(8..8 + usize::from(a)) else {
                        return 0;
                    };
                    device.text(x, y, text);
                }
                14 => {
                    let mut n = *v;
                    let mut buf = [0; 10];
                    let mut i = 10;
                    loop {
                        i -= 1;
                        buf[i] = b'0' + (n % 10) as u8;
                        n /= 10;
                        if n == 0 {
                            break;
                        }
                    }
                    device.text(x, y, &buf[i..]);
                }
                15 => {
                    let span = u32::from(128u8.saturating_sub(x));
                    device.bar(x, y, (((*v).min(511) * span + 255) / 511) as u8);
                }
                16 => return value.clamp(20, 2000),
                _ => return 0,
            }
        }
        0
    }
}
