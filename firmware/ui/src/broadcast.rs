// SPDX-License-Identifier: Apache-2.0
//! One bit per 100 kHz position. Seek visits each other position at most once.
use super::{Key, RadioRequest, Screen, Ui};

const LOW: u16 = 875;
const HIGH: u16 = 1080;
const COUNT: u16 = HIGH - LOW + 1;

pub(super) struct Broadcast {
    pub station: u16,
    pub entry: u16,
    pub saved: [u8; 26],
    pub empty_band: bool,
    origin: Option<u16>,
    tuned_at: u32,
}

impl Broadcast {
    pub const fn new() -> Self {
        Self {
            station: 1000,
            entry: 0,
            saved: [0; 26],
            empty_band: false,
            origin: None,
            tuned_at: 0,
        }
    }

    fn bit(&self) -> (usize, u8) {
        let n = self.station - LOW;
        (usize::from(n / 8), 1 << (n % 8))
    }

    pub fn marked(&self) -> bool {
        let (index, mask) = self.bit();
        self.saved[index] & mask != 0
    }

    pub fn committed(&self) -> u16 {
        self.origin.unwrap_or(self.station)
    }

    pub fn seeking(&self) -> bool {
        self.origin.is_some()
    }

    fn step(&mut self, forward: bool) {
        self.station = LOW + (self.station - LOW + if forward { 1 } else { COUNT - 1 }) % COUNT;
    }
}

impl Ui {
    pub(super) fn fm_key(&mut self, key: Key) -> Option<RadioRequest> {
        let fm = &mut self.fm;
        fm.empty_band = false;
        if let Some(origin) = fm.origin.take() {
            fm.station = origin;
        } else {
            match key {
                Key::Up | Key::Down => {
                    fm.step(key == Key::Up);
                    fm.entry = 0;
                }
                Key::Digit(d @ 0..=9) if fm.entry < 1000 => {
                    fm.entry = fm.entry * 10 + u16::from(d);
                    return None;
                }
                Key::Star if fm.entry != 0 => {
                    fm.entry /= 10;
                    return None;
                }
                Key::Star => {
                    let start = fm.station;
                    loop {
                        fm.step(true);
                        if fm.station == start {
                            return None;
                        }
                        if fm.marked() {
                            break;
                        }
                    }
                }
                Key::Menu if fm.entry == 0 => {
                    let (index, mask) = fm.bit();
                    fm.saved[index] ^= mask;
                    return None;
                }
                Key::Menu if (LOW..=HIGH).contains(&fm.entry) => {
                    fm.station = fm.entry;
                    fm.entry = 0;
                }
                Key::Scan if fm.entry == 0 => {
                    fm.origin = Some(fm.station);
                    fm.step(true);
                    fm.tuned_at = self.now;
                }
                Key::Exit if fm.entry != 0 => {
                    fm.entry = 0;
                    return None;
                }
                Key::Exit | Key::Function => {
                    fm.entry = 0;
                    self.screen = if key == Key::Exit {
                        Screen::Apps
                    } else {
                        Screen::Radio
                    };
                    return Some(RadioRequest::FmRadio(None));
                }
                _ => return None,
            }
        }
        Some(RadioRequest::FmRadio(Some(fm.station)))
    }

    pub fn fm_seeking(&self) -> bool {
        self.screen == Screen::Fm && self.fm.seeking()
    }

    /// The host samples only after the tuner has had time to settle.
    pub fn fm_probe(&self) -> Option<u16> {
        (self.fm_seeking() && self.now.wrapping_sub(self.fm.tuned_at) >= 160)
            .then_some(self.fm.station)
    }

    /// Returns the next tuning request, or None to keep the current station.
    pub fn fm_sample(&mut self, locked: bool) -> Option<u16> {
        self.fm_probe()?;
        let fm = &mut self.fm;
        if locked {
            fm.origin = None;
            return None;
        }
        fm.step(true);
        fm.tuned_at = self.now;
        if Some(fm.station) == fm.origin {
            fm.origin = None;
            fm.empty_band = true;
        }
        Some(fm.station)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DisplaySettings;

    fn radio() -> Ui {
        let mut ui = Ui::new(DisplaySettings::default());
        ui.screen = Screen::Fm;
        ui.fm.station = HIGH;
        ui
    }

    #[test]
    fn presets_cover_the_whole_dial_and_wrap() {
        let mut ui = radio();
        for _ in 0..COUNT {
            assert!(!ui.fm.marked());
            ui.fm_key(Key::Menu);
            ui.fm_key(Key::Up);
        }
        assert_eq!(ui.fm.station, HIGH);
        for n in LOW..HIGH {
            assert_eq!(ui.fm_key(Key::Star), Some(RadioRequest::FmRadio(Some(n))));
            ui.fm_key(Key::Menu);
            assert!(!ui.fm.marked());
        }
        ui.fm_key(Key::Star);
        assert_eq!(ui.fm.station, HIGH);
        ui.fm_key(Key::Menu);
        assert_eq!(ui.fm_key(Key::Star), None);
    }

    #[test]
    fn empty_seek_is_bounded_even_across_clock_wrap() {
        let mut ui = radio();
        let mut now = u32::MAX - 90;
        ui.tick(now);
        ui.fm_key(Key::Scan);
        for n in LOW..HIGH {
            ui.tick(now.wrapping_add(159));
            assert_eq!(ui.fm_probe(), None);
            now = now.wrapping_add(160);
            ui.tick(now);
            assert_eq!(ui.fm_probe(), Some(n));
            assert_eq!(ui.fm_sample(false), Some(n + 1));
        }
        assert!(ui.fm.empty_band && !ui.fm_seeking());
        assert_eq!(ui.fm.station, HIGH);
    }
}
