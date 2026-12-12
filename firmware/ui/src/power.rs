// SPDX-License-Identifier: Apache-2.0
use super::{Key, Screen, Ui};
pub(super) const MODES: [&[u8]; 3] = [b"Icon", b"Voltage", b"Percent"];
/// Receive battery saver: off, then Fusion's 1:1 to 1:4.
pub(super) const SAVERS: [&[u8]; 5] = [b"Off", b"Low", b"Medium", b"High", b"Max"];
pub(super) const ROWS: usize = 6;

pub(super) struct Power {
    pub mode: usize,
    pub wake: bool,
    pub pack: u8,
    pub voltage: u16,
    pub edit: Option<usize>,
    pub row: usize,
    /// 0 off, 1–4 for Fusion's 1:1 to 1:4.
    pub saver: u8,
    /// Index into `saver::AUTO_OFF_MIN`.
    pub auto_off: u8,
}
impl Power {
    pub const fn new() -> Self {
        Self {
            mode: 0,
            wake: false,
            pack: 1,
            voltage: 0,
            edit: None,
            row: 0,
            saver: 2,
            auto_off: 0,
        }
    }
}
impl Ui {
    pub fn power_defaults(&mut self, mode: u8, wake: bool, pack: u8) {
        self.power.mode = usize::from(mode.min(2));
        self.power.wake = wake;
        self.power.pack = pack.min(4);
    }
    pub fn voltage(&mut self, value: u16) {
        self.power.voltage = value;
    }
    pub fn light_on_receive(&self) -> bool {
        self.power.wake
    }
    /// Receive battery saver ratio (0 off) and auto-off delay in ms (0 off).
    pub fn saver(&self) -> (u8, u32) {
        let minutes = crate::saver::AUTO_OFF_MIN[usize::from(self.power.auto_off)];
        (self.power.saver, u32::from(minutes) * 60_000)
    }

    pub(super) fn power_count(row: usize) -> usize {
        match row {
            0 => MODES.len(),
            2 => SAVERS.len(),
            _ => crate::saver::AUTO_OFF_MIN.len(),
        }
    }

    pub(super) fn power_value(&self, row: usize) -> usize {
        match row {
            0 => self.power.mode,
            2 => usize::from(self.power.saver),
            _ => usize::from(self.power.auto_off),
        }
    }

    /// Battery page: the shared settings list. Home shows, Battery saver and
    /// Auto off open the editor; Light on RX switches; Charge and Pack are
    /// information. ✱ also switches Light on RX.
    pub(super) fn power_key(&mut self, key: Key) {
        let row = self.power.row;
        if let Some(i) = self.power.edit {
            let n = Self::power_count(row);
            match key {
                Key::Menu => {
                    match row {
                        0 => self.power.mode = i,
                        2 => self.power.saver = i as u8,
                        _ => self.power.auto_off = i as u8,
                    }
                    self.power.edit = None;
                }
                Key::Up => self.power.edit = Some((i + 1) % n),
                Key::Down => self.power.edit = Some((i + n - 1) % n),
                Key::Exit => self.power.edit = None,
                Key::Function => {
                    self.power.edit = None;
                    self.screen = Screen::Radio;
                }
                _ => {}
            }
            return;
        }
        match key {
            Key::Up | Key::Down => self.power.row = super::move_selection(row, ROWS, key),
            Key::Digit(n @ 1..=6) => self.power.row = usize::from(n - 1),
            Key::Menu if row == 1 => self.power.wake = !self.power.wake,
            Key::Menu if matches!(row, 0 | 2 | 3) => self.power.edit = Some(self.power_value(row)),
            Key::Star => self.power.wake = !self.power.wake,
            Key::Exit => self.screen = self.back,
            Key::Function => self.screen = Screen::Radio,
            _ => {}
        }
    }
}

/// Battery percentage on Fusion's discharge curves for each pack type.
pub fn battery_percent(voltage_10mv: u32, battery_type: u8) -> u8 {
    const CURVES: [&[(u32, u32)]; 5] = [
        &[(828, 100), (814, 97), (760, 25), (729, 6), (630, 0)],
        &[
            (832, 100),
            (813, 95),
            (740, 60),
            (707, 21),
            (682, 5),
            (630, 0),
        ],
        &[
            (837, 100),
            (826, 95),
            (750, 50),
            (700, 25),
            (620, 5),
            (600, 0),
        ],
        &[(828, 100), (813, 97), (758, 25), (726, 6), (630, 0)],
        &[
            (839, 100),
            (818, 95),
            (745, 55),
            (703, 25),
            (668, 5),
            (623, 0),
        ],
    ];
    let curve = CURVES[usize::from(battery_type.min(4))];
    if voltage_10mv >= curve[0].0 {
        return 100;
    }
    for pair in curve.windows(2) {
        let ((v0, p0), (v1, p1)) = (pair[0], pair[1]);
        if voltage_10mv >= v1 {
            return (p1 + (p0 - p1) * (voltage_10mv - v1) / (v0 - v1)) as u8;
        }
    }
    0
}
