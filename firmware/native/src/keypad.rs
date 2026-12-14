// SPDX-License-Identifier: Apache-2.0
//! Keypad matrix scan: four row inputs (PB15..PB12, pulled up) and four column
//! outputs (PB6..PB3). Column 0 is "no column driven", where the two side keys
//! short rows to ground. Layout from Fusion v7.0.0 (App/driver/keyboard.c).

#[cfg(target_os = "none")]
use crate::board::{clear, delay_us, set};
#[cfg(target_os = "none")]
use crate::regs::{GPIOB, IDR, read};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Menu,
    Up,
    Down,
    Exit,
    Star,
    F,
    Side1,
    Side2,
    Digit(u8),
    Ptt,
}

#[cfg(target_os = "none")]
const COLUMNS: u32 = 0b1111 << 3;
#[cfg(target_os = "none")]
const ROWS: u32 = 0b1111 << 12;

pub const MATRIX: [[Option<Button>; 4]; 5] = [
    [Some(Button::Side1), Some(Button::Side2), None, None],
    [
        Some(Button::Menu),
        Some(Button::Digit(1)),
        Some(Button::Digit(4)),
        Some(Button::Digit(7)),
    ],
    [
        Some(Button::Up),
        Some(Button::Digit(2)),
        Some(Button::Digit(5)),
        Some(Button::Digit(8)),
    ],
    [
        Some(Button::Down),
        Some(Button::Digit(3)),
        Some(Button::Digit(6)),
        Some(Button::Digit(9)),
    ],
    [
        Some(Button::Exit),
        Some(Button::Star),
        Some(Button::Digit(0)),
        Some(Button::F),
    ],
];

/// The first pressed key in a column's row bits (active low), if any.
pub fn decode(column: usize, rows: u32) -> Option<Button> {
    (0..4)
        .find(|&row| rows & (1 << (15 - row)) == 0)
        .and_then(|row| MATRIX[column][row])
}

/// Scan the matrix once. A column counts only after two equal consecutive reads.
#[cfg(target_os = "none")]
pub fn scan() -> Option<Button> {
    let mut found = None;
    for column in 0..5 {
        set(GPIOB, COLUMNS);
        if column > 0 {
            clear(GPIOB, 1 << (6 - (column as u32 - 1)));
        }
        let mut last = u32::MAX;
        let mut stable = 0;
        for _ in 0..8 {
            delay_us(10);
            let rows = read(GPIOB + IDR) & ROWS;
            if rows == last {
                stable += 1;
                if stable >= 2 {
                    break;
                }
            } else {
                stable = 0;
                last = rows;
            }
        }
        if stable >= 2
            && let Some(button) = decode(column, last)
        {
            found = Some(button);
            break;
        }
    }
    set(GPIOB, COLUMNS);
    if found.is_none() && read(GPIOB + IDR) & (1 << 10) == 0 {
        found = Some(Button::Ptt);
    }
    found
}

/// PTT alone, independent of the matrix: a key pressed while transmitting
/// must not read as a release. The receive-only image reads it only for the
/// cable status report.
#[cfg(target_os = "none")]
pub fn ptt_pressed() -> bool {
    read(GPIOB + IDR) & (1 << 10) == 0
}

/// A physical contact must settle before either a press or release counts.
#[derive(Default)]
pub struct Keys {
    candidate: Option<Button>,
    changed: u32,
    held: Option<Button>,
    pressed: u32,
    repeated: u32,
    pending: Option<(Button, u8)>,
}

impl Keys {
    /// An installed app starts with its opening key already consumed. Pass
    /// the key still down at launch (`scan()` on the radio) so a held M or
    /// digit is not delivered as an immediate pause or speaker toggle.
    pub fn after_launch(down: Option<Button>) -> Self {
        let held = down.filter(|k| matches!(k, Button::Menu | Button::Digit(_)));
        Self { candidate: held, held, ..Self::default() }
    }

