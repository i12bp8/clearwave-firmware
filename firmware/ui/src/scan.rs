// SPDX-License-Identifier: Apache-2.0
//! Cooperative receive scanning. The host owns the original VFO and hardware.
use super::{ChannelCatalog, FrequencyEntry, Key, RadioRequest, Screen, Ui, move_selection};

pub(super) const RANGES: [(u32, u32); 2] = [(14_400_000, 14_600_000), (43_000_000, 44_000_000)];
pub(super) const LIGHT_COUNT: usize = 62;
// Zero means move on as soon as the carrier closes. Quarter-second
// delays occupy 1..=80, followed by 24 fixed listening windows and Stop.
pub(super) const STOP: usize = 105;
pub(super) const RESUME_COUNT: usize = STOP + 1;

pub(super) struct Scan {
    pub row: usize,
    pub list: u8,
    // 10 waits for the first digit, 0..=9 holds the tens digit.
    pub list_input: Option<u8>,
    pub list_error: bool,
    pub custom: Option<(u32, u32)>,
    pub lower: Option<u32>,
    pub error: bool,
    pub held: bool,
    pub up: bool,
    pub interrupted: bool,
    pub light: usize,
    pub resume: usize,
    pub option: Option<usize>,
    pub priority: usize,
    pub checking: Option<usize>,
    interval: u8,
    next_pin: usize,
    cursor: u32,
    skipped: [u32; 64],
    pub(super) skip_count: usize,
    pub favorites: [u16; 16],
    pub fav_len: usize,
    changed: u32,
    step: u32,
    /// Fast scan: skip quiet positions on a quick RSSI probe (Fusion's FAST).
    pub fast: bool,
}

impl Scan {
    pub const fn new() -> Self {
        Self {
            row: 0,
            list: 25,
            list_input: None,
            list_error: false,
            custom: None,
            lower: None,
            error: false,
            held: false,
            up: true,
            interrupted: false,
            light: 2,
            resume: 4,
            option: None,
            priority: 0,
            checking: None,
            interval: 0,
            next_pin: 0,
            cursor: 0,
            skipped: [0; 64],
            skip_count: 0,
            favorites: [0; 16],
            fav_len: 0,
            changed: 0,
            step: 0,
            fast: true,
        }
    }

    pub fn pin(&mut self, rank: u16) {
        if let Some(i) = self.favorites[..self.fav_len]
            .iter()
            .position(|&n| n == rank)
        {
            self.favorites.copy_within(i + 1..self.fav_len, i);
            self.fav_len -= 1;
            self.priority = self.priority.min(self.fav_len);
            if self.fav_len == 0 && self.list == 27 {
                self.list = 25;
            }
        } else if self.fav_len < self.favorites.len() {
            self.favorites[self.fav_len] = rank;
            self.fav_len += 1;
        }
    }

    pub fn size(&self, channels: &(impl ChannelCatalog + ?Sized), list: u8) -> usize {
        if list == 27 {
            self.fav_len
        } else {
            channels.list_count(list)
        }
    }

    pub fn next_list(
        &self,
        channels: &(impl ChannelCatalog + ?Sized),
        current: u8,
        up: bool,
    ) -> u8 {
        let mut list = current;
        for _ in 0..27 {
            list = if up {
                list % 27 + 1
            } else {
                (list + 25) % 27 + 1
            };
            if self.size(channels, list) > 0 {
                return list;
            }
        }
        current
    }

    // A snapshot is taken only on a journal save, never per tuner step.
    pub fn checkpoint(&self, out: &mut [u8], channels: &(impl ChannelCatalog + ?Sized)) {
        // A catalog rank can move when another memory is deleted. Persist the ID.
        let position = if self.row == 0 {
            let Some(RadioRequest::TuneChannel { id }) = self.checkpoint_request(channels) else {
                return;
            };
            u32::from(id)
        } else {
            self.cursor
        };
        let Some(step) = super::STEPS_10HZ.iter().position(|&n| n == self.step) else {
            return;
        };
        out[0] = 0x80 | self.row as u8 | (u8::from(self.up) << 2);
        out[1] = step as u8;
        out[2..].copy_from_slice(&position.to_le_bytes());
    }

