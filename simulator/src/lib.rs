// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(target_arch = "wasm32", no_std)]
#![cfg(any(test, target_arch = "wasm32"))]
#[cfg(target_arch = "wasm32")]
mod script;
use clearwave_ui::{
    Channel, ChannelCatalog, ChannelRow, DisplaySettings, Framebuffer, Key, Modulation,
    RadioControls, RadioRequest, RadioView, Ui, Vfo,
};

const CHANNELS: &[Channel<'static>] = &[
    Channel {
        id: 12,
        name: b"RIDGE",
        frequency_10hz: 14_552_500,
    },
    Channel {
        id: 20,
        name: b"LOOKOUT",
        frequency_10hz: 43_392_000,
    },
    Channel {
        id: 43,
        name: b"RIVER",
        frequency_10hz: 14_625_000,
    },
    Channel {
        id: 61,
        name: b"NORTH",
        frequency_10hz: 43_750_000,
    },
];

#[derive(Clone, Copy)]
struct SampleChannels(u8);
impl SampleChannels {
    fn rows(self) -> &'static [Channel<'static>] {
        match self.0 {
            0 => CHANNELS,
            1 => &CHANNELS[2..],
            2 => &CHANNELS[1..2],
            _ => &[],
        }
    }
}

impl ChannelCatalog for SampleChannels {
    fn active_bank(&self) -> u8 {
        self.0
    }
    fn preview_bank(&self, bank: u8) -> Option<clearwave_ui::BankPreview> {
        let c = SampleChannels(bank);
        Some(clearwave_ui::BankPreview {
            count: c.count(),
            first: c.get(0),
        })
    }
    fn count(&self) -> usize {
        self.rows().len()
    }

    fn get(&self, index: usize) -> Option<ChannelRow> {
        ChannelCatalog::get(self.rows(), index)
    }

    fn list_label(&self, list: u8) -> [u8; 3] {
        match list {
            1 => *b"VHF",
            2 => *b"UHF",
            _ => [0; 3],
        }
    }

    fn scan_id(&self, index: usize, list: u8) -> Option<u16> {
        let row = self.get(index)?;
        let group = if row.frequency_10hz < 30_000_000 {
            1
        } else {
            2
        };
        (list == group || matches!(list, 25 | 26)).then_some(row.id)
    }
}

struct Simulator {
    ptt: clearwave_ui::ptt::Ptt,
    trigger: clearwave_ui::ptt::Trigger,
    /// The last transmit decision, for the PTT screen.
    tx: Result<clearwave_ui::TxAllowed, &'static [u8]>,
    held: bool,
    catalog: SampleChannels,
    ui: Ui,
    frame: Framebuffer,
    other: RadioControls,
    watch_side: usize,
    watch_since: u32,
    origin: Option<Vfo<'static>>,
    radio: RadioView<'static>,
}

impl Simulator {
    const fn new() -> Self {
        Self {
            catalog: SampleChannels(0),
            ptt: clearwave_ui::ptt::Ptt::new(),
            trigger: clearwave_ui::ptt::Trigger::new(),
            tx: Err(b""),
            held: false,
            ui: Ui::new(DisplaySettings {
                dual_watch_layout: false,
                inverted: false,
            }),
            frame: Framebuffer::new(),
            watch_side: 0,
            watch_since: 0,
            origin: None,
            other: RadioControls {
                squelch: 3,
                step_10hz: 1250,
                narrow: false,
                modulation: Modulation::Fm,
            },
            radio: RadioView {
                vfo_a: Vfo {
                    repeater: clearwave_ui::repeater::Repeater::NONE,
                    frequency_10hz: CHANNELS[0].frequency_10hz,
                    name: CHANNELS[0].name,
                    modulation: Modulation::Fm,
                    receiving: true,
                    signal_segments: 5,
                },
                vfo_b: Some(Vfo {
                    repeater: clearwave_ui::repeater::Repeater::NONE,
                    frequency_10hz: CHANNELS[1].frequency_10hz,
                    name: CHANNELS[1].name,
                    modulation: Modulation::Fm,
                    receiving: false,
                    signal_segments: 0,
                }),
                active_b: false,
                battery_percent: 74,
                controls: RadioControls {
                    squelch: 3,
                    step_10hz: 1250,
                    narrow: false,
                    modulation: Modulation::Fm,
                },
            },
        }
    }

