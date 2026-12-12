// SPDX-License-Identifier: Apache-2.0
use clearwave_sdk::{App, Event, View};

#[derive(PartialEq, Eq)]
enum State {
    Ready,
    Editing,
    Running,
    Paused,
    Done,
}

pub struct Countdown {
    state: State,
    preset: u32,
    remaining: u32,
    input: u16,
    entered: u8,
}

impl Default for Countdown {
    fn default() -> Self {
        Self {
            state: State::Ready,
            preset: 60000,
            remaining: 60000,
            input: 0,
            entered: 0,
        }
    }
}

impl Countdown {
    fn seconds(&self) -> u32 {
        self.remaining.div_ceil(1000)
    }
    fn valid(&self) -> bool {
        self.input > 0 && self.input % 100 < 60
    }
}

impl App for Countdown {
    fn event(&mut self, event: Event) -> bool {
        use State::*;
        match event {
            Event::Elapsed(ms) if self.state == Running => {
                let before = self.seconds();
                self.remaining = self.remaining.saturating_sub(ms);
                if self.remaining == 0 {
                    self.state = Done;
                }
                return before != self.seconds();
            }
            Event::Select if self.state == Running => self.state = Paused,
            Event::Select => {
                if self.state == Editing {
                    if !self.valid() {
                        return false;
                    }
                    self.preset =
                        (u32::from(self.input / 100) * 60 + u32::from(self.input % 100)) * 1000;
                }
                if self.state != Paused {
                    self.remaining = self.preset;
                }
                self.state = Running;
            }
            Event::Digit(n @ 0..=9) if self.state != Running => {
                if self.state != Editing {
                    self.input = 0;
                    self.entered = 0;
                }
                if self.entered == 4 {
                    return false;
                }
                self.input = self.input * 10 + u16::from(n);
                self.entered += 1;
                self.state = Editing;
            }
            Event::Star if self.state == Editing && self.entered > 1 => {
                self.input /= 10;
                self.entered -= 1;
            }
            Event::Star if self.state != Running => {
                self.remaining = self.preset;
                self.state = Ready;
            }
            Event::Up | Event::Down if self.state != Running => {
                let seconds = if event == Event::Up {
                    self.seconds() + 60
                } else {
                    self.seconds().saturating_sub(60)
                };
                self.preset = seconds.clamp(1, 5999) * 1000;
                self.remaining = self.preset;
                self.state = Ready;
            }
            _ => return false,
        }
        true
    }

    fn view(&self) -> View {
        use State::*;
        let s = self.seconds();
        let value = if self.state == Editing {
            self.input as u32
        } else {
            s / 60 * 100 + s % 60
        };
        let mut digits = *b"00:00     ";
        for (i, d) in [(0, 1000), (1, 100), (3, 10), (4, 1)] {
            digits[i] = b'0' + (value / d % 10) as u8;
        }
        let (caption, hint): (&[u8], &[u8]) = match self.state {
            Ready => (b"Minutes : seconds", b"0-9 SET   M START"),
            Editing if self.valid() => (b"Minutes : seconds", b"* DELETE   M START"),
            Editing => (b"Enter 01 to 59 sec", b"* DELETE   0-9 SET"),
            Running => (b"Running", b"M PAUSE   F HOME"),
            Paused => (b"Paused", b"M RESUME   * RESET"),
            Done => (b"Time is up", b"M REPEAT   * RESET"),
        };
        View {
            digits,
            caption,
            hint,
        }
    }

    fn alert(&self) -> Option<&'static [u8]> {
        (self.state == State::Done).then_some(b"TIMER DONE   EXIT CLEAR")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_time_validates_seconds_pauses_and_repeats() {
        let mut app = Countdown::default();
        for n in [1, 6, 0] {
            app.event(Event::Digit(n));
        }
        assert!(!app.event(Event::Select));
        for e in [
            Event::Star,
            Event::Star,
            Event::Digit(0),
            Event::Digit(2),
            Event::Select,
        ] {
            app.event(e);
        }
        assert!(!app.event(Event::Elapsed(999)));
        assert!(app.event(Event::Elapsed(1)));
        assert_eq!(&app.view().digits[..5], b"01:01");
        app.event(Event::Select);
        assert!(!app.event(Event::Elapsed(u32::MAX)));
        app.event(Event::Select);
        app.event(Event::Elapsed(61000));
        assert!(app.alert().is_some());
        assert!(!app.event(Event::Elapsed(1)));
        app.event(Event::Select);
        assert_eq!(&app.view().digits[..5], b"01:02");
        assert!(app.alert().is_none());
    }
}