    pub fn restore_checkpoint(
        &mut self,
        data: &[u8],
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> bool {
        if data[0] & 0xf8 != 0x80 {
            return false;
        }
        let Some(&step) = super::STEPS_10HZ.get(usize::from(data[1])) else {
            return false;
        };
        let cursor = u32::from_le_bytes([data[2], data[3], data[4], data[5]]);
        self.row = usize::from(data[0] & 3);
        self.step = step;
        self.up = data[0] & 4 != 0;
        self.cursor = if self.row == 0 {
            let Ok(id) = u16::try_from(cursor) else {
                return false;
            };
            let Some(rank) = channels.rank_of(id) else {
                return false;
            };
            if self.list == 27 {
                let Some(index) = self.favorites[..self.fav_len]
                    .iter()
                    .position(|&n| usize::from(n) == rank)
                else {
                    return false;
                };
                index as u32
            } else {
                rank as u32
            }
        } else {
            cursor
        };
        self.interrupted = self.checkpoint_request(channels).is_some();
        if !self.interrupted {
            self.row = 0;
        }
        self.interrupted
    }

    fn checkpoint_request(
        &self,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<RadioRequest> {
        if self.row == 0 {
            let rank = self.cursor as usize;
            let id = if self.list == 27 {
                channels
                    .get(usize::from(*self.favorites[..self.fav_len].get(rank)?))?
                    .id
            } else {
                if rank >= channels.count() {
                    return None;
                }
                channels.scan_id(rank, self.list)?
            };
            Some(RadioRequest::TuneChannel { id })
        } else {
            let (lo, hi) = self.bounds()?;
            ((lo..=hi).contains(&self.cursor) && (self.cursor - lo).is_multiple_of(self.step))
                .then_some(RadioRequest::TuneFrequency {
                    frequency_10hz: self.cursor,
                })
        }
    }

    fn bounds(&self) -> Option<(u32, u32)> {
        match self.row {
            1 | 2 => Some(RANGES[self.row - 1]),
            3 => self.custom,
            _ => None,
        }
    }

    pub(super) fn progress(&self, count: usize) -> usize {
        let (position, total) = if let Some((lo, hi)) = self.bounds() {
            ((self.cursor - lo) / self.step, (hi - lo) / self.step)
        } else {
            (self.cursor, count.saturating_sub(1) as u32)
        };
        if total == 0 {
            return 120;
        }
        // Avoid overflow even for a 10 Hz step spanning the whole tuner.
        let scale = total / 1_000_000 + 1;
        1 + (119 * (position / scale) / (total / scale)) as usize
    }

    // Catalog ranks are below the smallest supported frequency (in 10 Hz).
    // Range skips use frequency, so the same signal isn't reintroduced by a pin.
    fn position(&self, cursor: u32) -> u32 {
        if self.row == 0 && self.list == 27 {
            self.favorites[cursor as usize] as u32
        } else {
            cursor
        }
    }

    fn priority_position(
        &self,
        index: usize,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<(u32, u16)> {
        let rank = self.favorites[index];
        let row = channels.get(rank as usize)?;
        Some((
            if self.row == 0 {
                rank as u32
            } else {
                row.frequency_10hz
            },
            row.id,
        ))
    }

    fn check_priority(
        &mut self,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<RadioRequest> {
        if self.priority == 0 || self.interval < 4 || self.checking.is_some() {
            return None;
        }
        self.interval = 0;
        for _ in 0..self.priority {
            let pin = self.next_pin;
            self.next_pin = (pin + 1) % self.priority;
            if let Some((pos, id)) = self.priority_position(pin, channels)
                && pos != self.position(self.cursor)
                && !self.skipped[..self.skip_count].contains(&pos)
            {
                self.checking = Some(pin);
                return Some(RadioRequest::TuneChannel { id });
            }
        }
        None
    }

    fn advanced(&mut self, cursor: u32, first: bool) {
        self.cursor = cursor;
        self.checking = None;
        if first {
            self.next_pin = 0;
            self.interval = 1;
        } else {
            self.interval = self.interval.saturating_add(1);
        }
    }

    fn advance(
        &mut self,
        channels: &(impl ChannelCatalog + ?Sized),
        first: bool,
    ) -> Option<RadioRequest> {
        if let Some((lo, hi)) = self.bounds() {
            let last = lo + (hi - lo) / self.step * self.step;
            let mut candidate = self.cursor;
            for _ in 0..=self.skip_count {
                candidate = if first {
                    lo
                } else if self.up {
                    if candidate >= last {
                        lo
                    } else {
                        candidate + self.step
                    }
                } else if candidate <= lo {
                    last
                } else {
                    candidate - self.step
                };
                if !self.skipped[..self.skip_count].contains(&candidate) {
                    self.advanced(candidate, first);
                    return Some(RadioRequest::TuneFrequency {
                        frequency_10hz: candidate,
                    });
                }
            }
            return None;
        }
        let count = if self.list == 27 {
            self.fav_len
        } else {
            channels.count()
        };
        for n in 0..count {
            let rank = if first {
                n
            } else if self.up {
                (self.cursor as usize + n + 1) % count
            } else {
                (self.cursor as usize + count - n - 1) % count
            };
            if !self.skipped[..self.skip_count].contains(&self.position(rank as u32))
                && let Some(id) = (if self.list == 27 {
                    channels
                        .get(usize::from(self.favorites[rank]))
                        .map(|c| c.id)
                } else {
                    channels.scan_id(rank, self.list)
                })
            {
                self.advanced(rank as u32, first);
                return Some(RadioRequest::TuneChannel { id });
            }
        }
        None
    }
}

impl Ui {
    pub fn scanning(&self) -> bool {
        self.screen == Screen::Scanning
    }

    pub fn backlight_ms(&self) -> u32 {
        match self.scan.light {
            61 => u32::MAX,
            n => n as u32 * 5000,
        }
    }

    /// Apply validated bank timer codes before the first frame.
    pub fn load_timers(&mut self, backlight: u8, auto_lock: u8, resume: u8) {
        if usize::from(backlight) < LIGHT_COUNT {
            self.scan.light = backlight.into();
        }
        if usize::from(auto_lock) < super::keys::LOCK_COUNT {
            self.keys.values[0] = auto_lock.into();
        }
        self.scan.resume = match resume {
            0 => STOP,
            1..=104 => usize::from(resume),
            _ => self.scan.resume,
        };
    }

    pub fn scan_held(&self) -> bool {
        self.scanning() && self.scan.held
    }

    /// Fast scan wants a quick probe now: scanning, not holding on a signal.
    pub fn scan_probe_due(&self) -> bool {
        self.scanning() && self.scan.fast && !self.scan.held
    }

    /// The quick probe found nothing: move on without the usual dwell.
    pub fn scan_skip_quiet(
        &mut self,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<RadioRequest> {
        if !self.scan_probe_due() {
            return None;
        }
        self.scan.changed = self.now;
        self.scan
            .check_priority(channels)
            .or_else(|| self.scan.advance(channels, false))
    }

    pub fn scan_poll(
        &mut self,
        receiving: bool,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<RadioRequest> {
        if !self.scanning() {
            return None;
        }
        let scan = &mut self.scan;
        if receiving && scan.resume == STOP {
            self.screen = Screen::Radio;
            scan.held = false;
            return None;
        }
        let timed = scan.resume > 80 && scan.resume < STOP;
        if receiving {
            if !scan.held || !timed {
                scan.changed = self.now;
            }
            scan.held = true;
            if !timed {
                return None;
            }
        }
        let wait = if !scan.held {
            150
        } else if timed {
            (scan.resume as u32 - 80) * 5000
        } else {
            scan.resume as u32 * 250
        };
        if self.now.wrapping_sub(scan.changed) < wait {
            return None;
        }
        scan.held = false;
        scan.changed = self.now;
        scan.check_priority(channels)
            .or_else(|| scan.advance(channels, false))
    }

    pub(super) fn scan_key(
        &mut self,
        key: Key,
        step: u32,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<RadioRequest> {
        if self.scan.interrupted {
            match key {
                Key::Menu => {
                    let request = self.scan.checkpoint_request(channels)?;
                    self.scan.interrupted = false;
                    self.scan.changed = self.now;
                    self.scan.advanced(self.scan.cursor, true);
                    self.screen = Screen::Scanning;
                    return Some(request);
                }
                Key::Exit | Key::Function => {
                    self.scan.interrupted = false;
                    self.screen = Screen::Radio;
                }
                _ => {}
            }
            return None;
        }
        // The upper side key opens the last scan and starts it on the next press.
        let key = match (self.screen, key) {
            (Screen::Scan, Key::Scan) => Key::Menu,
            (Screen::Scanning, Key::Scan) => Key::Exit,
            _ => key,
        };
        let s = &mut self.scan;
        let mut requested = None;
        s.list_error = false;
        if self.screen == Screen::Scanning && s.row == 0 {
            match (s.list_input.take(), key) {
                (None, Key::Digit(2)) => {
                    s.list_input = Some(10);
                    return None;
                }
                (Some(10), Key::Digit(n @ 0..=9)) => {
                    s.list_input = Some(n);
                    return None;
                }
                (Some(tens), Key::Digit(n @ 0..=9)) => {
                    let list = match tens * 10 + n {
                        0 => 25,
                        i @ 1..=24 => i,
                        25 => 26,
                        26 => 27,
                        _ => 0,
                    };
                    if list == 0 || s.size(channels, list) == 0 {
                        s.list_error = true;
                        return None;
                    }
                    requested = Some(list);
                }
                (Some(_), Key::Exit) => return None,
                _ => {}
            }
        }
        let key = if requested.is_some() { Key::Digit(1) } else { key };
        match (self.screen, key) {
            (_, Key::Function) => {
                self.entry = FrequencyEntry::new();
                self.screen = Screen::Radio;
            }
            (Screen::Scanning, Key::Exit | Key::Menu) => self.screen = Screen::Radio,
            (Screen::Scanning, Key::Digit(0)) if s.skip_count > 0 => {
                s.skip_count -= 1;
                s.error = false;
            }
            (Screen::Scanning, Key::Digit(1)) if s.row == 0 => {
                let next = requested.unwrap_or_else(|| s.next_list(channels, s.list, true));
                if next == s.list {
                    return None;
                }
                let old = (s.list, s.skip_count);
                s.list = next;
                s.skip_count = 0;
                if let Some(request) = s.advance(channels, true) {
                    s.held = false;
                    s.changed = self.now;
                    s.error = false;
                    return Some(request);
                }
                (s.list, s.skip_count) = old;
                s.error = true;
            }
            (Screen::Scanning, Key::Star) => {
                if s.skip_count < s.skipped.len() {
                    s.skipped[s.skip_count] = match s.checking {
                        Some(i) => s.priority_position(i, channels)?.0,
                        None => s.position(s.cursor),
                    };
                    s.skip_count += 1;
                    if let Some(next) = s.advance(channels, false) {
                        s.held = false;
                        s.error = false;
                        s.changed = self.now;
                        return Some(next);
                    }
                    s.skip_count -= 1;
                }
                s.error = true;
            }
            (Screen::Scanning, Key::Up | Key::Down) => {
                s.error = false;
                s.up = key == Key::Up;
                s.changed = self.now;
                s.held = false;
                return s.advance(channels, false);
            }
            (Screen::Scan, Key::Exit) => {
                s.error = false;
                self.screen = if self.shortcut {
                    Screen::Radio
                } else {
                    Screen::Launcher
                }
            }
            (Screen::Scan, Key::Up | Key::Down) => {
                s.error = false;
                s.row = move_selection(s.row, 4, key);
            }
            (Screen::Scan, Key::Digit(2)) => {
                s.priority = (s.priority + 1) % (s.fav_len.min(2) + 1);
            }
            (Screen::Scan, Key::Star) if s.row == 0 => {
                s.option = Some(usize::from(s.list - 1));
            }
            (Screen::Scan, Key::Star | Key::Menu)
                if s.row == 3 && (s.custom.is_none() || key == Key::Star) =>
            {
                s.lower = None;
                s.error = false;
                self.screen = Screen::Range;
            }
            (Screen::Range, Key::Digit(n)) => {
                s.error = false;
                self.entry.push(n);
            }
            (Screen::Range, Key::Star) => {
                self.entry.len = self.entry.len.saturating_sub(1);
                s.error = false;
            }
            (Screen::Range, Key::Exit) => {
                self.entry.len = 0;
                s.error = false;
                self.screen = Screen::Scan;
            }
            (Screen::Range, Key::Menu) => {
                let Some(value) = self.entry.frequency().filter(|f| {
                    (1_800_000..=130_000_000).contains(f) && s.lower.is_none_or(|lo| *f > lo)
                }) else {
                    s.error = true;
                    return None;
                };
                if let Some(lo) = s.lower {
                    s.custom = Some((lo, value));
                    self.screen = Screen::Scan;
                } else {
                    s.lower = Some(value);
                }
                self.entry.len = 0;
                s.error = false;
            }
            (Screen::Scan, Key::Menu) => {
                s.list_input = None;
                s.up = true;
                s.held = false;
                s.changed = self.now;
                s.step = step.max(1);
                s.skip_count = 0;
                let request = s.advance(channels, true);
                s.error = request.is_none();
                if request.is_some() {
                    self.screen = Screen::Scanning;
                }
                return request;
            }
            _ => {}
        }
        None
    }

    pub(super) fn option_key(&mut self, key: Key, channels: &(impl ChannelCatalog + ?Sized)) {
        let Some(index) = self.scan.option else {
            return;
        };
        let list = self.screen == Screen::Scan;
        match key {
            Key::Menu => {
                if list {
                    self.scan.list = index as u8 + 1;
                } else if self.settings_row == super::row::WATCH {
                    self.full_watch = index == 2;
                    self.settings.dual_watch_layout = index >= 1;
                } else if self.settings_row == super::row::BRIGHTNESS {
                    self.brightness = index as u8 + 1;
                } else if self.settings_row == super::row::LIGHT {
                    self.scan.light = index;
                } else {
                    self.scan.resume = index;
                }
                self.scan.error = false;
                self.scan.option = None;
            }
            Key::Up | Key::Down => {
                if list {
                    let next = self
                        .scan
                        .next_list(channels, index as u8 + 1, key == Key::Up);
                    self.scan.option = Some(usize::from(next - 1));
                    return;
                }
                let len = match self.settings_row {
                    super::row::WATCH => self.watch_choices(),
                    super::row::LIGHT => LIGHT_COUNT,
                    super::row::BRIGHTNESS => super::BRIGHTNESS_STEPS,
                    _ => RESUME_COUNT,
                };
                self.scan.option = Some(if key == Key::Up {
                    (index + 1) % len
                } else {
                    (index + len - 1) % len
                });
            }
            Key::Digit(n @ 0..=5) if !list && self.settings_row == super::row::LIGHT => {
                self.scan.option = Some([0, 2, 6, 12, 60, 61][n as usize]);
            }
            Key::Digit(n @ 0..=3) if !list && self.settings_row == super::row::RESUME => {
                self.scan.option = Some([0, 4, 81, STOP][n as usize]);
            }
            Key::Exit | Key::Function => {
                self.scan.option = None;
                if key == Key::Function {
                    self.screen = Screen::Radio;
                }
            }
            _ => {}
        }
    }
}