    fn key(&mut self, code: u32) -> bool {
        if matches!(self.ptt.state(), clearwave_ui::ptt::State::Active(_)) && !self.held {
            if code == 11 {
                self.trigger = clearwave_ui::ptt::Trigger::new();
                self.ptt.update(0, false, None, 0);
                return true;
            }
            return false;
        }
        if self.held {
            return false;
        }
        let key = match code {
            0..=9 => Key::Digit(code as u8),
            10 => Key::Menu,
            11 => Key::Exit,
            12 => Key::Up,
            13 => Key::Down,
            14 => Key::Star,
            15 => Key::Function,
            16 => Key::Scan,
            17 => Key::LowerSide,
            _ => return false,
        };
        self.ui.set_center(self.radio.vfo_a.frequency_10hz);
        self.ui.follow_channel(
            self.catalog
                .rows()
                .iter()
                .position(|ch| ch.name == self.radio.vfo_a.name),
        );
        let scanning = self.ui.scanning();
        let watch = (
            self.ui.watch_ranks(),
            self.ui.display_settings().dual_watch_layout,
        );
        let request = self
            .ui
            .press_catalog(key, self.radio.controls, &self.catalog);
        if !scanning && self.ui.scanning() {
            self.origin = Some(self.radio.vfo_a);
        } else if scanning && !self.ui.scanning() {
            if let Some(origin) = self.origin.take()
                && key != Key::Menu
            {
                self.radio.vfo_a.frequency_10hz = origin.frequency_10hz;
                self.radio.vfo_a.name = origin.name;
            }
        }
        if request.is_some()
            || watch
                != (
                    self.ui.watch_ranks(),
                    self.ui.display_settings().dual_watch_layout,
                )
            || self.ui.screen() == clearwave_ui::Screen::Spectrum
        {
            self.watch_side = 0;
        }
        self.apply(request);
        true
    }

    fn tick(&mut self, now: u32) -> bool {
        let mut dirty = self.ui.tick(now);
        // The same transmit rules as the radio; the simulator has no RF.
        let vfo = self.radio.vfo_a;
        let grant = if self.ui.locked() || self.radio.battery_percent == 0 {
            Err(b"Unavailable" as &[u8])
        } else {
            self.ui.tx_check(
                Some(vfo.frequency_10hz),
                vfo.modulation,
                self.radio.controls.narrow,
                clearwave_ui::repeater::TxOptions::DEFAULT,
                false,
                self.radio.battery_percent,
            )
        };
        self.tx = grant;
        let station = grant.ok().map(|g| g.frequency_10hz);
        let old = self.ptt.state();
        let timeout = self.ui.tx_plan().timeout_ms;
        let pressed = self
            .trigger
            .drive(now, self.ui.ptt_mode(), self.held, false, old);
        let state = self.ptt.update(now, pressed, station, timeout);
        dirty |= old != state;
        if matches!(state, clearwave_ui::ptt::State::Active(_)) {
            return dirty;
        }
        if self.ui.screen() == clearwave_ui::Screen::Instrument {
            return self
                .ui
                .fox_sample(90 + u16::from(self.radio.vfo_a.signal_segments) * 12)
                || dirty;
        }
        if self.ui.screen() == clearwave_ui::Screen::Fm {
            if let Some(station) = self.ui.fm_probe() {
                self.ui
                    .fm_sample(matches!(station, 882 | 946 | 1015 | 1060));
                return true;
            }
            return dirty;
        }
        if self.ui.screen() == clearwave_ui::Screen::Spectrum && self.ui.spectrum_probe().is_none()
        {
            return dirty;
        }
        if let Some(freq) = self.ui.spectrum_probe() {
            self.ui.spectrum_sample(if freq == 14_552_500 {
                self.radio.vfo_a.signal_segments
            } else {
                0
            });
            return true;
        }
        // The signal slider sets the strength of the simulated station.
        if !self.ui.scanning()
            && self.ui.display_settings().dual_watch_layout
            && !self.audio_open()
            && now.wrapping_sub(self.watch_since) >= 250
        {
            self.watch_since = now;
            let [c, d] = self
                .ui
                .watch_ranks()
                .map(|rank| rank.map_or(0, |i| self.catalog.rows()[i as usize].frequency_10hz));
            self.watch_side = Ui::next_watch(
                self.watch_side,
                [
                    self.radio.vfo_a.frequency_10hz,
                    self.radio.vfo_b.unwrap().frequency_10hz,
                    c,
                    d,
                ],
            );
            dirty = true;
        }
        let open = self.audio_open();
        if open && (self.ui.scanning() || self.radio.controls.squelch > 0) {
            let v = self.watched();
            self.ui.observe(
                v.frequency_10hz,
                self.catalog
                    .rows()
                    .iter()
                    .find(|c| c.name == v.name)
                    .map(|c| c.id),
                v.signal_segments,
            );
        }
        let scanning = self.ui.scanning();
        let held = self.ui.scan_held();
        let request = self.ui.scan_poll(open, &self.catalog);
        dirty |= held != self.ui.scan_held();
        if scanning && !self.ui.scanning() {
            self.origin = None;
            dirty = true;
        }
        self.apply(request);
        dirty || request.is_some()
    }

