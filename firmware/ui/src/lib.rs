// SPDX-License-Identifier: Apache-2.0
#![no_std]

use clearwave_apps::{App, Event, NAMES, Running};

mod art;

/// Draw text for installed apps: font 0 tiny, 1 normal, 2 big digits.
/// Returns the x after the text.
pub fn draw_text(frame: &mut Framebuffer, x: usize, y: usize, font: u8, text: &[u8], ink: bool) -> usize {
    let font = match font {
        0 => art::Font::Tiny,
        2 => art::Font::Big,
        _ => art::Font::Ui,
    };
    art::text(frame, font, x, y, text, ink)
}
/// Fill a rectangle for installed apps; ink true is black.
pub fn fill_rect(frame: &mut Framebuffer, x: usize, y: usize, w: usize, h: usize, ink: bool) {
    frame.fill(x, y, w, h, ink);
}

mod broadcast;
mod discovery;
mod editor;
mod installed;
pub use installed::MAX_INSTALLED;
mod framebuffer;
mod instruments;
mod keys;
mod lab;
mod power;
pub mod preferences;
mod sound;
pub use editor::{EditTarget, NAME_MAX};
mod transmit;
pub use sound::Sound;
pub use transmit::{TIMEOUTS_S, TxAllowed, TxPlan};
mod render;
mod scan;

pub use clearwave_core::{app, bandplan, ptt, repeater, saver, serial, slots, tones, txpower};
pub use framebuffer::{FRAME_BYTES, Framebuffer, HEIGHT, WIDTH};
pub use power::battery_percent;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Menu,
    Exit,
    Up,
    Down,
    Digit(u8),
    Ptt,
    Star,
    Scan,
    LowerSide,
    Function,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Screen {
    Radio,
    Launcher,
    Banks,
    Power,
    Transmit,
    Sound,
    Edit,
    Fm,
    Install,
    Instrument,
    Cable,
    Lab,
    About,
    Channels,
    Controls,
    Settings,
    Scan,
    Range,
    Scanning,
    Apps,
    App,
    Spectrum,
    Heard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RadioRequest {
    SwitchVfo,
    SelectBank(u8),
    TuneFrequency {
        frequency_10hz: u32,
    },
    TuneChannel {
        id: u16,
    },
    /// Move the active VFO one step, or to the next or previous saved channel.
    Step {
        up: bool,
    },
    /// Squelch level, 0 (open) through 9.
    SetSquelch {
        level: u8,
    },
    /// Tuning step in units of 10 Hz, from [`STEPS_10HZ`].
    SetStep {
        step_10hz: u32,
    },
    SetBandwidth {
        narrow: bool,
    },
    SetModulation {
        modulation: Modulation,
    },
    /// Listen on a repeater's input and transmit on its output, or back.
    ToggleReverse,
    /// Save the active side to the first free channel with this name.
    SaveChannel {
        name: [u8; editor::NAME_MAX],
        len: usize,
    },
    /// Rename the active side's channel.
    RenameChannel {
        name: [u8; editor::NAME_MAX],
        len: usize,
    },
    /// Put the active side's channel in a scan list: 0 off, 1–24, 25 all.
    SetScanList(u8),
    /// Delete the active side's channel.
    DeleteChannel,
    /// FM broadcast radio on, in 100 kHz units (875–1080), or off.
    FmRadio(Option<u16>),
    /// The owner approved (true) or refused an app install offered by the Lab.
    InstallApp(bool),
    /// Run the installed app in this flash slot.
    LaunchApp(u8),
    /// The owner approved (true) or kept an app the Lab asked to remove.
    RemoveApp(bool),
}

/// Tuning steps the Controls screen offers, in units of 10 Hz.
pub const STEPS_10HZ: [u32; 24] = [
    1, 5, 10, 25, 50, 100, 125, 250, 500, 625, 833, 900, 1000, 1250, 1500, 2000, 2500, 3000, 5000,
    10000, 12500, 20000, 25000, 50000,
];

/// Receive controls for the active VFO, read back from the radio after each change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RadioControls {
    pub squelch: u8,
    pub step_10hz: u32,
    pub narrow: bool,
    pub modulation: Modulation,
}

impl RadioControls {
    // The preview and keypad share the same ordering and end stops.
    fn adjusted(mut self, row: usize, up: bool) -> Self {
        let draft = &mut self;
        match row {
            0 => {
                draft.squelch = if up {
                    (draft.squelch + 1).min(9)
                } else {
                    draft.squelch.saturating_sub(1)
                }
            }
            1 => {
                draft.step_10hz = if up {
                    draft.next_step()
                } else {
                    STEPS_10HZ
                        .iter()
                        .rev()
                        .copied()
                        .find(|&n| n < draft.step_10hz)
                        .unwrap_or(STEPS_10HZ[STEPS_10HZ.len() - 1])
                }
            }
            _ => {
                draft.modulation = match (draft.modulation, up) {
                    (Modulation::Fm, true) | (Modulation::Usb, false) => Modulation::Am,
                    (Modulation::Am, true) | (Modulation::Fm, false) => Modulation::Usb,
                    _ => Modulation::Fm,
                }
            }
        }
        self
    }

