// SPDX-License-Identifier: Apache-2.0
use clearwave_sdk::{App, Event, View};

#[derive(Default)]
pub struct Counter(u32);

impl App for Counter {
    fn event(&mut self, event: Event) -> bool {
        let old = self.0;
        self.0 = match event {
            Event::Select | Event::Up => (old + 1).min(999_999),
            Event::Down => old.saturating_sub(1),
            Event::Digit(0) => 0,
            _ => old,
        };
        old != self.0
    }

    fn view(&self) -> View {
        let mut digits = [b' '; 10];
        let mut n = self.0;
        for d in digits.iter_mut().rev() {
            *d = b'0' + (n % 10) as u8;
            n /= 10;
            if n == 0 {
                break;
            }
        }
        View {
            digits,
            caption: b"Up or down",
            hint: b"M ADD    0 RESET",
        }
    }
}