    fn apply(&mut self, request: Option<RadioRequest>) {
        let radio = &mut self.radio;
        match request {
            // The sample channels have no repeater settings.
            // The sample channels are fixed: no reverse or channel edits.
            Some(
                RadioRequest::ToggleReverse
                | RadioRequest::SaveChannel { .. }
                | RadioRequest::RenameChannel { .. }
                | RadioRequest::SetScanList(_)
                | RadioRequest::DeleteChannel,
            ) => self.ui.edit_result(false),
            // The simulator has no FM receiver; the screen still works.
            // The simulator has no flash slots: installed apps run on a radio.
            Some(RadioRequest::InstallApp(_) | RadioRequest::RemoveApp(_) | RadioRequest::LaunchApp(_)) => {}
            Some(RadioRequest::FmRadio(_)) => {}
            Some(RadioRequest::SelectBank(bank)) => {
                self.catalog = SampleChannels(bank);
                radio.vfo_a.name = b"";
                if let Some(b) = radio.vfo_b.as_mut() {
                    b.name = b"";
                }
                self.ui.bank_result(true, true);
            }
            Some(RadioRequest::SwitchVfo) => {
                // Keep the editable side in vfo_a internally and restore the display order at render.
                if let Some(other) = &mut radio.vfo_b {
                    core::mem::swap(&mut radio.vfo_a, other);
                    core::mem::swap(&mut radio.controls, &mut self.other);
                    radio.controls.squelch = self.other.squelch;
                    radio.active_b = !radio.active_b;
                    core::mem::swap(&mut radio.vfo_a.receiving, &mut other.receiving);
                    core::mem::swap(&mut radio.vfo_a.signal_segments, &mut other.signal_segments);
                }
            }
            Some(RadioRequest::TuneFrequency { frequency_10hz }) => {
                radio.vfo_a.frequency_10hz = frequency_10hz;
                radio.vfo_a.name = b"";
            }
            Some(RadioRequest::TuneChannel { id }) => {
                if let Some(channel) = self.catalog.rows().iter().find(|channel| channel.id == id) {
                    radio.vfo_a.frequency_10hz = channel.frequency_10hz;
                    radio.vfo_a.name = channel.name;
                }
            }
            Some(RadioRequest::Step { up }) => step(radio, up, self.catalog.rows()),
            Some(RadioRequest::SetSquelch { level }) => radio.controls.squelch = level.min(9),
            Some(RadioRequest::SetStep { step_10hz }) => radio.controls.step_10hz = step_10hz,
            Some(RadioRequest::SetBandwidth { narrow }) => radio.controls.narrow = narrow,
            Some(RadioRequest::SetModulation { modulation }) => {
                radio.controls.modulation = modulation;
                radio.vfo_a.modulation = modulation;
            }
            None => {}
        }
    }

