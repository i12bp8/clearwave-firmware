// SPDX-License-Identifier: Apache-2.0
//! The Transmit settings screen (M 8): band profile, output power and time
//! limit. The host owns the transmitter and every interlock.
use super::{Key, Screen, Ui};
use crate::bandplan::{REGIONS, Region};
use crate::txpower::{LEVELS, Level};

/// Transmit time limits in seconds. Fusion offers 5 s steps; these cover
/// the common choices.
pub const TIMEOUTS_S: [u16; 5] = [30, 60, 120, 180, 300];
pub(super) const ROWS: usize = 6;
pub(super) const MODES: [&[u8]; 3] = [b"Hold", b"OnePush", b"VOX"];

pub(super) struct Transmit {
    pub region: usize,
    pub mode: usize,
    pub vox_available: bool,
    /// Mid (2 W) by default, Fusion's usual everyday level.
    pub level: usize,
    /// One minute by default.
    pub timeout: usize,
    /// Licence-free power and bandwidth limits. On unless the owner turns
    /// them off.
    pub limits: bool,
    /// Two short tones after each transmission.
    pub roger: bool,
    pub row: usize,
    pub edit: Option<usize>,
}

impl Transmit {
    pub const fn new() -> Self {
        Self {
            region: 0,
            mode: 0,
            vox_available: false,
            level: 5,
            timeout: 1,
            limits: true,
            roger: false,
            row: 0,
            edit: None,
        }
    }

    pub(super) fn count(row: usize) -> usize {
        match row {
            0 => REGIONS.len(),
            1 => LEVELS.len(),
            2 => TIMEOUTS_S.len(),
            5 => MODES.len(),
            _ => 2,
        }
    }

    pub(super) fn value(&self, row: usize) -> usize {
        match row {
            0 => self.region,
            1 => self.level,
            2 => self.timeout,
            3 => usize::from(!self.limits),
            5 => self.mode,
            _ => usize::from(self.roger),
        }
    }

    /// True when the owner has relaxed a transmit restriction.
    pub(super) fn relaxed(&self) -> bool {
        REGIONS[self.region] == Region::UnlockAll || !self.limits
    }
}

/// What the transmitter should use right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TxPlan {
    pub region: Region,
    pub level: Level,
    pub timeout_ms: u32,
    /// Apply licence-free power and bandwidth limits.
    pub legal_limits: bool,
    /// Send a roger beep before unkeying.
    pub roger: bool,
}

/// A transmission the interface allows, before hardware checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TxAllowed {
    pub frequency_10hz: u32,
    pub level: Level,
    pub narrow: bool,
}

