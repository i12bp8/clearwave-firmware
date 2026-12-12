// SPDX-License-Identifier: Apache-2.0
//! Lab accepts fixed data records. No addresses, executable code or remote key events.
use super::{Key, RadioRequest, Screen, Ui};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    Closed,
    Linked,
}

pub(super) struct Lab {
    pub page: Page,
    at: u32,
}
impl Lab {
    pub const fn new() -> Self {
        Self { page: Page::Closed, at: 0 }
    }
    pub fn close(&mut self) {
        self.page = Page::Closed;
    }
    pub fn tick(&mut self, now: u32) -> bool {
        if self.page == Page::Linked && now.wrapping_sub(self.at) >= 60_000 {
            self.close();
            return true;
        }
        false
    }
}

impl Ui {
    pub fn lab_linked(&self) -> bool {
        self.screen == Screen::Lab && self.lab.page == Page::Linked
    }
    /// Only the physical keypad can enter Linked.
    pub fn lab_command(&mut self, data: &[u8; 16]) -> Option<RadioRequest> {
        if !self.lab_linked() || self.locked() {
            return None;
        }
        let request = match data[0] {
            1 | 2 => Some(RadioRequest::Step { up: data[0] == 1 }),
            3 => Some(RadioRequest::SwitchVfo),
            4 => {
                let frequency_10hz = u32::from_le_bytes(data[1..5].try_into().ok()?);
                if !(1_800_000..=130_000_000).contains(&frequency_10hz) {
                    return None;
                }
                Some(RadioRequest::TuneFrequency { frequency_10hz })
            }
            _ => return None,
        };
        self.lab.at = self.now;
        request
    }
    pub(super) fn lab_key(&mut self, key: Key) {
        let lab = &mut self.lab;
        match (lab.page, key) {
            (_, Key::Function) => {
                lab.close();
                self.screen = Screen::Radio;
            }
            (Page::Closed, Key::Exit) => self.screen = Screen::Apps,
            (_, Key::Exit) => lab.close(),
            (Page::Closed, Key::Menu) => {
                lab.page = Page::Linked;
                lab.at = self.now;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_needs_local_opt_in_expires_and_rejects_templates() {
        let mut ui = Ui::new(Default::default());
        let mut step = [0; 16];
        step[0] = 1;
        let timer = *b"\x05\x01\x05\x00Break       ";
        ui.screen = Screen::Lab;
        assert!(ui.lab_command(&step).is_none());
        ui.lab_key(Key::Menu);
        assert_eq!(ui.lab_command(&step), Some(RadioRequest::Step { up: true }));
        ui.tick(60_000);
        assert!(!ui.lab_linked());
        ui.lab_key(Key::Menu);
        assert_eq!(ui.lab_command(&timer), None);
        assert!(ui.lab_linked());
        ui.lab_key(Key::Exit);
        assert!(!ui.lab_linked());
    }
}