    fn next_step(self) -> u32 {
        STEPS_10HZ
            .iter()
            .copied()
            .find(|&step| step > self.step_10hz)
            .unwrap_or(STEPS_10HZ[0])
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct DisplaySettings {
    pub dual_watch_layout: bool,
    pub inverted: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Modulation {
    Fm,
    Am,
    Usb,
}

#[derive(Clone, Copy)]
pub struct Vfo<'a> {
    /// Shift, offset, codes and reverse, shown on the home screen.
    pub repeater: repeater::Repeater,
    pub frequency_10hz: u32,
    pub name: &'a [u8],
    pub modulation: Modulation,
    pub receiving: bool,
    /// Relative level on a scale of zero through eight display segments.
    pub signal_segments: u8,
}

#[derive(Clone, Copy)]
pub struct RadioView<'a> {
    pub vfo_a: Vfo<'a>,
    pub vfo_b: Option<Vfo<'a>>,
    pub active_b: bool,
    pub battery_percent: u8,
    pub controls: RadioControls,
}

#[derive(Clone, Copy)]
pub struct Channel<'a> {
    pub id: u16,
    pub name: &'a [u8],
    pub frequency_10hz: u32,
}

/// A short channel row fetched on demand from the platform's indexed catalog.
#[derive(Clone, Copy)]
pub struct ChannelRow {
    pub id: u16,
    pub name: [u8; 12],
    pub frequency_10hz: u32,
}

impl ChannelRow {
    pub fn trimmed_name(&self) -> &[u8] {
        let end = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        &self.name[..end]
    }
}

#[derive(Clone, Copy)]
pub struct BankPreview {
    pub count: usize,
    pub first: Option<ChannelRow>,
}

pub trait ChannelCatalog {
    fn rank_of(&self, id: u16) -> Option<usize> {
        (0..self.count()).find(|&i| self.get(i).is_some_and(|r| r.id == id))
    }
    fn active_bank(&self) -> u8 {
        0
    }
    fn preview_bank(&self, _bank: u8) -> Option<BankPreview> {
        None
    }
    fn count(&self) -> usize;
    fn get(&self, index: usize) -> Option<ChannelRow>;
    fn by_id(&self, id: u16) -> Option<ChannelRow> {
        (0..self.count())
            .filter_map(|i| self.get(i))
            .find(|row| row.id == id)
    }
    /// Number of assigned memories. Hardware uses a startup index.
    fn list_count(&self, list: u8) -> usize {
        (0..self.count())
            .filter(|&i| self.scan_id(i, list).is_some())
            .count()
    }
    fn list_label(&self, _list: u8) -> [u8; 3] {
        [0; 3]
    }
    fn scan_id(&self, index: usize, _list: u8) -> Option<u16> {
        Some(self.get(index)?.id)
    }
}

impl ChannelCatalog for [Channel<'_>] {
    fn count(&self) -> usize {
        self.len()
    }

    fn get(&self, index: usize) -> Option<ChannelRow> {
        let item = <[_]>::get(self, index)?;
        let mut name = [0; 12];
        let len = name.len().min(item.name.len());
        name[..len].copy_from_slice(&item.name[..len]);
        Some(ChannelRow {
            id: item.id,
            name,
            frequency_10hz: item.frequency_10hz,
        })
    }
}

const LAUNCHER: [Screen; 9] = [
    Screen::Channels,
    Screen::Controls,
    Screen::Settings,
    Screen::Scan,
    Screen::Apps,
    Screen::Banks,
    Screen::Power,
    Screen::Transmit,
    Screen::Edit,
];
const CONTROL_ROWS: usize = 4;
/// Settings page rows, in display order.
pub(crate) mod row {
    pub const WATCH: usize = 0;
    pub const SCREEN: usize = 1;
    pub const LIGHT: usize = 2;
    pub const BRIGHTNESS: usize = 3;
    pub const RESUME: usize = 4;
    pub const SPEED: usize = 5;
    pub const SOUND: usize = 6;
    pub const KEYS: usize = 7;
    pub const BATTERY: usize = 8;
    pub const TRANSMIT: usize = 9;
    pub const BANK: usize = 10;
    pub const ABOUT: usize = 11;
}
const DISPLAY_ROWS: usize = 12;
/// Backlight brightness steps, 1–10 (Fusion's dimming table).
pub const BRIGHTNESS_STEPS: usize = 10;

