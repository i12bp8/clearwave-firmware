// SPDX-License-Identifier: Apache-2.0
//! Edge-triggered PTT state machine. No hardware access or band permissions.
//! The caller must independently verify a station and poll all interlocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    ReleaseRequired,
    Idle,
    Active(u32),
    Blocked,
    TimedOut,
}

pub struct Ptt {
    state: State,
    start: u32,
    station: u32,
    limit: u32,
}
impl Ptt {
    pub const fn new() -> Self {
        Self {
            state: State::ReleaseRequired,
            start: 0,
            station: 0,
            limit: 0,
        }
    }
    pub const fn state(&self) -> State {
        self.state
    }
    pub fn update(
        &mut self,
        now: u32,
        pressed: bool,
        authorized_station: Option<u32>,
        limit_ms: u32,
    ) -> State {
        use State::*;
        if !pressed {
            self.state = Idle;
            return Idle;
        }
        let allowed = authorized_station.filter(|s| *s != 0 && limit_ms != 0);
        self.state = match self.state {
            Idle => {
                if let Some(station) = allowed {
                    self.start = now;
                    self.station = station;
                    self.limit = limit_ms;
                    Active(0)
                } else {
                    Blocked
                }
            }
            Active(_) if allowed != Some(self.station) => Blocked,
            Active(_) => {
                self.limit = self.limit.min(limit_ms);
                let elapsed = now.wrapping_sub(self.start);
                if elapsed >= self.limit {
                    TimedOut
                } else {
                    Active(elapsed / 1000)
                }
            }
            latched => latched,
        };
        self.state
    }
}
impl Default for Ptt {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{Ptt, State::*};
    #[test]
    fn held_at_start_fault_and_station_change_require_release() {
        let mut p = Ptt::new();
        assert_eq!(p.update(0, true, Some(1), 1000), ReleaseRequired);
        for bad in [None, Some(2), Some(0)] {
            assert_eq!(p.update(1, false, None, 1000), Idle);
            assert_eq!(p.update(2, true, Some(1), 1000), Active(0));
            assert_eq!(p.update(3, true, bad, 1000), Blocked);
            assert_eq!(p.update(4, true, Some(1), 1000), Blocked);
        }
    }
    #[test]
    fn timeout_cannot_be_extended_or_bypassed_by_wrap() {
        let mut p = Ptt::new();
        p.update(0, false, None, 0);
        assert_eq!(p.update(u32::MAX - 999, true, Some(1), 2000), Active(0));
        assert_eq!(p.update(0, true, Some(1), 5000), Active(1));
        assert_eq!(p.update(1000, true, Some(1), 5000), TimedOut);
        assert_eq!(p.update(2000, true, Some(1), 5000), TimedOut);
        assert_eq!(p.update(2001, false, None, 0), Idle);
        assert_eq!(p.update(2002, true, Some(1), 0), Blocked);
    }
}

/// Alternate modes last only for this boot. The normal PTT state machine
/// remains the sole owner of station authorization and elapsed time.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Hold,
    Once,
    Voice,
}

pub struct Trigger {
    last: bool,
    latched: bool,
    last_change: u32,
    mode: Mode,
}
impl Trigger {
    pub const fn new() -> Self {
        Self {
            last: true,
            latched: false,
            last_change: 0,
            mode: Mode::Hold,
        }
    }
    pub fn drive(
        &mut self,
        now: u32,
        mode: Mode,
        pressed: bool,
        cancel: bool,
        state: State,
    ) -> bool {
        if self.mode != mode
            || cancel
            || matches!(
                state,
                State::Blocked | State::ReleaseRequired | State::TimedOut
            )
        {
            self.mode = mode;
            self.latched = false;
            self.last = pressed;
            self.last_change = now;
            return !cancel && pressed;
        }
        if mode != Mode::Once {
            self.last = pressed;
            return pressed;
        }
        if pressed != self.last {
            if pressed && now.wrapping_sub(self.last_change) >= 20 {
                self.latched = !self.latched;
            }
            self.last_change = now;
            self.last = pressed;
        }
        self.latched
    }
}