impl Ui {
    /// The shared transmit rules for the radio and the simulator: home screen
    /// only, a chosen band, FM, a valid offset, and the band's power and
    /// bandwidth limits unless the owner turned them off. `transmit_10hz` is
    /// the repeater-shifted frequency (`None` when the shift is out of range).
    pub fn tx_check(
        &self,
        transmit_10hz: Option<u32>,
        modulation: crate::Modulation,
        narrow: bool,
        options: crate::repeater::TxOptions,
        busy: bool,
        battery_percent: u8,
    ) -> Result<TxAllowed, &'static [u8]> {
        use crate::bandplan::{Grant, Refusal, Region, check};
        if self.locked() {
            return Err(b"Keypad locked");
        }
        if self.screen != Screen::Radio || self.scanning() || self.entering_digits() {
            return Err(b"Go to the home screen");
        }
        let freq = transmit_10hz.ok_or(b"Offset out of range" as &[u8])?;
        let plan = self.tx_plan();
        let grant = match check(plan.region, freq) {
            Ok(grant) => grant,
            Err(Refusal::NoRegion) => return Err(b"Choose a band: M 8"),
            // A channel with its transmit lock off may leave the band plan, as
            // in Fusion, but only within the radio's range and once a band is chosen.
            Err(_) if !options.tx_lock => check(Region::UnlockAll, freq)
                .map_err(|_| b"Not allowed on this band" as &[u8])?,
            Err(_) => return Err(b"Not allowed on this band"),
        };
        if busy && options.busy_lock {
            return Err(b"Channel busy");
        }
        if battery_percent == 0 {
            return Err(b"Battery too low");
        }
        if modulation != crate::Modulation::Fm {
            return Err(b"Transmit uses FM");
        }
        let grant = if plan.legal_limits {
            grant
        } else {
            Grant {
                max_mw: None,
                narrow_only: false,
            }
        };
        Ok(TxAllowed {
            frequency_10hz: freq,
            level: options.power.unwrap_or(plan.level).within(grant),
            narrow: narrow || grant.narrow_only,
        })
    }

    /// The rules for an installed app's own transmission: the owner's band
    /// profile with no way out of it, FM, battery, and a power level no higher
    /// than the owner's Power setting or the band's limit. `level` 0 means the
    /// owner's setting; 1-7 picks Low 1 to High.
    pub fn app_tx_check(&self, frequency_10hz: u32, level: u8, battery_percent: u8) -> Result<TxAllowed, &'static [u8]> {
        use crate::bandplan::{Grant, Refusal, check};
        let plan = self.tx_plan();
        let grant = match check(plan.region, frequency_10hz) {
            Ok(grant) => grant,
            Err(Refusal::NoRegion) => return Err(b"Choose a band: M 8"),
            Err(_) => return Err(b"Not allowed on this band"),
        };
        if battery_percent == 0 {
            return Err(b"Battery too low");
        }
        let grant = if plan.legal_limits { grant } else { Grant { max_mw: None, narrow_only: false } };
        let wanted = match level {
            0 => plan.level,
            n => *LEVELS.get(usize::from(n) - 1).ok_or(b"No such power level" as &[u8])?,
        };
        Ok(TxAllowed {
            frequency_10hz,
            level: wanted.min(plan.level).within(grant),
            narrow: grant.narrow_only,
        })
    }

    pub fn set_vox_available(&mut self, available: bool) {
        self.transmit.vox_available = available;
    }
    pub fn ptt_mode(&self) -> crate::ptt::Mode {
        use crate::ptt::Mode;
        [Mode::Hold, Mode::Once, Mode::Voice][self.transmit.mode]
    }
    pub fn disarm_vox(&mut self) {
        if self.transmit.mode == 2 {
            self.transmit.mode = 0;
        }
    }
    pub fn tx_plan(&self) -> TxPlan {
        TxPlan {
            region: REGIONS[self.transmit.region],
            level: LEVELS[self.transmit.level],
            timeout_ms: if self.transmit.mode == 2 {
                10_000
            } else {
                u32::from(TIMEOUTS_S[self.transmit.timeout]) * 1000
            },
            legal_limits: self.transmit.limits,
            roger: self.transmit.roger,
        }
    }

    /// Transmit page: the shared settings list. Band, Power and Time limit
    /// open the editor (▲ next, ▼ previous, M apply, EXIT cancel); Legal
    /// limits switches in place.
    pub(super) fn transmit_key(&mut self, key: Key) {
        let back = self.back;
        let t = &mut self.transmit;
        if let Some(value) = t.edit {
            let n = Transmit::count(t.row);
            match key {
                Key::Up => t.edit = Some((value + 1) % n),
                Key::Down => t.edit = Some((value + n - 1) % n),
                Key::Menu => {
                    match t.row {
                        0 => t.region = value,
                        1 => t.level = value,
                        5 => {
                            if value == 2 && (!t.vox_available || !self.transmit_build) {
                                return;
                            }
                            t.mode = value;
                            self.screen = Screen::Radio;
                        }
                        _ => t.timeout = value,
                    }
                    t.edit = None;
                }
                Key::Exit => t.edit = None,
                Key::Function => {
                    t.edit = None;
                    self.screen = Screen::Radio;
                }
                _ => {}
            }
            return;
        }
        match key {
            Key::Up | Key::Down => t.row = super::move_selection(t.row, ROWS, key),
            Key::Digit(n @ 1..=6) => t.row = usize::from(n - 1),
            Key::Menu if t.row == 3 => t.limits = !t.limits,
            Key::Menu if t.row == 4 => t.roger = !t.roger,
            Key::Menu => t.edit = Some(t.value(t.row)),
            Key::Exit => self.screen = back,
            Key::Function => self.screen = Screen::Radio,
            _ => {}
        }
    }
}

#[cfg(test)]
mod app_tests {
    use super::*;

    #[test]
    fn app_transmissions_follow_the_owners_band_and_power() {
        let mut ui = Ui::new(Default::default());
        assert_eq!(ui.app_tx_check(44_600_625, 0, 80).err(), Some(&b"Choose a band: M 8"[..]));
        ui.transmit.region = 8; // PMR446
        let ok = ui.app_tx_check(44_600_625, 0, 80).unwrap();
        assert!(ok.narrow && ok.level.milliwatts() <= 500, "PMR446 must stay narrow and at 500 mW");
        assert_eq!(ui.app_tx_check(14_552_500, 0, 80).err(), Some(&b"Not allowed on this band"[..]));
        assert_eq!(ui.app_tx_check(44_600_625, 0, 0).err(), Some(&b"Battery too low"[..]));
        // An app cannot ask for more than the owner's Power setting.
        ui.transmit.region = 10; // Unlock all
        let owner = ui.tx_plan().level;
        assert!(ui.app_tx_check(14_552_500, 7, 80).unwrap().level <= owner);
        assert_eq!(ui.app_tx_check(14_552_500, 1, 80).unwrap().level, Level::Low1);
        assert!(ui.app_tx_check(14_552_500, 8, 80).is_err());
    }
}