// Global keypad codes follow display order. SDK additions append after the
// built-ins so they never renumber a saved shortcut.
const BUILTINS: [usize; 12] = [2, 5, 3, 6, 7, 8, 9, 0, 4, 1, 10, 11];
const APP_COUNT: usize = NAMES.len() + 9;
const _: () = assert!(APP_COUNT >= BUILTINS.len() && APP_COUNT <= 99);
fn app_id(pos: usize) -> usize {
    BUILTINS.get(pos).copied().unwrap_or(pos)
}
fn app_position(id: usize) -> usize {
    BUILTINS.iter().position(|&i| i == id).unwrap_or(id)
}
const GROUP_START: [usize; 4] = [0, 4, 7, APP_COUNT];
fn app_group(pos: usize) -> usize {
    GROUP_START.partition_point(|&start| start <= pos) - 1
}
fn matching_apps(first: u8, total: usize) -> core::ops::Range<usize> {
    let tens = usize::from(first) * 10;
    tens.saturating_sub(1).min(total)..(tens + 9).min(total)
}
#[derive(Clone, Copy, Default)]
enum AppInput {
    #[default]
    Browsing,
    First(u8),
    Invalid,
}
fn app_name(index: usize) -> &'static [u8] {
    match index {
        2 => b"Spectrum",
        3 => b"Last heard",
        5 => b"FM radio",
        6 => b"Fox Hunt",
        7 => b"CW reader",
        8 => b"APRS RX",
        9 => b"DTMF reader",
        10 => b"Cable import",
        11 => b"Lab link",
        _ => NAMES[app_slot(index)],
    }
}
fn is_tool(index: usize) -> bool {
    matches!(index, 2 | 3 | 5..=11)
}
fn app_slot(index: usize) -> usize {
    if index >= 12 {
        index - 9
    } else if index >= 4 {
        index - 2
    } else {
        index
    }
}

const _: () = assert!(core::mem::size_of::<Option<Running>>() * (NAMES.len() + 1) <= 512);

pub struct Ui {
    center: u32,
    discovery: discovery::Discovery,
    screen: Screen,
    launcher: usize,
    bank: u8,
    preview: Option<BankPreview>,
    keys: keys::Keys,
    power: power::Power,
    transmit: transmit::Transmit,
    sound: sound::SoundPage,
    editor: editor::Editor,
    installed: installed::Installed,
    fm: broadcast::Broadcast,
    /// The host was built with the transmitter driver.
    transmit_build: bool,
    /// Backlight brightness, 1–10.
    brightness: u8,
    /// Where EXIT returns from Battery, Transmit and Channel bank.
    back: Screen,
    scan: scan::Scan,
    app_index: usize,
    app_input: AppInput,
    instruments: instruments::Instruments,
    cable: u8,
    cable_at: u32,
    lab: lab::Lab,
    app: Option<Running>,
    parked: [Option<Running>; NAMES.len()],
    now: u32,
    shortcut: bool,
    channel: usize,
    recent: [u16; 8],
    recent_len: usize,
    on_memory: bool,
    recent_index: Option<usize>,
    favorite_index: Option<usize>,
    full_watch: bool,
    receiving_extra: Option<(usize, u8)>,
    heard_tone: Option<tones::Tone>,
    settings_row: usize,
    control_row: usize,
    draft: Option<RadioControls>,
    settings: DisplaySettings,
    entry: FrequencyEntry,
}

impl Ui {
    pub const fn new(settings: DisplaySettings) -> Self {
        Self {
            center: 14_552_500,
            discovery: discovery::Discovery::new(),
            screen: Screen::Radio,
            launcher: 0,
            bank: 0,
            preview: None,
            keys: keys::Keys::new(),
            power: power::Power::new(),
            transmit: transmit::Transmit::new(),
            sound: sound::SoundPage::new(),
            editor: editor::Editor::new(),
            installed: installed::Installed::new(),
            fm: broadcast::Broadcast::new(),
            transmit_build: false,
            brightness: 10,
            back: Screen::Radio,
            scan: scan::Scan::new(),
            app_index: 2,
            app_input: AppInput::Browsing,
            instruments: instruments::Instruments::new(),
            cable: 0,
            cable_at: 0,
            lab: lab::Lab::new(),
            app: None,
            parked: [const { None }; NAMES.len()],
            now: 0,
            shortcut: false,
            channel: 0,
            recent: [0; 8],
            recent_len: 0,
            on_memory: false,
            recent_index: None,
            favorite_index: None,
            full_watch: false,
            receiving_extra: None,
            heard_tone: None,
            settings_row: 0,
            control_row: 0,
            draft: None,
            settings,
            entry: FrequencyEntry::new(),
        }
    }

    /// Host monotonic time. The app decides when visible content has changed.
    pub fn tick(&mut self, now: u32) -> bool {
        let delta = now.wrapping_sub(self.now);
        self.now = now;
        let mut dirty = self
            .keys
            .tick(now, self.screen == Screen::Radio && self.entry.len == 0);
        if self.screen == Screen::Lab {
            dirty |= self.lab.tick(now);
        }
        if self.screen == Screen::Cable
            && self.cable == 1
            && now.wrapping_sub(self.cable_at) >= 60_000
        {
            self.cable = 0;
            dirty = true;
        }
        if self.screen == Screen::Heard {
            dirty |= now / 1000 != now.wrapping_sub(delta) / 1000;
        }
        if delta != 0 {
            if let Some(app) = &mut self.app {
                dirty |= app.event(Event::Elapsed(delta));
            }
            for app in self.parked.iter_mut().flatten() {
                let old = app.alert();
                app.event(Event::Elapsed(delta));
                dirty |= old != app.alert();
            }
        }
        dirty
    }

