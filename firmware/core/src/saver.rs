// SPDX-License-Identifier: Apache-2.0
//! Receive battery saver and automatic sleep, timed as Fusion v7.0.0 does it
//! (`App/app/app.c`, `App/misc.c`): after 10 s idle the receiver sleeps for
//! `ratio × 100 ms`, wakes to listen for 100 ms, and stays awake on a signal.
//! In auto-off sleep the screen is off and each sleep is 20 times longer.
//! Pure logic: the host turns the receiver and display on and off.

/// Idle time before the saver starts, as Fusion's `battery_save_count_10ms`.
pub const IDLE_MS: u32 = 10_000;
/// How long each wake-up listens, as Fusion's `power_save1_10ms`.
pub const LISTEN_MS: u32 = 100;
/// Auto-off choices in minutes; 0 is off.
pub const AUTO_OFF_MIN: [u16; 7] = [0, 1, 5, 10, 30, 60, 120];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Power the receiver down.
    Sleep,
    /// Power the receiver up and listen.
    Listen,
    /// Turn the screen off (auto off).
    ScreenOff,
    /// Turn the screen back on.
    ScreenOn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Awake,
    Asleep { since: u32 },
    Listening { since: u32 },
}

pub struct Saver {
    phase: Phase,
    last_activity: u32,
    screen_off: bool,
}

impl Default for Saver {
    fn default() -> Self {
        Self::new()
    }
}

impl Saver {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Awake,
            last_activity: 0,
            screen_off: false,
        }
    }

    pub fn screen_off(&self) -> bool {
        self.screen_off
    }

    /// True while the receiver is powered down.
    pub fn asleep(&self) -> bool {
        matches!(self.phase, Phase::Asleep { .. })
    }

    /// A key, PTT, a received signal, a menu or a scan: stay fully awake.
    /// Returns the actions needed to wake the receiver and the screen.
    pub fn activity(&mut self, now: u32) -> [Option<Action>; 2] {
        self.last_activity = now;
        let listen = (self.phase != Phase::Awake && self.asleep()).then_some(Action::Listen);
        let screen = self.screen_off.then_some(Action::ScreenOn);
        self.phase = Phase::Awake;
        self.screen_off = false;
        [listen, screen]
    }

    /// Advance the saver. `ratio` is 0 (off) to 4; `auto_off_ms` is 0 for off.
    pub fn tick(&mut self, now: u32, ratio: u8, auto_off_ms: u32) -> Option<Action> {
        let idle = now.wrapping_sub(self.last_activity);
        if auto_off_ms != 0 && !self.screen_off && idle >= auto_off_ms {
            self.screen_off = true;
            return Some(Action::ScreenOff);
        }
        let ratio = u32::from(ratio.min(4));
        // Auto-off sleep still listens, as Fusion does, but far less often.
        let ratio = if self.screen_off && ratio == 0 { 4 } else { ratio };
        if ratio == 0 {
            return None;
        }
        let sleep_ms = ratio * 100 * if self.screen_off { 20 } else { 1 };
        match self.phase {
            Phase::Awake if idle >= IDLE_MS => {
                self.phase = Phase::Asleep { since: now };
                Some(Action::Sleep)
            }
            Phase::Asleep { since } if now.wrapping_sub(since) >= sleep_ms => {
                self.phase = Phase::Listening { since: now };
                Some(Action::Listen)
            }
            Phase::Listening { since } if now.wrapping_sub(since) >= LISTEN_MS => {
                self.phase = Phase::Asleep { since: now };
                Some(Action::Sleep)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, *};

    #[test]
    fn off_by_default_and_waits_ten_seconds() {
        let mut s = Saver::new();
        assert_eq!(s.tick(60_000, 0, 0), None);
        let mut s = Saver::new();
        assert_eq!(s.tick(9_999, 2, 0), None);
        assert_eq!(s.tick(10_000, 2, 0), Some(Sleep));
        assert!(s.asleep());
    }

    #[test]
    fn cycles_sleep_and_listen_and_wakes_on_activity() {
        let mut s = Saver::new();
        s.tick(10_000, 3, 0);
        assert_eq!(s.tick(10_299, 3, 0), None);
        assert_eq!(s.tick(10_300, 3, 0), Some(Listen));
        assert_eq!(s.tick(10_399, 3, 0), None);
        assert_eq!(s.tick(10_400, 3, 0), Some(Sleep));
        // A key while asleep powers the receiver straight back up.
        assert_eq!(s.activity(10_450), [Some(Listen), None]);
        assert!(!s.asleep());
        assert_eq!(s.tick(20_449, 3, 0), None);
        assert_eq!(s.tick(20_450, 3, 0), Some(Sleep));
    }

    #[test]
    fn auto_off_turns_the_screen_off_and_sleeps_longer() {
        let mut s = Saver::new();
        assert_eq!(s.tick(10_000, 1, 60_000), Some(Sleep));
        assert_eq!(s.tick(59_999, 1, 60_000).filter(|a| *a == ScreenOff), None);
        assert_eq!(s.tick(60_000, 1, 60_000), Some(ScreenOff));
        assert!(s.screen_off());
        // Now each sleep is 20 × 100 ms.
        let mut t = 60_000;
        while s.tick(t, 1, 60_000) != Some(Sleep) {
            t += 10;
        }
        assert_eq!(s.tick(t + 1_999, 1, 60_000), None);
        assert_eq!(s.tick(t + 2_000, 1, 60_000), Some(Listen));
        assert_eq!(s.activity(t + 2_050), [None, Some(ScreenOn)]);
    }

    #[test]
    fn auto_off_listens_even_with_the_saver_off_and_survives_clock_wrap() {
        let mut s = Saver::new();
        let start = u32::MAX - 5_000;
        s.activity(start);
        assert_eq!(s.tick(start.wrapping_add(60_000), 0, 60_000), Some(ScreenOff));
        assert_eq!(s.tick(start.wrapping_add(60_001), 0, 60_000), Some(Sleep));
    }
}