    fn signal(&mut self, segments: u32) {
        self.radio.vfo_a.signal_segments = segments.min(8) as u8;
        self.radio.vfo_a.receiving = segments > 0;
    }

    fn battery(&mut self, percent: u32) {
        self.radio.battery_percent = percent.min(100) as u8;
        // First voltage reaching this charge on the 2200 mAh curve.
        let (mut lo, mut hi) = (630u32, 832u32);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if clearwave_ui::battery_percent(mid, 1) < self.radio.battery_percent {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        self.ui.voltage(lo as u16);
    }

    fn watched(&self) -> Vfo<'static> {
        let mut v = self.radio.vfo_a;
        if self.watch_side == 1 {
            let b = self.radio.vfo_b.unwrap();
            v.frequency_10hz = b.frequency_10hz;
            v.name = b.name;
        } else if self.watch_side >= 2 {
            let ch =
                self.catalog.rows()[self.ui.watch_ranks()[self.watch_side - 2].unwrap() as usize];
            v.frequency_10hz = ch.frequency_10hz;
            v.name = ch.name;
        }
        v
    }

    fn audio_open(&self) -> bool {
        let vfo = self.watched();
        let level = self.radio.controls.squelch;
        // The slider models a single station at Ridge, with 12 raw units per bar.
        (level == 0 && !self.ui.scanning())
            || (vfo.frequency_10hz == 14_552_500 && vfo.signal_segments * 12 >= level.max(1) * 8)
    }

    fn render(&mut self) {
        if self.held || matches!(self.ptt.state(), clearwave_ui::ptt::State::Active(_)) {
            let (power, why) = match self.tx {
                Ok(g) => (g.level.label(), b"" as &[u8]),
                Err(why) => (b"" as &[u8], why),
            };
            self.ui.render_tx(
                &mut self.frame,
                self.ptt.state(),
                self.radio.vfo_a.frequency_10hz,
                power,
                why,
                false,
            );
            return;
        }
        let mut view = self.radio;
        let open = self.audio_open() && self.ui.screen() != clearwave_ui::Screen::Spectrum;
        view.vfo_a.receiving = open && self.watch_side == 0;
        if let Some(b) = &mut view.vfo_b {
            b.receiving = open && self.watch_side == 1;
            b.signal_segments = if b.receiving {
                view.vfo_a.signal_segments
            } else {
                0
            };
        }
        self.ui.watch_signal(
            if open { self.watch_side } else { 0 },
            view.vfo_a.signal_segments,
        );
        if view.vfo_a.frequency_10hz != 14_552_500 {
            view.vfo_a.signal_segments = 0;
        }
        if view.active_b
            && let Some(other) = &mut view.vfo_b
        {
            core::mem::swap(&mut view.vfo_a, other);
        }
        self.ui.render_catalog(&mut self.frame, view, &self.catalog);
    }
}

