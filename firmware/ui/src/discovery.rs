// SPDX-License-Identifier: Apache-2.0
//! Allocation-free receive tools. The host owns the tuner, timing and speaker.
use super::{Key, RadioRequest, Screen, Ui, move_selection};

pub(super) const BINS: usize = 31;
const CENTER: usize = BINS / 2;
const LOW: u32 = 1_800_000;
const HIGH: u32 = 130_000_000;
const EVENTS: usize = 32;
pub(super) const FILTERS: [&[u8]; 5] = [b"ALL", b"MEMORY", b"VFO", b"STRONG", b"THIS BOOT"];
const SPACING: [u32; 5] = [0, 500, 1250, 2500, 10000];
pub(super) const LABELS: [&[u8]; 5] = [b"Auto", b"5k", b"12.5k", b"25k", b"100k"];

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
    pub selected: usize,
    pub filter: usize,
    pub levels: [u8; BINS],
    pub cursor: usize,
    pub probe: usize,
    pub frozen: bool,
    pub spacing: usize,
    pub peaks: bool,
    pub clearing: bool,
    auto_step: u32,
    base: u32,
    step: u32,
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
            selected: 0,
            filter: 0,
            levels: [0; BINS],
            cursor: CENTER,
            probe: 0,
            frozen: false,
            spacing: 0,
            peaks: false,
            clearing: false,
            auto_step: 1250,
            base: LOW,
            step: 1250,
        }
    }

    pub fn visible(&self) -> impl Iterator<Item = &Hit> {
        self.hits[..self.count]
            .iter()
            .filter(|h| match self.filter {
                1 => h.channel.is_some(),
                2 => h.channel.is_none(),
                3 => h.peak >= 5,
                4 => !h.previous,
                _ => true,
            })
    }

    pub fn frequency(&self, index: usize) -> u32 {
        self.base + index as u32 * self.step
    }

    fn begin(&mut self, freq: u32, step: u32) {
        self.auto_step = step.clamp(1, 50_000);
        self.step = if self.spacing == 0 {
            self.auto_step
        } else {
            SPACING[self.spacing]
        };
        let freq = freq.clamp(LOW, HIGH);
        let left = (freq - LOW) / self.step;
        let right = (HIGH - freq) / self.step;
        self.cursor = (CENTER as u32).clamp((BINS as u32 - 1).saturating_sub(right), left) as usize;
        self.base = freq - self.cursor as u32 * self.step;
        self.levels.fill(0);
        self.probe = self.cursor;
        self.frozen = false;
    }
}

impl Ui {
    /// Set from the active VFO before entering a tool. Never use a background watch sample.
    pub fn set_center(&mut self, frequency_10hz: u32) {
        self.center = frequency_10hz;
    }

    /// Keep a stable selection while reading history. Monitor, sweeps and forced
    /// opens must not be reported as detected activity.
    pub fn observe(&mut self, freq: u32, channel: Option<u16>, bars: u8) {
        if matches!(self.screen, Screen::Spectrum | Screen::Heard) || !(LOW..=HIGH).contains(&freq)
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

    pub fn spectrum_probe(&self) -> Option<u32> {
        (self.screen == Screen::Spectrum && !self.discovery.frozen)
            .then(|| self.discovery.frequency(self.discovery.probe))
    }

    pub fn spectrum_sample(&mut self, bars: u8) {
        if self.spectrum_probe().is_none() {
            return;
        }
        let d = &mut self.discovery;
        let sample = bars.min(8);
        d.levels[d.probe] = if d.peaks {
            d.levels[d.probe].max(sample)
        } else {
            sample
        };
        d.probe = (d.probe + 1) % BINS;
    }

    pub(super) fn open_tool(&mut self, index: usize, step: u32) {
        self.app_input = super::AppInput::Browsing;
        self.app_index = index;
        if index == 2 {
            self.discovery.begin(self.center, step);
            self.screen = Screen::Spectrum;
        } else {
            self.discovery.selected = 0;
            self.discovery.filter = 0;
            self.screen = Screen::Heard;
        }
    }

    pub(super) fn tool_key(&mut self, key: Key) -> Option<RadioRequest> {
        let d = &mut self.discovery;
        if d.clearing {
            d.clearing = false;
            if key == Key::Menu {
                d.count = 0;
                d.selected = 0;
            }
            return None;
        }
        match (self.screen, key) {
            (Screen::Heard, Key::Digit(0)) if d.count > 0 => d.clearing = true,
            (Screen::Spectrum, Key::Digit(1)) => {
                d.spacing = (d.spacing + 1) % SPACING.len();
                d.begin(self.center, d.auto_step);
            }
            (Screen::Spectrum, Key::Digit(2)) => {
                d.peaks = !d.peaks;
                d.begin(self.center, d.auto_step);
            }
            (_, Key::Exit) => self.screen = Screen::Apps,
            (_, Key::Function) => self.screen = Screen::Radio,
            (Screen::Heard, Key::Star) => {
                d.filter = (d.filter + 1) % FILTERS.len();
                d.selected = 0;
            }
            (Screen::Heard, Key::Up | Key::Down) => {
                let count = d.visible().count();
                d.selected = move_selection(d.selected, count, key)
            }
            (Screen::Heard, Key::Menu) if d.count > 0 => {
                let hit = *d.visible().nth(d.selected)?;
                self.screen = Screen::Radio;
                return Some(match hit.channel {
                    Some(id) => RadioRequest::TuneChannel { id },
                    None => RadioRequest::TuneFrequency {
                        frequency_10hz: hit.freq,
                    },
                });
            }
            (Screen::Spectrum, Key::Up | Key::Down) => {
                d.frozen = true;
                d.cursor = if key == Key::Up {
                    (d.cursor + 1).min(BINS - 1)
                } else {
                    d.cursor.saturating_sub(1)
                };
            }
            (Screen::Spectrum, Key::Star) => {
                d.frozen = !d.frozen;
                if d.frozen {
                    for i in 0..BINS {
                        if d.levels[i] > d.levels[d.cursor] {
                            d.cursor = i;
                        }
                    }
                }
            }
            (Screen::Spectrum, Key::Menu) => {
                self.screen = Screen::Radio;
                let frequency_10hz = d.frequency(d.cursor);
                if frequency_10hz != self.center {
                    return Some(RadioRequest::TuneFrequency { frequency_10hz });
                }
            }
            _ => {}
        }
        None
    }
}