    pub fn cable_open(&self) -> bool {
        self.screen == Screen::Cable && self.cable == 1
    }
    pub fn cable_result(&mut self, ok: bool, done: bool) {
        self.cable_at = self.now;
        self.cable = if !ok {
            3
        } else if done {
            2
        } else {
            1
        };
    }

    pub fn alert(&self) -> Option<&'static [u8]> {
        self.app
            .iter()
            .chain(self.parked.iter().flatten())
            .find_map(|app| app.alert())
    }

    /// Record the active memory at home. The catalog is immutable for this boot.
    /// Never record transient scan positions or a row merely browsed in the list.
    pub fn follow_channel(&mut self, rank: Option<usize>) {
        if self.screen != Screen::Radio {
            return;
        }
        self.recent_index = None;
        self.favorite_index = None;
        self.on_memory = rank.is_some();
        let Some(rank) = rank.and_then(|n| u16::try_from(n).ok()) else {
            return;
        };
        self.channel = usize::from(rank);
        let end = match self.recent[..self.recent_len]
            .iter()
            .position(|&n| n == rank)
        {
            Some(i) => i,
            None => {
                self.recent_len = (self.recent_len + 1).min(self.recent.len());
                self.recent_len - 1
            }
        };
        self.recent.copy_within(..end, 1);
        self.recent[0] = rank;
    }

    pub fn showing_recent(&self) -> bool {
        self.screen == Screen::Channels && self.recent_index.is_some()
    }

    fn visible_rank(&self, index: usize) -> usize {
        if self.favorite_index.is_some() {
            usize::from(self.scan.favorites[index])
        } else if self.showing_recent() {
            usize::from(self.recent[index])
        } else {
            index
        }
    }

    pub const fn editing_value(&self) -> bool {
        self.power.edit.is_some()
            || self.draft.is_some()
            || self.scan.option.is_some()
            || self.keys.edit.is_some()
    }

    pub const fn screen(&self) -> Screen {
        self.screen
    }

    pub const fn display_settings(&self) -> DisplaySettings {
        self.settings
    }

    /// The caller applies receiving and tuning requests after platform validation.
    /// PTT is owned by the radio controller and produces no UI effect.
    /// `controls` is the radio's current state; control requests carry the new value.
    pub fn press(
        &mut self,
        key: Key,
        controls: RadioControls,
        channels: &[Channel<'_>],
    ) -> Option<RadioRequest> {
        self.press_catalog(key, controls, channels)
    }

    pub fn press_catalog(
        &mut self,
        key: Key,
        controls: RadioControls,
        channels: &(impl ChannelCatalog + ?Sized),
    ) -> Option<RadioRequest> {
        if self.keys.input(key, self.now) {
            return None;
        }
        if self.screen == Screen::Radio
            && self.entry.len == 0
            && matches!(key, Key::Scan | Key::LowerSide)
        {
            return self.side_action(key == Key::Scan, controls.step_10hz);
        }
        let key = if key == Key::LowerSide {
            Key::Function
        } else {
            key
        };
        if self.screen == Screen::Lab {
            self.lab_key(key);
            return None;
        }
        if self.screen == Screen::Cable {
            match key {
                Key::Exit | Key::Function => {
                    self.cable = 0;
                    self.screen = if key == Key::Exit {
                        Screen::Apps
                    } else {
                        Screen::Radio
                    };
                }
                Key::Menu if self.cable == 0 => {
                    self.cable = 1;
                    self.cable_at = self.now;
                }
                _ => {}
            }
            return None;
        }
        if self.screen == Screen::Instrument {
            self.instrument_key(key);
            return None;
        }
        if self.screen == Screen::Power {
            self.power_key(key);
            return None;
        }
        if self.screen == Screen::Transmit {
            self.transmit_key(key);
            return None;
        }
        if self.screen == Screen::Sound {
            self.sound_key(key);
            return None;
        }
        if self.screen == Screen::Edit {
            return self.editor_key(key);
        }
        if self.screen == Screen::Install {
            return self.install_key(key);
        }
        if self.screen == Screen::Fm {
            return self.fm_key(key);
        }
        if self.key_settings() {
            self.key_preferences(key);
            return None;
        }
        if matches!(self.screen, Screen::Spectrum | Screen::Heard) {
            return self.tool_key(key);
        }
        if self.scan.option.is_some() {
            self.option_key(key, channels);
            return None;
        }
        if matches!(self.screen, Screen::Scan | Screen::Scanning | Screen::Range) {
            return self.scan_key(key, controls.step_10hz, channels);
        }
        if let Some(app) = &mut self.app {
            match key {
                Key::Exit | Key::Function => {
                    if key == Key::Function {
                        self.parked[app_slot(self.app_index)] = self.app.take();
                    } else {
                        self.app = None;
                    }
                    self.screen = if key == Key::Exit {
                        Screen::Apps
                    } else {
                        Screen::Radio
                    };
                }
                Key::Ptt | Key::Scan => {}
                _ => {
                    app.event(match key {
                        Key::Up => Event::Up,
                        Key::Down => Event::Down,
                        Key::Star => Event::Star,
                        Key::Digit(n) => Event::Digit(n),
                        Key::Menu => Event::Select,
                        _ => unreachable!(),
                    });
                }
            }
            return None;
        }
        if let Some(draft) = self.draft.as_mut() {
            match key {
                Key::Exit => self.draft = None,
                Key::Function => {
                    self.draft = None;
                    self.screen = Screen::Radio;
                }
                Key::Menu => {
                    let value = self.draft.take()?;
                    return Some(match self.control_row {
                        0 => RadioRequest::SetSquelch {
                            level: value.squelch,
                        },
                        1 => RadioRequest::SetStep {
                            step_10hz: value.step_10hz,
                        },
                        _ => RadioRequest::SetModulation {
                            modulation: value.modulation,
                        },
                    });
                }
                Key::Digit(n @ 0..=9) if self.control_row == 0 => draft.squelch = n,
                Key::Up | Key::Down => {
                    *draft = draft.adjusted(self.control_row, key == Key::Up);
                }
                _ => {}
            }
            return None;
        }
        match (self.screen, key) {
            (Screen::Radio, Key::Exit) if self.entry.len == 0 => {
                if let Some(slot) = self
                    .parked
                    .iter_mut()
                    .find(|item| item.as_ref().is_some_and(|a| a.alert().is_some()))
                {
                    *slot = None;
                }
            }
            (Screen::Radio, Key::Up | Key::Down) if self.entry.len == 0 => {
                return Some(RadioRequest::Step { up: key == Key::Up });
            }
            (Screen::Radio, Key::Digit(digit)) => self.entry.push(digit),
            (Screen::Radio, Key::Menu) if self.entry.len > 0 => {
                let frequency_10hz = self.entry.frequency()?;
                self.entry.len = 0;
                return Some(RadioRequest::TuneFrequency { frequency_10hz });
            }
            (Screen::Radio, Key::Exit | Key::Function) if self.entry.len > 0 => self.entry.len = 0,
            (Screen::Launcher, Key::Scan) => {
                self.shortcut = true;
                self.open_tool(2, controls.step_10hz);
            }
            (Screen::Launcher, Key::Star) => self.lock(),
            (Screen::Settings, Key::Star) => {
                self.keys.page = true;
                self.settings_row = 0;
            }
            (Screen::Radio, Key::Star) if self.entry.len > 0 => self.entry.len -= 1,
            (Screen::Radio, Key::Star | Key::Function) if self.entry.len == 0 => {
                self.shortcut = true;
                self.screen = if key == Key::Star {
                    Screen::Channels
                } else {
                    self.control_row = 0;
                    Screen::Controls
                };
            }
            (_, Key::Function) if self.screen != Screen::Radio => {
                self.entry.len = 0;
                self.screen = Screen::Radio;
            }
            (Screen::Radio, Key::Menu) => {
                self.shortcut = false;
                self.launcher = 0;
                self.screen = Screen::Launcher;
            }
            (Screen::Banks, Key::Exit) => self.screen = self.back,
            (Screen::About, Key::Exit) => self.screen = Screen::Settings,
            (Screen::Banks, Key::Digit(1..=5) | Key::Up | Key::Down) => {
                self.bank = match key {
                    Key::Digit(n) => n - 1,
                    Key::Down => (self.bank + 1) % 5,
                    _ => (self.bank + 4) % 5,
                };
                self.preview = channels.preview_bank(self.bank);
            }
            (Screen::Banks, Key::Menu)
                if self
                    .preview
                    .is_some_and(|p| p.count > 0 && p.first.is_some()) =>
            {
                if self.bank == channels.active_bank() {
                    self.bank_result(true, false);
                } else {
                    return Some(RadioRequest::SelectBank(self.bank));
                }
            }
            (Screen::Launcher, Key::Digit(0)) => {
                self.screen = Screen::Radio;
                return Some(RadioRequest::SwitchVfo);
            }
            (Screen::Launcher, Key::Menu | Key::Digit(1..=9)) => {
                self.shortcut = matches!(key, Key::Digit(_));
                if let Key::Digit(n) = key {
                    self.launcher = usize::from(n - 1);
                }
                match LAUNCHER[self.launcher] {
                    Screen::Banks | Screen::Power | Screen::Transmit => {
                        let back = if self.shortcut {
                            Screen::Radio
                        } else {
                            Screen::Launcher
                        };
                        self.open_page(self.launcher as u8 + 1, back, channels);
                    }
                    Screen::Edit => {
                        self.editor.row = 0;
                        self.editor.mode = editor::Mode::List;
                        self.editor.result = None;
                        self.screen = Screen::Edit;
                    }
                    _ => self.open_selected(),
                }
            }
            (Screen::Launcher, Key::Exit) => self.screen = Screen::Radio,
            (Screen::Launcher, Key::Up | Key::Down) => {
                self.launcher = move_selection(self.launcher, LAUNCHER.len(), key);
            }
            (Screen::Apps, Key::Exit) if !matches!(self.app_input, AppInput::Browsing) => {
                self.app_input = AppInput::Browsing;
            }
            (Screen::Apps, Key::Star | Key::Scan | Key::Up | Key::Down) => {
                let input = core::mem::take(&mut self.app_input);
                let pos = app_position(self.app_index);
                if let AppInput::First(first) = input
                    && matches!(key, Key::Up | Key::Down)
                {
                    // Switch back to browsing at the first visible match.
                    let matches = matching_apps(first, self.app_total());
                    if !matches.is_empty() {
                        self.app_index = app_id(pos.clamp(
                            matches.start,
                            matches.end.saturating_sub(3).max(matches.start),
                        ));
                    }
                    return None;
                }
                let groups = self.app_groups();
                let next = match key {
                    Key::Star => GROUP_START[(app_group(pos) + 1) % groups],
                    Key::Scan => GROUP_START[(app_group(pos) + groups - 1) % groups],
                    _ => move_selection(pos, self.app_total(), key),
                };
                self.app_index = app_id(next);
            }
            (Screen::Apps, Key::Menu | Key::Digit(0..=9)) => {
                let input = core::mem::take(&mut self.app_input);
                let index = match (input, key) {
                    (AppInput::First(first), Key::Digit(last)) => {
                        let code = usize::from(first * 10 + last);
                        if !(1..=self.app_total()).contains(&code) {
                            self.app_input = AppInput::Invalid;
                            return None;
                        }
                        app_id(code - 1)
                    }
                    (_, Key::Digit(first)) => {
                        self.app_input = AppInput::First(first);
                        return None;
                    }
                    (AppInput::Browsing, _) => self.app_index,
                    _ => return None,
                };
                self.app_index = index;
                if let Some(app) = index.checked_sub(APP_COUNT).and_then(|i| self.installed().get(i)) {
                    return Some(RadioRequest::LaunchApp(*app));
                }
                if index == 11 {
                    self.lab.close();
                    self.screen = Screen::Lab;
                    return None;
                }
                if index == 10 {
                    self.cable = 0;
                    self.screen = Screen::Cable;
                    return None;
                }
                if (6..=9).contains(&index) {
                    self.instruments.reset();
                    self.screen = Screen::Instrument;
                    return None;
                }
                if index == 5 {
                    self.app_index = index;
                    self.fm.entry = 0;
                    self.screen = Screen::Fm;
                    return Some(RadioRequest::FmRadio(Some(self.fm.station)));
                } else if is_tool(index) {
                    self.open_tool(index, controls.step_10hz);
                } else if let Some(app) = self
                    .parked
                    .get_mut(app_slot(index))
                    .and_then(Option::take)
                    .or_else(|| Running::launch(app_slot(index)))
                {
                    self.app_index = index;
                    self.app = Some(app);
                    self.screen = Screen::App;
                }
            }
            (Screen::Channels, Key::Digit(n)) if self.entry.len < 4 => self.entry.push(n),
            (Screen::Channels, Key::Scan) if self.entry.len == 0 && channels.count() > 0 => {
                let rank = self.visible_rank(
                    self.favorite_index
                        .or(self.recent_index)
                        .unwrap_or_else(|| self.channel_index(channels.count())),
                );
                if channels
                    .get(rank)
                    .is_some_and(|c| (1_800_000..=130_000_000).contains(&c.frequency_10hz))
                {
                    self.scan.pin(rank as u16);
                    if self.scan.fav_len == 0 {
                        self.full_watch = false;
                    }
                    if let Some(i) = self.favorite_index {
                        self.favorite_index =
                            self.scan.fav_len.checked_sub(1).map(|last| last.min(i));
                    }
                }
            }
            (Screen::Channels, Key::Star) if self.entry.len == 0 => {
                if self.recent_index.is_some() {
                    self.recent_index = None;
                    if self.scan.fav_len > 0 {
                        self.favorite_index = Some(0);
                    }
                } else if self.favorite_index.is_some() {
                    self.favorite_index = None;
                } else if self.recent_len > 0 {
                    self.recent_index = Some(usize::from(self.on_memory && self.recent_len > 1));
                } else if self.scan.fav_len > 0 {
                    self.favorite_index = Some(0);
                }
            }
            (Screen::Channels, Key::Star) => self.entry.len = self.entry.len.saturating_sub(1),
            (Screen::Channels, Key::Exit) if self.entry.len > 0 => self.entry.len = 0,
            (Screen::Channels, Key::Menu) if self.entry.len > 0 => {
                let row = self.entered_channel(channels)?;
                self.entry.len = 0;
                self.screen = Screen::Radio;
                return Some(RadioRequest::TuneChannel { id: row.id });
            }
            (Screen::Channels, Key::Up | Key::Down) if self.entry.len == 0 => {
                if let Some(i) = self.favorite_index {
                    self.favorite_index = Some(move_selection(i, self.scan.fav_len, key));
                } else if let Some(i) = self.recent_index {
                    self.recent_index = Some(move_selection(i, self.recent_len, key));
                } else {
                    self.channel = move_selection(self.channel, channels.count(), key);
                }
            }
            (Screen::Controls, Key::Star) => {
                self.sound.row = 0;
                self.sound.edit = None;
                self.back = Screen::Controls;
                self.screen = Screen::Sound;
            }
            (Screen::Controls, Key::Scan) => {
                self.control_row = 1;
                self.draft = Some(controls);
            }
            (Screen::Controls, Key::Up | Key::Down) => {
                self.control_row = move_selection(self.control_row, CONTROL_ROWS, key);
            }
            (Screen::Controls, Key::Digit(level)) if self.control_row == 0 && level <= 9 => {
                return Some(RadioRequest::SetSquelch { level });
            }
            (Screen::Controls, Key::Menu) if self.control_row == 2 => {
                return Some(RadioRequest::SetBandwidth {
                    narrow: !controls.narrow,
                });
            }
            (Screen::Controls, Key::Menu) => self.draft = Some(controls),
            (Screen::Channels | Screen::Controls | Screen::Settings | Screen::Apps, Key::Exit) => {
                self.screen = if self.shortcut {
                    Screen::Radio
                } else {
                    Screen::Launcher
                };
            }
            (Screen::Channels, Key::Menu) => {
                let index = self
                    .recent_index
                    .or(self.favorite_index)
                    .map(|i| self.visible_rank(i))
                    .unwrap_or_else(|| self.channel_index(channels.count()));
                let channel = channels.get(index)?;
                self.screen = Screen::Radio;
                return Some(RadioRequest::TuneChannel { id: channel.id });
            }
            (Screen::Settings, Key::Scan) => {
                self.settings_row = (self.settings_row / 4 + 1) % 3 * 4;
            }
            (Screen::Settings, Key::Up | Key::Down) => {
                self.settings_row = move_selection(self.settings_row, DISPLAY_ROWS, key);
            }
            (Screen::Settings, Key::Digit(n @ 1..=9)) => self.settings_row = usize::from(n - 1),
            (Screen::Settings, Key::Digit(0)) => self.settings_row = 9,
            (Screen::Settings, Key::Menu) => match self.settings_row {
                row::WATCH => self.scan.option = Some(self.watch_index()),
                row::SCREEN => self.settings.inverted = !self.settings.inverted,
                row::LIGHT => self.scan.option = Some(self.scan.light),
                row::BRIGHTNESS => self.scan.option = Some(usize::from(self.brightness - 1)),
                row::RESUME => self.scan.option = Some(self.scan.resume),
                row::SPEED => self.scan.fast = !self.scan.fast,
                row::SOUND => {
                    self.back = Screen::Settings;
                    self.sound.edit = None;
                    self.sound.row = 0;
                    self.screen = Screen::Sound;
                }
                row::KEYS => {
                    self.keys.page = true;
                    self.keys.edit = None;
                    self.settings_row = 0;
                }
                // Links: Battery, Transmit, Channel bank; EXIT comes back here.
                row::BATTERY => self.open_page(7, Screen::Settings, channels),
                row::TRANSMIT => self.open_page(8, Screen::Settings, channels),
                row::BANK => self.open_page(6, Screen::Settings, channels),
                row::ABOUT => self.screen = Screen::About,
                _ => {}
            },
            _ => {}
        }
        None
    }

    /// Open Battery (7), Transmit (8) or Channel bank (6) on its first row.
    fn open_page(&mut self, page: u8, back: Screen, channels: &(impl ChannelCatalog + ?Sized)) {
        self.back = back;
        match page {
            7 => {
                self.power.edit = None;
                self.power.row = 0;
                self.screen = Screen::Power;
            }
            8 => {
                self.transmit.edit = None;
                self.transmit.row = 0;
                self.screen = Screen::Transmit;
            }
            _ => {
                self.screen = Screen::Banks;
                self.bank = channels.active_bank();
                self.preview = channels.preview_bank(self.bank);
            }
        }
    }

    /// Shown on the About page.
    pub fn set_transmit_build(&mut self, transmit: bool) {
        self.transmit_build = transmit;
    }

    /// Built-in apps plus installed ones; installed apps follow, numbered from 13.
    pub(crate) fn app_total(&self) -> usize {
        APP_COUNT + self.installed.len
    }

    /// Radio, Decode and Tools, plus Installed when any app is installed.
    pub(crate) fn app_groups(&self) -> usize {
        if self.installed.len > 0 { 4 } else { 3 }
    }

    /// A built-in app's name, or an installed app's.
    pub(crate) fn app_label(&self, id: usize) -> &[u8] {
        match id.checked_sub(APP_COUNT) {
            Some(_) => id.checked_sub(self.installed.first)
                .and_then(|row| self.installed.labels.get(row))
                .map_or(b"" as &[u8], |name| installed::trimmed(name)),
            None => app_name(id),
        }
    }

    /// Backlight brightness, 1 (dimmest) to 10 (full).
    pub fn brightness(&self) -> u8 {
        self.brightness
    }

    /// Single, Dual or Full watch, as the Settings value index.
    pub(crate) fn watch_index(&self) -> usize {
        if self.full_watch {
            2
        } else {
            usize::from(self.settings.dual_watch_layout)
        }
    }

    /// Full watch needs at least one pinned favorite.
    pub(crate) fn watch_choices(&self) -> usize {
        if self.scan.fav_len > 0 { 3 } else { 2 }
    }

    /// Extra watch positions are the first two pins, in insertion order.
    pub fn watch_ranks(&self) -> [Option<u16>; 2] {
        let pins = &self.scan.favorites[..self.scan.fav_len];
        if self.full_watch {
            [pins.first().copied(), pins.get(1).copied()]
        } else {
            [None; 2]
        }
    }

    /// The CTCSS tone or DCS code on the signal being heard. Returns true when
    /// the screen needs redrawing.
    pub fn heard_tone(&mut self, tone: Option<tones::Tone>) -> bool {
        let changed = self.heard_tone != tone;
        self.heard_tone = tone;
        changed
    }

    pub fn watch_signal(&mut self, side: usize, bars: u8) {
        self.receiving_extra = (2..4).contains(&side).then_some((side, bars));
    }

    /// Keep A and B independent even when their modulation differs on the same
    /// frequency. Skip redundant favorite frequencies and vacant positions.
    pub fn next_watch(current: usize, frequencies: [u32; 4]) -> usize {
        for offset in 1..=4 {
            let i = (current + offset) % 4;
            if i < 2 || (frequencies[i] != 0 && !frequencies[..i].contains(&frequencies[i])) {
                return i;
            }
        }
        0
    }

    /// Only invalidate bank-relative indices after the host has committed the switch.
    pub fn bank_result(&mut self, success: bool, changed: bool) {
        if self.screen != Screen::Banks {
            return;
        }
        self.preview = None;
        if !success {
            return;
        }
        if changed {
            self.recent_len = 0;
            self.on_memory = false;
            self.channel = 0;
            self.full_watch = false;
            self.receiving_extra = None;
            self.discovery.count = 0;
            self.discovery.selected = 0;
            self.scan.fav_len = 0;
            self.scan.list = 25;
            self.scan.priority = 0;
            self.scan.row = 0;
            self.scan.skip_count = 0;
            self.scan.checking = None;
            self.scan.held = false;
            self.scan.error = false;
        }
        self.shortcut = true;
        self.launcher = 0;
        self.open_selected();
    }

    fn open_selected(&mut self) {
        self.recent_index = None;
        self.favorite_index = None;
        self.screen = LAUNCHER[self.launcher];
        // Reopening a category always lands on its first action.
        match self.screen {
            Screen::Controls => self.control_row = 0,
            Screen::Settings => {
                self.settings_row = 0;
                self.keys.page = false;
            }
            Screen::Scan => {
                self.scan.error = false;
                self.scan.row = 0;
            }
            Screen::Apps => {
                self.app_input = AppInput::Browsing;
                self.app_index = app_id(0);
            }
            _ => {}
        }
    }

    pub const fn entering_digits(&self) -> bool {
        self.entry.len != 0
    }

    fn entered_channel(&self, channels: &(impl ChannelCatalog + ?Sized)) -> Option<ChannelRow> {
        let number = self.entry.digits[..self.entry.len]
            .iter()
            .fold(0u16, |n, d| n * 10 + u16::from(*d));
        channels.by_id(number.checked_sub(1)?)
    }

    fn channel_index(&self, len: usize) -> usize {
        self.channel.min(len.saturating_sub(1))
    }

    /// Render to the caller's single 1024-byte LCD buffer.
    pub fn render(&self, frame: &mut Framebuffer, radio: RadioView<'_>, channels: &[Channel<'_>]) {
        self.render_catalog(frame, radio, channels);
    }

    pub fn render_catalog(
        &self,
        frame: &mut Framebuffer,
        radio: RadioView<'_>,
        channels: &(impl ChannelCatalog + ?Sized),
    ) {
        render::screen(self, frame, radio, channels);
    }
}