    // Defer only home keys with an assigned hold. A change of screen,
    // a wake gesture or PTT cancels the pending tap.
    pub fn gesture(&mut self, press: Option<Button>, now: u32, enabled: impl Fn(u8) -> bool)
        -> (Option<Button>, Option<u8>)
    {
        if let Some((button, slot)) = self.pending {
            if !enabled(slot) || (self.held.is_some() && self.held != Some(button)) {
                self.pending = None;
            } else if self.held.is_none() {
                self.pending = None;
                return (Some(button), None);
            } else if now.wrapping_sub(self.pressed) >= 650 {
                self.pending = None;
                return (None, Some(slot));
            }
        }
        let slot = match press {
            Some(Button::Side1) => 0,
            Some(Button::Side2) => 1,
            Some(Button::Menu) => 2,
            _ => return (press, None),
        };
        if enabled(slot) {
            self.pending = press.map(|button| (button, slot));
            return (None, None);
        }
        (press, None)
    }

    pub fn update(&mut self, button: Option<Button>, now: u32) -> Option<Button> {
        if button != self.candidate {
            self.candidate = button;
            self.changed = now;
            return None;
        }
        if now.wrapping_sub(self.changed) < 5 {
            return None;
        }
        if self.held != button {
            self.held = button;
            self.pressed = now;
            self.repeated = now;
            return button;
        }
        let elapsed = now.wrapping_sub(self.pressed);
        if matches!(button, Some(Button::Up | Button::Down))
            && elapsed >= 450
            && now.wrapping_sub(self.repeated) >= if elapsed >= 1500 { 65 } else { 110 }
        {
            self.repeated = now;
            return button;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assigned_hold_sends_exactly_one_action_and_release_sends_only_a_tap() {
        let mut keys = Keys::default();
        let mut sample = |button, time| {
            let press = keys.update(button, time);
            keys.gesture(press, time, |slot| slot == 0)
        };
        let side = Some(Button::Side1);
        for (button, time) in [(side, 0), (side, 6), (None, 100)] {
            assert_eq!(sample(button, time), (None, None));
        }
        assert_eq!(sample(None, 106), (side, None));
        sample(side, 200);
        sample(side, 206);
        assert_eq!(sample(side, 855), (None, None));
        assert_eq!(sample(side, 856), (None, Some(0)));
        assert_eq!(sample(side, 999), (None, None));
        sample(None, 1000);
        assert_eq!(sample(None, 1006), (None, None));
    }

    #[test]
    fn bounce_cannot_double_enter_a_digit() {
        let digit = decode(1, 0xffff ^ (1 << 14));
        assert_eq!(digit, Some(Button::Digit(1)));
        let mut keys = Keys::default();
        for (t, raw) in [(0, digit), (1, None), (3, digit), (7, digit)] {
            assert_eq!(keys.update(raw, t), None);
        }
        assert_eq!(keys.update(digit, 8), digit);
        for (t, raw) in [
            (10, None),
            (13, digit),
            (20, digit),
            (2000, digit),
            (2001, None),
            (2006, None),
            (2010, digit),
        ] {
            assert_eq!(keys.update(raw, t), None);
        }
        assert_eq!(keys.update(digit, 2015), digit);
    }

    #[test]
    fn launch_key_is_consumed_until_released() {
        for opener in [Button::Menu, Button::Digit(5)] {
            let mut keys = Keys::after_launch(Some(opener));
            for t in [0, 10, 900] {
                assert_eq!(keys.update(Some(opener), t), None);
            }
            assert_eq!(keys.update(None, 901), None);
            assert_eq!(keys.update(None, 910), None);
            assert_eq!(keys.update(Some(opener), 911), None);
            assert_eq!(keys.update(Some(opener), 916), Some(opener));
        }
        // Any other key held at launch is still delivered normally.
        let mut keys = Keys::after_launch(Some(Button::Exit));
        assert_eq!(keys.update(Some(Button::Exit), 0), None);
        assert_eq!(keys.update(Some(Button::Exit), 5), Some(Button::Exit));
    }

    #[test]
    fn arrows_accelerate_across_clock_wrap_and_ptt_never_repeats() {
        for button in [Button::Up, Button::Down, Button::Ptt] {
            let mut keys = Keys::default();
            let start = u32::MAX - 100;
            let mut sample = |t| keys.update(Some(button), start.wrapping_add(t));
            let repeat = (button != Button::Ptt).then_some(button);
            assert_eq!(sample(0), None);
            assert_eq!(sample(5), Some(button));
            assert_eq!(sample(454), None);
            assert_eq!(sample(455), repeat);
            assert_eq!(sample(564), None);
            assert_eq!(sample(565), repeat);
            assert_eq!(sample(1505), repeat);
            assert_eq!(sample(1569), None);
            assert_eq!(sample(1570), repeat);
        }
    }
}
