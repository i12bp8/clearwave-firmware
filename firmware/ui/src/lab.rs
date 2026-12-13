// SPDX-License-Identifier: Apache-2.0
//! Radio Lab over the cable. Always available: receive tuning records and
//! remote key presses. Lab never sends addresses or executable code here.
//!
//! A remote key is handled exactly like a press on the keypad, except where
//! the owner's own hand is the safeguard or work is in progress: an install
//! while it is being written, the Transmit settings page
//! (band, power, limits and PTT mode change only on the radio), and cable
//! import approval. There is no remote PTT.
use super::{Key, RadioRequest, Screen, Ui};

/// Record type of a remote key press; byte 1 is the key code below.
pub const REMOTE_KEY: u8 = 6;

/// Remote key codes. PTT has none.
pub fn key_from_code(code: u8) -> Option<Key> {
    Some(match code {
        0 => Key::Menu,
        1 => Key::Exit,
        2 => Key::Up,
        3 => Key::Down,
        4..=13 => Key::Digit(code - 4),
        14 => Key::Star,
        15 => Key::Scan,
        16 => Key::Function,
        17 => Key::LowerSide,
        _ => return None,
    })
}

impl Ui {
    /// Lab may offer installs and removals and send receive tuning. Every
    /// write still waits for M on the radio's own review screen, and an
    /// offer never interrupts a screen only the owner's keys may use.
    pub fn lab_linked(&self) -> bool {
        !self.locked() && !self.remote_blocked()
    }

    /// Screens that only the physical keypad may operate.
    pub fn remote_blocked(&self) -> bool {
        matches!(self.screen, Screen::Transmit | Screen::Cable | Screen::Setup)
            || (self.screen == Screen::Install && !self.install_done())
    }

    /// A remote key press, or None when the record is not one or this screen
    /// needs the owner's hand.
    pub fn remote_key(&self, data: &[u8; 16]) -> Option<Key> {
        if data[0] != REMOTE_KEY || self.remote_blocked() {
            return None;
        }
        key_from_code(data[1])
    }

    /// Receive tuning records: step, switch VFO, tune to a frequency.
    pub fn lab_command(&mut self, data: &[u8; 16]) -> Option<RadioRequest> {
        if !self.lab_linked() || self.remote_blocked() {
            return None;
        }
        match data[0] {
            1 | 2 => Some(RadioRequest::Step { up: data[0] == 1 }),
            3 => Some(RadioRequest::SwitchVfo),
            4 => {
                let frequency_10hz = u32::from_le_bytes(data[1..5].try_into().ok()?);
                if !(1_800_000..=130_000_000).contains(&frequency_10hz) {
                    return None;
                }
                Some(RadioRequest::TuneFrequency { frequency_10hz })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: u8) -> [u8; 16] {
        let mut d = [0; 16];
        d[0] = REMOTE_KEY;
        d[1] = code;
        d
    }

    #[test]
    fn lab_is_always_linked_and_rejects_templates() {
        let mut ui = Ui::new(Default::default());
        let mut step = [0; 16];
        step[0] = 1;
        assert_eq!(ui.lab_command(&step), Some(RadioRequest::Step { up: true }));
        ui.tick(120_000);
        assert_eq!(ui.lab_command(&step), Some(RadioRequest::Step { up: true }), "link expired");
        let timer = *b"\x05\x01\x05\x00Break       ";
        assert_eq!(ui.lab_command(&timer), None);
    }

    #[test]
    fn remote_keys_cover_the_keypad_but_not_ptt_or_owner_screens() {
        let mut ui = Ui::new(Default::default());
        assert_eq!(ui.remote_key(&key(0)), Some(Key::Menu));
        assert_eq!(ui.remote_key(&key(9)), Some(Key::Digit(5)));
        assert_eq!(ui.remote_key(&key(17)), Some(Key::LowerSide));
        assert_eq!(ui.remote_key(&key(18)), None);
        assert!((0..=255).filter_map(key_from_code).all(|k| k != Key::Ptt));
        let mut tune = [0; 16];
        tune[0] = 4;
        tune[1..5].copy_from_slice(&14_552_500u32.to_le_bytes());
        for screen in [Screen::Install, Screen::Transmit, Screen::Cable] {
            ui.screen = screen;
            assert_eq!(ui.remote_key(&key(0)), None, "{screen:?}");
            assert_eq!(ui.lab_command(&tune), None, "{screen:?}");
        }
        ui.screen = Screen::Transmit;
        assert!(!ui.lab_linked(), "an offer could interrupt the Transmit page");
        ui.screen = Screen::Apps;
        assert_eq!(ui.remote_key(&key(1)), Some(Key::Exit));
        assert!(ui.lab_linked());
    }
}