fn move_selection(current: usize, len: usize, key: Key) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current.min(len - 1);
    if key == Key::Up {
        if current == 0 { len - 1 } else { current - 1 }
    } else if current + 1 == len {
        0
    } else {
        current + 1
    }
}

struct FrequencyEntry {
    digits: [u8; 7],
    len: usize,
}

impl FrequencyEntry {
    const fn new() -> Self {
        Self {
            digits: [0; 7],
            len: 0,
        }
    }

    fn push(&mut self, digit: u8) {
        if digit <= 9 && self.len < self.digits.len() {
            self.digits[self.len] = digit;
            self.len += 1;
        }
    }

    fn frequency(&self) -> Option<u32> {
        if self.len < 6 {
            return None;
        }
        let khz = self.digits[..self.len]
            .iter()
            .fold(0_u32, |value, &digit| value * 10 + u32::from(digit));
        (khz > 0).then_some(khz * 100)
    }

    fn display(&self) -> [u8; 8] {
        let integer = if self.len == 7 { 4 } else { 3 };
        let mut text = [b'_'; 8];
        text[integer] = b'.';
        for (i, &digit) in self.digits[..self.len].iter().enumerate() {
            let at = i + usize::from(i >= integer);
            text[at] = b'0' + digit;
        }
        if integer == 3 {
            text[7] = b' ';
        }
        text
    }
}
