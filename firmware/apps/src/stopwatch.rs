// SPDX-License-Identifier: Apache-2.0
use clearwave_sdk::{App, Event, View};

#[derive(Default)]
pub struct Stopwatch {
    ms: u32,
    running: bool,
}

impl App for Stopwatch {
    fn event(&mut self, event: Event) -> bool {
        match event {
            Event::Select => self.running = !self.running,
            Event::Digit(0) if !self.running => self.ms = 0,
            Event::Elapsed(delta) if self.running => {
                let old = self.ms / 100;
                self.ms = self.ms.saturating_add(delta).min(359_999_900);
                self.running = self.ms < 359_999_900;
                return old != self.ms / 100;
            }
            _ => return false,
        }
        true
    }

    fn view(&self) -> View {
        let mut digits = *b"00:00:00.0";
        let s = self.ms / 1000;
        for (i, n) in [(0, s / 3600), (3, s / 60 % 60), (6, s % 60)] {
            digits[i] += (n / 10) as u8;
            digits[i + 1] += (n % 10) as u8;
        }
        digits[9] += (self.ms / 100 % 10) as u8;
        let (caption, hint): (&[u8], &[u8]) = if self.running {
            (b"Running", b"M PAUSE    EXIT CLOSE")
        } else if self.ms == 0 {
            (b"Ready", b"M START    EXIT CLOSE")
        } else {
            (b"Paused", b"M RESUME    0 RESET")
        };
        View {
            digits,
            caption,
            hint,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elapsed_time_is_independent_of_refresh_rate() {
        let mut app = Stopwatch::default();
        app.event(Event::Select);
        assert!(!app.event(Event::Elapsed(99)));
        assert!(app.event(Event::Elapsed(1)));
        app.event(Event::Elapsed(3_661_123));
        assert_eq!(&app.view().digits, b"01:01:01.2");
        app.event(Event::Select);
        assert!(!app.event(Event::Elapsed(3000)));
        assert_eq!(&app.view().digits, b"01:01:01.2");
        app.event(Event::Digit(0));
        assert_eq!(&app.view().digits, b"00:00:00.0");
    }
}
