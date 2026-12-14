// SPDX-License-Identifier: Apache-2.0
//! The Sound page: audio level, FM and AM receive profiles and the noise gate.
//! Register values are Fusion v7.0.0's (`App/radio.c` audio profiles,
//! `BK4819_SetRxAudioGain`); the host applies them through [`Sound`].
use super::{Key, Screen, Ui};

pub const FM_PROFILES: [&[u8]; 5] = [b"Flat", b"Clean", b"Mid", b"Boost", b"Max"];
pub const AM_PROFILES: [&[u8]; 3] = [b"Sharp", b"Stock", b"Open"];
pub(super) const ROWS: usize = 5;
pub(super) const LEVELS: usize = 16;

/// What the receiver applies at every tune.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    /// Receive audio gain, 2–62 (Fusion's AF gain 2, default 58).
    pub gain: u8,
    pub fm: u8,
    pub am: u8,
    /// Mute the hiss between words.
    pub gate: bool,
    pub narrower: bool,
}

impl Sound {
    pub const DEFAULT: Sound = Sound {
        gain: 58,
        fm: 0,
        am: 0,
        gate: false,
        narrower: false,
    };

    /// Register 0x48: AF gain 2 and the DAC gain ClearWave already uses.
    pub fn reg48(self) -> u16 {
        0x3008 | u16::from(self.gain.min(63)) << 4
    }

    /// Registers 0x54 and 0x55 for FM, as Fusion's FM profiles.
    pub fn fm_regs(self) -> (u16, u16) {
        [
            (0x9009, 0x3200),
            (0x9009, 0x33A9),
            (0x9009, 0x3600),
            (0x8546, 0x3AF0),
            (0x8566, 0x3D00),
        ][usize::from(self.fm).min(4)]
    }

    /// Registers 0x2B, 0x2F, 0x54 and 0x55 for AM, as Fusion's AM profiles.
    pub fn am_regs(self) -> [u16; 4] {
        [
            [0x0300, 0x9990, 0x9009, 0x31A9],
            [0x0500, 0x9990, 0x9009, 0x31A9],
            [0x0300, 0x9990, 0x8846, 0x38C0],
        ][usize::from(self.am).min(2)]
    }
}

pub(super) struct SoundPage {
    /// Audio level step, 1–16; the gain is `4 × step − 2`.
    pub level: u8,
    pub fm: u8,
    pub am: u8,
    pub gate: bool,
    pub narrower: bool,
    pub row: usize,
    pub edit: Option<usize>,
}

impl SoundPage {
    pub const fn new() -> Self {
        Self {
            level: 15,
            fm: 0,
            am: 0,
            gate: false,
        narrower: false,
            row: 0,
            edit: None,
        }
    }

    pub(super) fn count(row: usize) -> usize {
        match row {
            0 => LEVELS,
            1 => FM_PROFILES.len(),
            _ => AM_PROFILES.len(),
        }
    }

    pub(super) fn value(&self, row: usize) -> usize {
        match row {
            0 => usize::from(self.level - 1),
            1 => usize::from(self.fm),
            2 => usize::from(self.am),
            3 => usize::from(self.gate),
            _ => usize::from(self.narrower),
        }
    }
}

impl Ui {
    pub fn sound(&self) -> Sound {
        let s = &self.sound;
        Sound {
            gain: s.level * 4 - 2,
            fm: s.fm,
            am: s.am,
            gate: s.gate,
            narrower: s.narrower,
        }
    }

    pub(super) fn sound_key(&mut self, key: Key) {
        let back = self.back;
        let s = &mut self.sound;
        if let Some(value) = s.edit {
            let n = SoundPage::count(s.row);
            match key {
                Key::Up => s.edit = Some((value + 1) % n),
                Key::Down => s.edit = Some((value + n - 1) % n),
                Key::Menu => {
                    match s.row {
                        0 => s.level = value as u8 + 1,
                        1 => s.fm = value as u8,
                        _ => s.am = value as u8,
                    }
                    s.edit = None;
                }
                Key::Exit => s.edit = None,
                Key::Function => {
                    s.edit = None;
                    self.screen = Screen::Radio;
                }
                _ => {}
            }
            return;
        }
        match key {
            Key::Up | Key::Down => s.row = super::move_selection(s.row, ROWS, key),
            Key::Digit(n @ 1..=5) => s.row = usize::from(n - 1),
            Key::Menu if s.row == 4 => s.narrower = !s.narrower,
            Key::Menu if s.row == 3 => s.gate = !s.gate,
            Key::Menu => s.edit = Some(s.value(s.row)),
            Key::Exit => self.screen = back,
            Key::Function => self.screen = Screen::Radio,
            _ => {}
        }
    }
}
