// SPDX-License-Identifier: Apache-2.0
//! Shared by the radio and the browser. Each 32-byte instruction is fetched
//! from the package assets. No dynamic allocation, native calls or raw I/O
//! are exposed to programs. Yield to EXIT even on a loop without SHOW.
pub trait Device {
    fn fetch(&self, offset: u16, line: &mut [u8; 32]) -> bool;
    fn clear(&mut self);
    fn text(&mut self, x: u8, y: u8, text: &[u8]);
    fn tiny(&mut self, x: u8, y: u8, text: &[u8]);
    fn rect(&mut self, x: u8, y: u8, w: u8, h: u8);
    /// Only the browser preview provides an in-memory peer.
    fn simulate(&mut self, _op: u8, _text: &[u8]) -> bool {
        false
    }
    fn tune(&mut self, frequency: u32) -> bool;
    fn strength(&self) -> u32;
    fn sound(&mut self, on: bool);
}

pub struct Machine {
    pc: u16,
    vars: [u32; 8],
    home: u32,
    history: [u8; 64],
}

impl Machine {
    pub const fn new(home: u32) -> Self {
        Self {
            pc: 0,
            vars: [0; 8],
            home,
            history: [0; 64],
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
                13 | 18 | 21 | 22 => {
                    let Some(text) = line.get(8..8 + usize::from(a)) else {
                        return 0;
                    };
                    match op {
                        13 => device.text(x, y, text),
                        18 => device.tiny(x, y, text),
                        _ if device.simulate(op, text) => {}
                        _ => return 0,
                    }
                }
                14 | 19 => {
                    let mut n = *v;
                    let mut buf = [0; 11];
                    let mut i = 11;
                    loop {
                        i -= 1;
                        buf[i] = b'0' + (n % 10) as u8;
                        n /= 10;
                        if op == 19 && i == 6 {
                            i -= 1;
                            buf[i] = b'.';
                        }
                        if n == 0 && (op == 14 || i < 5) {
                            break;
                        }
                    }
                    device.text(x, y, &buf[i..]);
                }
                15 => {
                    let span = u32::from(128u8.saturating_sub(x));
                    device.rect(x, y, (((*v).min(511) * span + 255) / 511) as u8, 4);
                }
                16 => return value.clamp(20, 2000),
                17 if a > 0 && b > 0 && x.saturating_add(a) <= 128 && y.saturating_add(b) <= 64 => {
                    device.rect(x, y, a, b)
                }
                20 if y <= 48 => {
                    self.history.copy_within(1.., 0);
                    self.history[63] = ((*v).min(511).div_ceil(32)) as u8;
                    for (i, &height) in self.history.iter().enumerate() {
                        if height > 0 {
                            device.rect(i as u8 * 2, y + 16 - height, 1, height);
                        }
                    }
                }
                _ => return 0,
            }
        }
        0
    }
}