/// Mirrors the radio: a named channel steps through the saved list, a VFO
/// frequency moves by the step and snaps to it, within the 18-1300 MHz span.
fn step(radio: &mut RadioView<'static>, up: bool, channels: &[Channel<'static>]) {
    let vfo = &mut radio.vfo_a;
    if let Some(index) = channels
        .iter()
        .position(|c| c.name == vfo.name && !vfo.name.is_empty())
    {
        let next = if up {
            (index + 1) % channels.len()
        } else {
            (index + channels.len() - 1) % channels.len()
        };
        vfo.frequency_10hz = channels[next].frequency_10hz;
        vfo.name = channels[next].name;
        return;
    }
    let step = radio.controls.step_10hz.max(1);
    let snapped = vfo.frequency_10hz / step * step;
    let next = if up {
        snapped + step
    } else if snapped == vfo.frequency_10hz {
        snapped.saturating_sub(step)
    } else {
        snapped
    };
    if (1_800_000..=130_000_000).contains(&next) {
        vfo.frequency_10hz = next;
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use core::cell::UnsafeCell;

    use super::Simulator;

    #[cfg(target_feature = "atomics")]
    compile_error!("The simulator requires single-threaded WebAssembly memory");

    struct Instance(UnsafeCell<Simulator>);

    // SAFETY: this module uses unshared Wasm memory, and exports never call or
    // import a host callback. JS calls one export at a time. No Rust borrow is
    // held when the host reads the framebuffer pointer.
    unsafe impl Sync for Instance {}

    static SIM: Instance = Instance(UnsafeCell::new(Simulator::new()));

    use clearwave_ui::preferences::{Page, Pages, Save};
    struct Local([Page; 2]);
    impl Pages for Local {
        fn read(&self, i: usize) -> Page {
            self.0[i]
        }
        fn replace(&mut self, i: usize, page: &Page) -> bool {
            self.0[i] = *page;
            true
        }
    }
    struct Buffer(UnsafeCell<Local>);
    // SAFETY: single-threaded module. JS copies only between export calls.
    unsafe impl Sync for Buffer {}
    static BUFFER: Buffer = Buffer(UnsafeCell::new(Local([[255; 256]; 2])));
    #[unsafe(no_mangle)]
    pub extern "C" fn cw_pages() -> *mut u8 {
        // SAFETY: no borrow is retained by the host across another export.
        unsafe { (*BUFFER.0.get()).0.as_mut_ptr().cast() }
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn cw_save() -> i32 {
        // SAFETY: disjoint static allocations in single-threaded Wasm.
        let (sim, pages) = unsafe { (&*SIM.0.get(), &mut *BUFFER.0.get()) };
        match sim
            .ui
            .save_preferences(pages, &sim.catalog, sim.radio.controls.squelch)
        {
            Save::Failed => -1,
            Save::Unchanged => 0,
            Save::Saved(i) => 1 + i as i32,
        }
    }
    #[unsafe(no_mangle)]
    pub extern "C" fn cw_load() -> bool {
        // SAFETY: reset precedes this call. No host callbacks while borrowed.
        let (sim, pages) = unsafe { (&mut *SIM.0.get(), &*BUFFER.0.get()) };
        if let Some(level) = sim.ui.restore_preferences(pages, &sim.catalog) {
            sim.radio.controls.squelch = level;
            true
        } else {
            false
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_ptt(pressed: bool, now: u32) {
        // SAFETY: synchronous, single-threaded export with no callback.
        let sim = unsafe { &mut *SIM.0.get() };
        sim.held = pressed;
        sim.tick(now);
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_reset() {
        // SAFETY: the single-threaded Wasm export has exclusive access.
        unsafe { *SIM.0.get() = Simulator::new() };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_hint() -> u32 {
        use clearwave_ui::Screen::*;
        // SAFETY: single-threaded Wasm export with no concurrent mutations.
        let ui = unsafe { &(*SIM.0.get()).ui };
        // SAFETY: shared access during this synchronous export.
        if unsafe { (*SIM.0.get()).held } {
            return 120;
        }
        if ui.locked() {
            return if ui.unlock_pending() { 80 } else { 70 };
        }
        if ui.key_settings() {
            return 63;
        }
        (match ui.screen() {
            Radio => 0,
            Channels => 1,
            Controls => 2,
            Settings => 3,
            Scan => 4,
            Apps => 5,
            Launcher => 6,
            Banks => 91,
            Power => 103,
            Transmit => 104,
            Sound => 105,
            Edit => 106,
            Fm => 107,
            Install => 109,
            Instrument => 125,
            Cable => 135,
            Lab => 145,
            About => 108,
            Range => 7,
            Scanning => 8,
            App => 9,
            Spectrum => 45,
            Heard => 55,
        }) + if ui.editing_value() {
            10
        } else if ui.entering_digits() {
            20
        } else if ui.showing_recent() {
            30
        } else {
            0
        }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_tick(now: u32) -> u32 {
        // SAFETY: single-threaded Wasm export with exclusive access.
        u32::from(unsafe { (&mut *SIM.0.get()).tick(now) })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_key(code: u32) -> u32 {
        // SAFETY: the single-threaded Wasm export has exclusive access.
        u32::from(unsafe { (&mut *SIM.0.get()).key(code) })
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_signal(segments: u32) {
        // SAFETY: the single-threaded Wasm export has exclusive access.
        unsafe { (&mut *SIM.0.get()).signal(segments) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_battery(percent: u32) {
        // SAFETY: the single-threaded Wasm export has exclusive access.
        unsafe { (&mut *SIM.0.get()).battery(percent) };
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cw_frame() -> *const u8 {
        // SAFETY: the single-threaded Wasm export has exclusive access.
        let sim = unsafe { &mut *SIM.0.get() };
        sim.render();
        sim.frame.pages().as_ptr()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_only_visits_selected_channels_and_follows_active_side() {
        let mut sim = Simulator::new();
        for code in [12, 14, 10] {
            sim.key(code);
        }
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
        for code in [16, 16, 12, 12, 11, 14, 14, 10] {
            sim.key(code);
        }
        assert_eq!(sim.radio.vfo_a.name, b"RIDGE");
        for code in [14, 14, 10] {
            sim.key(code);
        }
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
        for code in [1, 4, 5, 5, 0, 0, 10, 14, 14, 10] {
            sim.key(code);
        }
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
    }

    #[test]
    fn scan_leaves_monitor_and_restores_it_on_cancel() {
        let mut sim = Simulator::new();
        sim.signal(0);
        for code in [15, 0, 15] {
            sim.key(code);
        }
        assert!(sim.audio_open());
        sim.key(16);
        sim.key(16);
        assert!(!sim.audio_open());
        assert!(sim.tick(151));
        sim.key(11);
        assert!(sim.audio_open());
        assert_eq!(sim.radio.controls.squelch, 0);
    }

    #[test]
    fn simulated_tuning_and_inputs_change_the_frame() {
        let mut sim = Simulator::new();
        sim.render();
        let initial = *sim.frame.pages();
        for code in [4, 3, 3, 9, 2, 0, 10] {
            assert!(sim.key(code));
        }
        assert_eq!(sim.radio.vfo_a.frequency_10hz, 43_392_000);
        assert!(sim.radio.vfo_a.name.is_empty());
        sim.signal(0);
        sim.battery(150);
        sim.render();
        assert_eq!(sim.radio.battery_percent, 100);
        assert!(!sim.radio.vfo_a.receiving);
        assert_ne!(*sim.frame.pages(), initial);
        assert!(!sim.key(255));
    }

    #[test]
    fn arrows_step_channels_and_frequencies_and_controls_apply() {
        let mut sim = Simulator::new();
        sim.key(12); // Up on a named channel moves to the next saved channel.
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
        sim.key(13);
        sim.key(13);
        assert_eq!(sim.radio.vfo_a.name, b"NORTH");
        for code in [1, 4, 5, 5, 2, 0, 10, 12] {
            sim.key(code);
        }
        assert_eq!(sim.radio.vfo_a.frequency_10hz, 14_552_500);
        // Launcher -> Controls -> step row -> next step (15 kHz) -> back -> step down.
        for code in [10, 2, 13, 10, 12, 10, 11, 11, 13] {
            sim.key(code);
        }
        assert_eq!(sim.radio.controls.step_10hz, 1500);
        assert_eq!(sim.radio.vfo_a.frequency_10hz, 14_551_500);
    }

    #[test]
    fn scan_can_return_or_keep_and_vfos_are_independent() {
        let mut sim = Simulator::new();
        sim.signal(0);
        for key in [10, 4, 10] {
            sim.key(key);
        }
        assert!(sim.tick(150));
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
        sim.key(11);
        assert_eq!(sim.radio.vfo_a.name, b"RIDGE");
        for key in [16, 10, 12, 10] {
            sim.key(key);
        }
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
        for key in [10, 0, 12] {
            sim.key(key);
        }
        assert_eq!(sim.radio.vfo_a.name, b"RIVER");
        for key in [10, 0] {
            sim.key(key);
        }
        assert_eq!(sim.radio.vfo_a.name, b"LOOKOUT");
    }
}

#[test]
fn full_watch_holds_favorite_without_replacing_either_vfo() {
    let mut sim = Simulator::new();
    // Settings, Watch editor: Up to Dual, Up to Full, M applies.
    for key in [14, 16, 13, 13, 16, 10, 10, 3, 10, 12, 12, 10, 15] {
        sim.key(key);
    }
    assert_eq!(sim.ui.watch_ranks(), [Some(0), Some(2)]);
    sim.tick(251);
    assert_eq!(sim.watch_side, 1);
    sim.tick(502);
    sim.tick(805);
    assert_eq!(sim.watch_side, 2);
    assert!(sim.audio_open());
    sim.render();
    sim.signal(0);
    sim.tick(1111);
    assert_eq!(sim.watch_side, 0); // D duplicates A
    assert_eq!(sim.radio.vfo_a.name, b"RIVER");
    assert_eq!(sim.radio.vfo_b.unwrap().name, b"LOOKOUT");
    // Watch editor: Up from Full wraps to Single.
    for key in [10, 3, 10, 12, 10, 15] {
        sim.key(key);
    }
    assert!(!sim.ui.display_settings().dual_watch_layout);
}

#[test]
fn four_distinct_watch_sources_wrap_and_skip_empty_pins() {
    for i in 0..4 {
        assert_eq!(Ui::next_watch(i, [1, 2, 3, 4]), (i + 1) % 4);
    }
    assert_eq!(Ui::next_watch(1, [1, 2, 2, 3]), 3);
    assert_eq!(Ui::next_watch(1, [1, 2, 0, 0]), 0);
}

#[test]
fn bank_preview_keeps_tuning_and_applies_only_on_confirmation() {
    let mut sim = Simulator::new();
    for k in [14, 16, 11, 10, 6, 5, 10] {
        sim.key(k);
    }
    assert_eq!(sim.ui.screen(), clearwave_ui::Screen::Banks);
    assert_eq!(sim.catalog.active_bank(), 0);
    for k in [2, 11, 11] {
        sim.key(k);
    }
    assert_eq!(sim.catalog.active_bank(), 0);
    for k in [10, 6, 2, 10] {
        sim.key(k);
    }
    assert_eq!(sim.catalog.active_bank(), 1);
    assert_eq!(sim.radio.vfo_a.frequency_10hz, 14_552_500);
    assert_eq!(sim.radio.vfo_b.unwrap().frequency_10hz, 43_392_000);
    assert!(sim.radio.vfo_b.unwrap().name.is_empty());
    sim.key(10);
    assert_eq!(sim.radio.vfo_a.name, b"RIVER");
    sim.key(12);
    assert_eq!(sim.radio.vfo_a.name, b"NORTH");
    sim.key(12);
    assert_eq!(sim.radio.vfo_a.name, b"RIVER");
}

#[test]
fn virtual_ptt_follows_the_radio_transmit_rules() {
    use clearwave_ui::ptt::State;
    let mut sim = Simulator::new();
    sim.tick(0);
    // Receive only, the default: PTT is refused with a reason.
    sim.held = true;
    sim.tick(10);
    assert_eq!(sim.ptt.state(), State::Blocked);
    assert_eq!(sim.tx, Err(&b"Choose a band: M 8"[..]));
    sim.held = false;
    sim.tick(20);
    // M 8, Band row, M opens the editor, Up to Wide 137-600, M applies, EXIT.
    for code in [10, 8, 1, 10, 12, 10, 11] {
        sim.key(code);
    }
    sim.held = true;
    sim.tick(30);
    assert_eq!(sim.ptt.state(), State::Active(0));
    assert!(!sim.key(12));
    // The one-minute default limit, then release before it can key again.
    sim.tick(60_030);
    assert_eq!(sim.ptt.state(), State::TimedOut);
    sim.held = false;
    sim.tick(60_031);
    assert_eq!(sim.ptt.state(), State::Idle);
    assert!(sim.audio_open());
    sim.key(10);
    sim.held = true;
    sim.tick(60_100);
    assert_eq!(sim.ptt.state(), State::Blocked);
}
