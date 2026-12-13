// SPDX-License-Identifier: Apache-2.0
//! The receive log, available to installed apps.
use super::Ui;

const LOW: u32 = 1_800_000;
const HIGH: u32 = 130_000_000;
const EVENTS: usize = 32;
#[derive(Clone, Copy, Default)]
pub(super) struct Hit {
    pub freq: u32,
    pub channel: Option<u16>,
    pub start: u32,
    pub last: u32,
    pub peak: u8,
    pub previous: bool,
}

pub(super) struct Discovery {
    pub hits: [Hit; EVENTS],
    pub count: usize,
}

impl Discovery {
    pub const fn new() -> Self {
        Self {
            hits: [Hit {
                freq: 0,
                channel: None,
                start: 0,
                last: 0,
                peak: 0,
                previous: false,
            }; EVENTS],
            count: 0,
        }
    }

}

impl Ui {
    pub fn activity(&self, index: usize) -> Option<u32> {
        let h = self.discovery.hits[..self.discovery.count].get(index)?;
        Some(h.freq)
    }

    pub fn observe(&mut self, freq: u32, channel: Option<u16>, bars: u8) {
        if !(LOW..=HIGH).contains(&freq)
        {
            return;
        }
        let d = &mut self.discovery;
        let head = &mut d.hits[0];
        if d.count > 0
            && !head.previous
            && head.freq == freq
            && head.channel == channel
            && self.now.wrapping_sub(head.last) <= 1500
        {
            head.last = self.now;
            head.peak = head.peak.max(bars.min(8));
            return;
        }
        d.count = (d.count + 1).min(EVENTS);
        d.hits.copy_within(..d.count - 1, 1);
        d.hits[0] = Hit {
            freq,
            channel,
            start: self.now,
            last: self.now,
            peak: bars.min(8),
            previous: false,
        };
    }
}
