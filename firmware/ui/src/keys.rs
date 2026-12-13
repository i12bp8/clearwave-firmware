// SPDX-License-Identifier: Apache-2.0
//! Session keypad preferences. The fixed M then star sequence always works.
use super::{Key, RadioRequest, Screen, Ui, move_selection};

pub(super) const ACTIONS: [&[u8]; 8] = [
    b"Scan",
    b"Tune",
    b"Channels",
    b"A/B",
    b"Apps",
    b"Settings",
    b"Lock",
    b"Reverse",
];
pub(super) const LOCK_COUNT: usize = 41;

pub(super) struct Keys {
    pub page: bool,
    pub values: [usize; 3],
    pub edit: Option<usize>,
    pub locked: bool,
    pub armed: bool,
    last: u32,
}

impl Keys {
    pub const fn new() -> Self {
        Self {
            page: false,
            values: [0, 0, 1],
            edit: None,
            locked: false,
            armed: false,
            last: 0,
        }
    }
    pub fn tick(&mut self, now: u32, home: bool) -> bool {
        if !home {
            self.last = now;
            return false;
        }
        let elapsed = now.wrapping_sub(self.last);
        if self.locked {
            if self.armed && elapsed >= 2500 {
                self.armed = false;
                return true;
            }
        } else if self.values[0] != 0 && elapsed >= self.values[0] as u32 * 15000 {
            self.locked = true;
            return true;
        }
        false
    }
    pub fn input(&mut self, key: Key, now: u32) -> bool {
        if key == Key::Ptt {
            return true;
        }
        self.last = now;
        if !self.locked {
            return false;
        }
        if self.armed && key == Key::Star {
            self.locked = false;
        }
        self.armed = key == Key::Menu;
        true
    }
}

impl Ui {
    pub fn locked(&self) -> bool {
        self.keys.locked
    }
    pub fn unlock_pending(&self) -> bool {
        self.keys.armed
    }
    pub fn key_settings(&self) -> bool {
        self.screen == Screen::Settings && self.keys.page
    }

    pub(super) fn lock(&mut self) {
        self.screen = Screen::Radio;
        self.keys.locked = true;
        self.keys.armed = false;
        self.keys.page = false;
    }
    pub(super) fn side_action(&mut self, upper: bool) -> Option<RadioRequest> {
        self.shortcut = true;
        match self.keys.values[if upper { 1 } else { 2 }] {
            0 => {
                self.scan.error = false;
                self.screen = Screen::Scan;
            }
            1 => {
                self.control_row = 0;
                self.screen = Screen::Controls;
            }
            2 => self.screen = Screen::Channels,
            3 => return Some(RadioRequest::SwitchVfo),
            4 => self.open_apps(),
            5 => { self.settings_row = 0; self.keys.page = false; self.screen = Screen::Settings; }
            7 => return Some(RadioRequest::ToggleReverse),
            _ => self.lock(),
        }
        None
    }
    pub(super) fn key_preferences(&mut self, key: Key) {
        let row = self.settings_row;
        if let Some(value) = self.keys.edit {
            let n = if row == 0 { LOCK_COUNT } else { ACTIONS.len() };
            match key {
                Key::Menu => {
                    self.keys.values[row] = value;
                    self.keys.edit = None;
                }
                Key::Exit => self.keys.edit = None,
                Key::Function => {
                    self.keys.edit = None;
                    self.screen = Screen::Radio;
                }
                Key::Digit(n @ 0..=9) if row == 0 => self.keys.edit = Some(n as usize * 4),
                Key::Up => self.keys.edit = Some((value + 1) % n),
                Key::Down => self.keys.edit = Some((value + n - 1) % n),
                _ => {}
            }
            return;
        }
        match key {
            Key::Up | Key::Down => self.settings_row = move_selection(row, 4, key),
            Key::Digit(n @ 1..=4) => self.settings_row = usize::from(n - 1),
            Key::Menu if row == 3 => self.lock(),
            Key::Menu => self.keys.edit = Some(self.keys.values[row]),
            // Back to Settings, on the Keys row.
            Key::Exit | Key::Star => {
                self.keys.page = false;
                self.settings_row = super::row::KEYS;
            }
            Key::Function => self.screen = Screen::Radio,
            _ => {}
        }
    }
}
