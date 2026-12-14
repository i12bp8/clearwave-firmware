// SPDX-License-Identifier: Apache-2.0
//! ClearWave native firmware for the PY32F071 UV-K5 V3 family.
//!
//! Startup, storage, receiver and optional transmitter share the keypad UI.
//! The default image is receive-only. See HARDWARE_SAFETY.md for write bounds.
#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
mod bk1080;
#[cfg(target_os = "none")]
mod board;
#[cfg(target_os = "none")]
mod flash;
#[cfg(target_os = "none")]
mod installed;
#[cfg(any(target_os = "none", test))]
mod keypad;
#[cfg(target_os = "none")]
mod lcd;
#[cfg(target_os = "none")]
mod logo;
#[cfg(target_os = "none")]
mod receive;
#[cfg(target_os = "none")]
mod regs;
#[cfg(target_os = "none")]
mod rt;
#[cfg(all(target_os = "none", feature = "transmit"))]
mod transmit;
#[cfg(target_os = "none")]
mod uart;

/// The host build is a stub so `cargo test --workspace` keeps working; the
/// firmware only builds for `thumbv6m-none-eabi`.
#[cfg(not(target_os = "none"))]
fn main() {}

#[cfg(target_os = "none")]
mod app {
    use clearwave_storage::{Problem, Record, Squelch, Storage, battery_percent};
    use clearwave_ui::{
        ChannelCatalog, DisplaySettings, Framebuffer, Key, Modulation, RadioControls, RadioRequest,
        RadioView, Screen, Ui, Vfo,
    };

    use crate::board;
    use crate::flash::{Journal, SpiFlash};
    use crate::keypad::{self, Button};
    use crate::lcd;
    use crate::receive::{self, Receiver};
    use clearwave_ui::preferences::Save;
    use clearwave_ui::repeater::Repeater;

    const BATTERY_MS: u32 = 2_000;
    /// Settings reach flash this long after the last key press, like Fusion.
    const SAVE_IDLE_MS: u32 = 2_000;
    /// How long CHIRP's first block waits for the owner. CHIRP gives up at 6 s.
    const CHIRP_WAIT_MS: u32 = 5_500;
    /// A finished import restarts this long after the last block unless CHIRP
    /// asks sooner. Settings are saved before.
    const RESTART_MS: u32 = 3_000;

    /// One CHIRP block, in order from zero. After the last block the settings
    /// ClearWave uses are applied from the written block and saved, and the
    /// radio restarts so every part of the radio reads the new memory.
    #[allow(clippy::too_many_arguments)]
    #[inline(never)]
    fn import_block(
        storage: &mut Storage<SpiFlash>,
        port: &mut crate::uart::Uart,
        ui: &mut Ui,
        squelch: &mut u8,
        journal: &mut Option<Journal>,
        offset: u16,
        data: &[u8],
        next_block: &mut u16,
        import_started: &mut bool,
        uploading: &mut bool,
        restart_at: &mut Option<u32>,
        now: u32,
    ) {
        use clearwave_ui::chirp::{SETTINGS, SETTINGS_END, SETTINGS_LEN};
        use clearwave_ui::serial::{MAX_READ, encode};
        let mut ok = offset == *next_block && storage.import_block(offset, data);
        let done = ok && offset + data.len() as u16 == SETTINGS_END;
        *import_started = true;
        if done {
            // The final ACK tells CHIRP it can reset the radio. Do not send
            // it until the journal has verified the settings used at boot.
            let mut block = [0u8; SETTINGS_LEN];
            ok = if let Some(pages) = journal
                && storage.read_logical(SETTINGS, &mut block)
            {
                *squelch = ui.chirp_apply(&block, *squelch).squelch;
                ui.save_preferences(pages, &*storage, *squelch) != Save::Failed
            } else {
                false
            };
            if ok {
                *restart_at = Some(now.wrapping_add(RESTART_MS));
            }
        }
        if ok {
            *next_block = offset + data.len() as u16;
            let mut out = [0u8; MAX_READ + 16];
            let [lo, hi] = offset.to_le_bytes();
            let n = encode(0x051e, &[lo, hi, 0, 0], &mut out);
            port.send(&out[..n]);
        }
        ui.cable_result(ok, done);
        *uploading = ok && !done;
    }

    /// Exposed for the emulator: completed and failed settings saves.
    #[unsafe(no_mangle)]
    pub static mut CW_SAVES: u8 = 0;
    #[unsafe(no_mangle)]
    pub static mut CW_SAVE_FAILURES: u8 = 0;
    /// The channel list when storage could not be read.
    struct NoChannels;

    impl ChannelCatalog for NoChannels {
        fn count(&self) -> usize {
            0
        }

        fn get(&self, _: usize) -> Option<clearwave_ui::ChannelRow> {
            None
        }
    }
    const LOW: u32 = 1_800_000;
    const HIGH: u32 = 130_000_000;

    /// Exposed for the emulator: the frame the firmware last drew.
    #[unsafe(no_mangle)]
    pub static mut CW_FRAME: Framebuffer = Framebuffer::new();

    /// Exposed for the emulator: 0 = storage read, 1 = flash did not answer,
    /// 2 = damaged Multiboot state (nothing guessed), 3 = no flash chip.
    #[unsafe(no_mangle)]
    pub static mut CW_STORAGE_STATUS: u8 = 0;

    /// Everything one key-up needs, after every interlock has passed.
    #[cfg(feature = "transmit")]
    #[derive(Clone, Copy)]
    struct TxGrant {
        frequency_10hz: u32,
        narrow: bool,
        bias: u8,
        code: clearwave_ui::repeater::Code,
        power: &'static [u8],
    }

    #[derive(Clone, Copy)]
    struct VfoSide {
        frequency_10hz: u32,
        channel: Option<u16>,
        name: [u8; 12],
        modulation: Modulation,
        narrow: bool,
        step_10hz: u32,
        repeater: Repeater,
        tx: clearwave_ui::repeater::TxOptions,
    }

    impl VfoSide {
        fn from_record(record: Record, channel: Option<u16>, name: [u8; 12]) -> Self {
            Self {
                frequency_10hz: record.frequency_10hz,
                channel,
                name,
                modulation: record.modulation,
                narrow: record.narrow,
                step_10hz: record.step_10hz,
                repeater: record.repeater,
                tx: record.tx,
            }
        }

        fn fallback(frequency_10hz: u32) -> Self {
            Self {
                frequency_10hz,
                channel: None,
                name: [0; 12],
                modulation: Modulation::Fm,
                narrow: false,
                step_10hz: 1250,
                repeater: Repeater::NONE,
                tx: clearwave_ui::repeater::TxOptions::DEFAULT,
            }
        }

        fn name(&self) -> &[u8] {
            let end = self.name.iter().position(|&b| b == 0).unwrap_or(12);
            &self.name[..end]
        }
    }

    struct Radio {
        vfo: [VfoSide; 4],
        active: usize,
        squelch: u8,
        thresholds: Squelch,
        battery: u8,
        voltage: u16,
        display: (u8, bool),
        battery_calibration: u16,
        battery_type: u8,
        watch: bool,
        timers: Option<(u8, u8, u8)>,
        storage: Option<Storage<SpiFlash>>,
    }

    impl Radio {
        /// App mode loads through a separate frame that is gone before the app starts.
        #[inline(never)]
        fn load_outlined() -> Self {
            Self::load()
        }

        /// Inlined into `run`, as when it was its only caller: an outlined
        /// call would stack this 1.9 KiB frame under `run`'s at boot.
        #[inline(always)]
        fn load() -> Self {
            let opened = SpiFlash::open()
                .ok_or(None)
                .and_then(|flash| Storage::open(flash).map_err(Some));
            let status = match &opened {
                Ok(_) => 0,
                Err(Some(Problem::Io)) => 1,
                Err(Some(Problem::Corrupt)) => 2,
                Err(None) => 3,
            };
            // SAFETY: written once during start-up from the single main loop.
            unsafe { CW_STORAGE_STATUS = status };

            let mut radio = Radio {
                vfo: [
                    VfoSide::fallback(14_550_000),
                    VfoSide::fallback(43_350_000),
                    VfoSide::fallback(0),
                    VfoSide::fallback(0),
                ],
                active: 0,
                squelch: 3,
                thresholds: Squelch::OPEN,
                battery: 0,
                voltage: 0,
                display: (0, false),
                battery_calibration: 2000,
                battery_type: 1,
                watch: false,
                timers: None,
                storage: None,
            };
            match opened {
                Ok(mut storage) => {
                    // Finish a channel edit a power cut interrupted.
                    let _ = storage.recover();
                    let settings = storage.settings();
                    for (index, side) in radio.vfo[..2].iter_mut().enumerate() {
                        if let Some(state) = storage.vfo(index, &settings)
                            && (LOW..=HIGH).contains(&state.record.frequency_10hz)
                        {
                            *side = VfoSide::from_record(state.record, state.channel, state.name);
                        }
                    }
                    radio.watch = settings.dual_watch != 0;
                    radio.timers =
                        Some((settings.backlight, settings.auto_lock, settings.scan_resume));
                    radio.active = usize::from(settings.active_vfo);
                    radio.squelch = settings.squelch;
                    radio.display = (settings.battery_mode, settings.light_on_receive);
                    radio.battery_type = settings.battery_type;
                    radio.battery_calibration = storage.battery_calibration();
                    radio.storage = Some(storage);
                }
                Err(_) => {
                    // Say so on screen instead of guessing at the radio's settings.
                    radio.vfo[0].name[..10].copy_from_slice(b"NO STORAGE");
                }
            }
            radio.read_battery();
            radio
        }

        fn read_battery(&mut self) -> bool {
            let raw = board::battery_raw();
            if raw == 0 {
                return false;
            }
            let volts = board::battery_10mv(raw, self.battery_calibration);
            let changed = self.voltage != volts as u16;
            self.voltage = volts as u16;
            self.battery = battery_percent(volts, self.battery_type);
            changed
        }

        fn controls(&self) -> RadioControls {
            let side = &self.vfo[self.active];
            RadioControls {
                squelch: self.squelch,
                step_10hz: side.step_10hz,
                narrow: side.narrow,
                modulation: side.modulation,
            }
        }

        fn catalog(&self) -> &dyn ChannelCatalog {
            match &self.storage {
                Some(storage) => storage,
                None => &NoChannels,
            }
        }

        fn tune(&self, index: usize, now: u32) -> Receiver {
            let side = &self.vfo[index];
            let link = side.repeater.link(side.frequency_10hz);
            Receiver::tune(
                index,
                link.listen_10hz,
                side.modulation,
                side.narrow,
                link.listen_code,
                self.thresholds.at(link.listen_10hz),
                now,
            )
        }

        fn load_squelch(&mut self, scanning: bool) {
            if let Some(storage) = &self.storage {
                // A scan started in monitor mode must still detect a carrier.
                self.thresholds = storage.squelch(self.squelch.max(u8::from(scanning)));
            }
        }

        fn view(&self, rx: Option<&Receiver>) -> RadioView<'_> {
            fn vfo<'a>(side: &'a VfoSide, rx: Option<&Receiver>) -> Vfo<'a> {
                Vfo {
                    repeater: side.repeater,
                    // Reverse shows the frequency actually being heard.
                    frequency_10hz: side.repeater.link(side.frequency_10hz).listen_10hz,
                    name: side.name(),
                    modulation: side.modulation,
                    receiving: rx.is_some_and(|r| r.open),
                    signal_segments: rx.map_or(0, |r| r.bars),
                }
            }
            RadioView {
                vfo_a: vfo(&self.vfo[0], rx.filter(|r| r.side == 0)),
                vfo_b: Some(vfo(&self.vfo[1], rx.filter(|r| r.side == 1))),
                active_b: self.active == 1,
                battery_percent: self.battery,
                controls: self.controls(),
            }
        }

        /// Everything the transmitter needs, or the reason it may not key up.
        #[cfg(feature = "transmit")]
        #[cfg_attr(target_os = "none", inline(never))]
        fn tx_grant(&self, ui: &Ui, busy: bool) -> Result<TxGrant, &'static [u8]> {
            use clearwave_ui::txpower::{Band, bias};
            let side = &self.vfo[self.active];
            let link = side.repeater.link(side.frequency_10hz);
            let ok = ui.tx_check(
                link.transmit_10hz,
                side.modulation,
                side.narrow,
                side.tx,
                busy,
                self.battery,
            )?;
            let freq = ok.frequency_10hz;
            let cal = Band::of(freq)
                .and_then(|band| self.storage.as_ref()?.tx_calibration(band))
                .ok_or(b"No power calibration" as &[u8])?;
            let pa = bias(ok.level, &cal, freq).ok_or(b"No power calibration" as &[u8])?;
            Ok(TxGrant {
                frequency_10hz: freq,
                narrow: ok.narrow,
                bias: pa,
                code: link.transmit_code,
                power: ok.level.label(),
            })
        }

        /// The channel the active side is on, for the Edit channel page.
        fn edit_target(&self) -> Option<clearwave_ui::EditTarget> {
            let id = self.vfo[self.active].channel?;
            let storage = self.storage.as_ref()?;
            let full = storage.name(id);
            let mut name = [0u8; clearwave_ui::NAME_MAX];
            let len = full
                .iter()
                .take(clearwave_ui::NAME_MAX)
                .position(|&b| b == 0 || b == 0xFF)
                .unwrap_or(clearwave_ui::NAME_MAX);
            name[..len].copy_from_slice(&full[..len]);
            Some(clearwave_ui::EditTarget {
                id,
                list: storage.scan_list(id),
                name,
                len,
            })
        }

        /// Carry out a channel edit. `None` for requests that are not edits.
        fn edit_channel(&mut self, request: RadioRequest) -> Option<bool> {
            use clearwave_storage::{ChannelEdit, STEPS_10HZ, channel_record};
            let storage = self.storage.as_mut()?;
            let side = &mut self.vfo[self.active];
            let channel = side.channel;
            Some(match request {
                RadioRequest::SaveChannel { name, len } => {
                    let Some(id) = storage.free_channel() else {
                        return Some(false);
                    };
                    let step = STEPS_10HZ
                        .iter()
                        .position(|&s| s == side.step_10hz)
                        .unwrap_or(13);
                    let record = channel_record(
                        side.frequency_10hz,
                        side.modulation,
                        side.narrow,
                        step as u8,
                        side.repeater,
                        side.tx,
                    );
                    let ok = storage.edit(
                        id,
                        ChannelEdit::Save {
                            record,
                            name: &name[..len],
                            list: 25,
                        },
                    );
                    if ok {
                        side.channel = Some(id);
                        side.name = storage.name(id);
                    }
                    ok
                }
                RadioRequest::RenameChannel { name, len } => {
                    let Some(id) = channel else {
                        return Some(false);
                    };
                    let ok = storage.edit(id, ChannelEdit::Rename(&name[..len]));
                    side.name = storage.name(id);
                    ok
                }
                RadioRequest::SetScanList(list) => {
                    let Some(id) = channel else {
                        return Some(false);
                    };
                    storage.edit(id, ChannelEdit::ScanList(list))
                }
                RadioRequest::DeleteChannel => {
                    let Some(id) = channel else {
                        return Some(false);
                    };
                    let ok = storage.edit(id, ChannelEdit::Delete);
                    if ok {
                        // Stay on the frequency as a typed one.
                        side.channel = None;
                        side.name = [0; 12];
                    }
                    ok
                }
                _ => return None,
            })
        }

        /// Load the Full Watch priority memories into the third and fourth sides.
        fn load_watch(&mut self, ranks: [Option<u16>; 2]) {
            for (i, rank) in ranks.into_iter().enumerate() {
                let side = rank.and_then(|rank| {
                    let id = self.catalog().get(rank as usize)?.id;
                    let storage = self.storage.as_ref()?;
                    let record = storage.channel(id)?;
                    (LOW..=HIGH)
                        .contains(&record.frequency_10hz)
                        .then(|| VfoSide::from_record(record, Some(id), storage.name(id)))
                });
                self.vfo[i + 2] = side.unwrap_or_else(|| VfoSide::fallback(0));
            }
        }

        fn tune_channel(&mut self, id: u16) {
            if let Some(storage) = &self.storage
                && let Some(record) = storage.channel(id)
                && (LOW..=HIGH).contains(&record.frequency_10hz)
            {
                self.vfo[self.active] = VfoSide::from_record(record, Some(id), storage.name(id));
            }
        }

        fn apply(&mut self, request: RadioRequest, origin: Option<VfoSide>) {
            match request {
                RadioRequest::SelectBank(_) => {} // handled before tuning
                RadioRequest::SwitchVfo => self.active = 1 - self.active,
                RadioRequest::TuneFrequency { frequency_10hz } => {
                    if (LOW..=HIGH).contains(&frequency_10hz) {
                        // A priority memory can use a different mode, filter and step.
                        if let Some(saved) = origin {
                            self.vfo[self.active] = saved;
                        }
                        let side = &mut self.vfo[self.active];
                        side.frequency_10hz = frequency_10hz;
                        // A channel's repeater settings do not follow a typed frequency.
                        if side.channel.is_some() {
                            side.repeater = Repeater::NONE;
                            side.tx = clearwave_ui::repeater::TxOptions::DEFAULT;
                        }
                        side.channel = None;
                        side.name = [0; 12];
                    }
                }
                RadioRequest::TuneChannel { id } => self.tune_channel(id),
                RadioRequest::Step { up } => {
                    if let Some(channel) = self.vfo[self.active].channel {
                        if let Some(next) =
                            self.storage.as_ref().and_then(|s| s.neighbour(channel, up))
                        {
                            self.tune_channel(next);
                        }
                        return;
                    }
                    let side = &mut self.vfo[self.active];
                    let step = side.step_10hz.max(1);
                    let snapped = side.frequency_10hz / step * step;
                    let next = if up {
                        snapped + step
                    } else if snapped == side.frequency_10hz {
                        snapped.saturating_sub(step)
                    } else {
                        snapped
                    };
                    if (LOW..=HIGH).contains(&next) {
                        side.frequency_10hz = next;
                    }
                }
                RadioRequest::SetSquelch { level } => self.squelch = level.min(9),
                RadioRequest::SetStep { step_10hz } => self.vfo[self.active].step_10hz = step_10hz,
                RadioRequest::SetBandwidth { narrow } => self.vfo[self.active].narrow = narrow,
                RadioRequest::SetModulation { modulation } => {
                    self.vfo[self.active].modulation = modulation
                }
                RadioRequest::ToggleReverse => {
                    let r = &mut self.vfo[self.active].repeater;
                    if r.shift != clearwave_ui::repeater::Shift::Off {
                        r.reverse = !r.reverse;
                    }
                }
                // Channel edits and FM radio are handled in the main loop.
                RadioRequest::SaveChannel { .. }
                | RadioRequest::RenameChannel { .. }
                | RadioRequest::SetScanList(_)
                | RadioRequest::DeleteChannel
                | RadioRequest::InstallApp(_)
                | RadioRequest::LaunchApp(_) => {}
            }
        }
    }

    /// The cable checker's key code: the remote-key numbering plus PTT.
    fn key_code(button: Option<Button>) -> u8 {
        use clearwave_ui::serial::{KEY_NONE, KEY_PTT};
        match button {
            None => KEY_NONE,
            Some(Button::Menu) => 0,
            Some(Button::Exit) => 1,
            Some(Button::Up) => 2,
            Some(Button::Down) => 3,
            Some(Button::Digit(d)) => 4 + d,
            Some(Button::Star) => 14,
            Some(Button::Side1) => 15,
            Some(Button::F) => 16,
            Some(Button::Side2) => 17,
            Some(Button::Ptt) => KEY_PTT,
        }
    }

    fn to_key(button: Button) -> Option<Key> {
        Some(match button {
            Button::Menu => Key::Menu,
            Button::Up => Key::Up,
            Button::Down => Key::Down,
            Button::Exit => Key::Exit,
            Button::Digit(d) => Key::Digit(d),
            // The interface ignores PTT. The transmit build handles it in run().
            Button::Ptt => Key::Ptt,
            Button::Star => Key::Star,
            Button::Side1 => Key::Scan,
            Button::F => Key::Function,
            Button::Side2 => Key::LowerSide,
        })
    }

    /// App mode: a lean boot that restores the owner's settings and runs one
    /// big app. Kept out of `run` so the app starts at the shallowest stack:
    /// `run` reserves its whole frame, main loop included, on entry.
    #[inline(never)]
    pub fn app_mode(slot: u8, frequency: u32) -> ! {
        board::init();
        lcd::init();
        let mut display = lcd::Display::blank();
        board::backlight(true);
        let mut radio = Radio::load_outlined();
        let set_up = crate::flash::SpiFlash::open()
            .is_none_or(|mut f| clearwave_storage::setup::is_set_up(&mut f) != Some(false));
        let mut ui = Ui::new(DisplaySettings { dual_watch_layout: radio.watch, inverted: false });
        ui.power_defaults(radio.display.0, radio.display.1, radio.battery_type);
        ui.set_transmit_build(cfg!(feature = "transmit"));
        ui.voltage(radio.voltage);
        if let Some((light, lock, resume)) = radio.timers {
            ui.load_timers(light, lock, resume);
        }
        let journal = radio.storage.as_ref().filter(|_| set_up).map(|_| Journal::new());
        if let Some(pages) = &journal {
            let _ = ui.restore_preferences(pages, radio.catalog());
        }
        if set_up && let Some(storage) = radio.storage.as_mut() {
            receive::init();
            receive::configure(ui.sound());
            // SAFETY: the single main thread owns the frame.
            let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
            let battery = (radio.battery_calibration, radio.battery_type, u32::from(radio.voltage));
            if !crate::installed::run_big(storage, slot, frame, &mut display, frequency, &mut ui, battery) {
                ui.render_message(frame, b"App", b"Damaged");
                display.present(frame.pages());
                board::delay_ms(1200);
            }
        }
        crate::installed::leave_app_mode()
    }

    pub fn run(returning: bool) -> ! {
        board::init();
        lcd::init();
        // A restart out of app mode skips the logo.
        let mut display = lcd::Display::start(!returning);
        board::backlight(true);
        let boot_at = board::millis();
        let mut radio = Radio::load();
        // First start after an install: a radio without ClearWave's setup
        // record offers the clean setup and writes nothing until it is done.
        let set_up = crate::flash::SpiFlash::open()
            .is_none_or(|mut f| clearwave_storage::setup::is_set_up(&mut f) != Some(false));

        let mut ui = Ui::new(DisplaySettings {
            dual_watch_layout: radio.watch,
            inverted: false,
        });
        ui.power_defaults(radio.display.0, radio.display.1, radio.battery_type);
        ui.set_transmit_build(cfg!(feature = "transmit"));
        ui.voltage(radio.voltage);
        if let Some((light, lock, resume)) = radio.timers {
            ui.load_timers(light, lock, resume);
        }
        // ClearWave's own saved settings override the Fusion bank's values.
        // Without readable storage there is nothing to restore or save to.
        let mut journal = radio.storage.as_ref().filter(|_| set_up).map(|_| Journal::new());
        if let Some(pages) = &journal
            && let Some(level) = ui.restore_preferences(pages, radio.catalog())
        {
            radio.squelch = level.min(9);
            radio.load_watch(ui.watch_ranks());
        }

        // Save once input has been idle for SAVE_IDLE_MS. A failure disables
        // saving for this session: a write is never retried.
        let mut save_due = false;
        let mut history_changed = false;
        let mut saved_at = board::millis();
        let mut mirror = clearwave_ui::serial::Mirror::new();
        let mut art_crc = 0u32;
        let mut art_page = 0u8;
        let mut uploading = false;
        let mut import_started = false;
        // CHIRP identified itself and may ask the owner to allow an upload.
        let mut chirp_ok = false;
        // CHIRP's first block, held unanswered while the owner decides.
        let mut chirp_first: Option<(u8, [u8; clearwave_ui::serial::MAX_READ], u32)> = None;
        // A finished import restarts the radio on CHIRP's reset or shortly after.
        let mut restart_at: Option<u32> = None;
        let boot_bank = radio.catalog().active_bank();
        let mut next_block = 0u16;
        let mut serial = radio.storage.as_ref().map(|_| crate::uart::Uart::open());
        // A faster line Lab asked for, and the last time a valid frame arrived.
        // Three silent seconds return the radio to 38400 for every other tool.
        let mut link_speed = 0u8;
        let mut link_seen = 0u32;
        let mut decoder = clearwave_ui::serial::Decoder::new();
        let mut session: Option<u32> = None;
        // An app install offered by a linked Lab; nothing is written before
        // the owner approves it on the keypad.
        let mut capacity = 0;
        let mut install: Option<crate::installed::Install> = None;
        if let Some(storage) = radio.storage.as_mut().filter(|_| set_up) {
            capacity = ui.refresh_installed(|apps| crate::installed::scan(storage, apps));
        }
        #[cfg(feature = "transmit")]
        let mut ptt = clearwave_ui::ptt::Ptt::new();
        #[cfg(feature = "transmit")]
        let mut trigger = clearwave_ui::ptt::Trigger::new();
        #[cfg(feature = "transmit")]
        let mut tx_input = clearwave_ui::ptt::TxInput::default();
        #[cfg(feature = "transmit")]
        let thresholds = radio.storage.as_ref().and_then(|s| s.vox_thresholds());
        #[cfg(feature = "transmit")]
        ui.set_vox_available(thresholds.is_some());
        #[cfg(feature = "transmit")]
        let (mut armed, mut voice, mut armed_at, mut polled) = (false, false, 0u32, 0u32);
        #[cfg(feature = "transmit")]
        let mut pair = None;
        #[cfg(feature = "transmit")]
        let mut tx_view: Option<(u32, &'static [u8], &'static [u8])> = None;
        #[cfg(feature = "transmit")]
        let mut tone = false;
        #[cfg(feature = "transmit")]
        let mut wide = false;
        let mut poll_at = board::millis();
        let mut sound = ui.sound();
        radio.load_squelch(false);
        let mut rx = radio.storage.as_ref().map(|_| {
            receive::init();
            receive::configure(sound);
            radio.tune(radio.active, poll_at)
        });
        // Count storage and receiver initialization toward the visible interval.
        // EXIT can skip the splash and is consumed until released.
        let mut skipped = returning;
        let mut splash_poll = boot_at;
        while !returning && board::millis().wrapping_sub(boot_at) < 1500 {
            if board::millis().wrapping_sub(splash_poll) < 20 {
                continue;
            }
            splash_poll = board::millis();
            if keypad::scan() == Some(Button::Exit) {
                skipped = true;
                break;
            }
        }
        if !set_up {
            ui.show_setup();
        }
        let mut keys = keypad::Keys::default();
        let mut scan_origin = None;
        let mut light_on = true;
        // Battery saver and auto off (Fusion's BatSav and SetOff timing).
        let mut saver = clearwave_ui::saver::Saver::new();
        let mut rx_asleep = false;
        let mut swallow = skipped;
        let mut contrast = 10;
        let mut brightness = 10;
        let mut last_input = board::millis();
        let mut last_rx_light = last_input;
        let mut battery_at = board::millis();
        let mut last_tick = 0;
        let mut dirty = true;
        let mut drawn_at = 0u32;
        // Remote reception is temporary. Never leave a remotely tuned VFO
        // selected for local transmission or for a journal save.
        // A key pressed in Radio Lab, handled like the keypad on the next pass.
        let mut remote_key: Option<clearwave_ui::Key> = None;
        // Physical keys for the cable checker: held now, last press, count.
        let mut key_held = clearwave_ui::serial::KEY_NONE;
        let mut key_last = clearwave_ui::serial::KEY_NONE;
        let mut key_count = 0u8;

        loop {
            let now = board::millis();
            if restart_at.is_some_and(|at| now.wrapping_sub(at) < 0x8000_0000) {
                board::restart();
            }
            if now != last_tick {
                last_tick = now;
                dirty |= ui.tick(now);
            }
            // Check the DMA ring before parsing or replying. If keyed, skip
            // serial work until the normal unkey path below has finished.
            let pending = serial.as_ref().is_some_and(crate::uart::Uart::pending);
            #[cfg(feature = "transmit")]
            let mut cable_busy = tx_input.cable_busy(now, pending && rx.is_none());
            if rx.is_some()
                && let (Some(port), Some(storage)) = (serial.as_mut(), radio.storage.as_mut())
            {
                use clearwave_ui::serial::{MAX_READ, Request, encode, identity};
                let mut lab_request = None;
                if link_speed != 0 && now.wrapping_sub(link_seen) > 3000 {
                    link_speed = 0;
                    port.set_baud(clearwave_ui::serial::LINK_BAUD[0]);
                    mirror.set_interval(clearwave_ui::serial::LINK_INTERVAL_MS[0]);
                }
                // Do not clear the reply buffer on every idle pass.
                while pending && let Some(byte) = port.byte() {
                    // Idle line noise cannot start a cable session. Protect
                    // both frame prefixes immediately, even when fragmented.
                    // Any byte extends an existing session. A decoded request
                    // also covers a partial frame resumed after timeout.
                    let request = decoder.push(byte);
                    #[cfg(feature = "transmit")]
                    if cable_busy || matches!(byte, 0xAB | 0x55) || request.is_some() {
                        cable_busy = tx_input.cable_busy(now, true);
                    }
                    if request.is_none() {
                        continue;
                    }
                    link_seen = now;
                    let mut out = [0u8; MAX_READ + 16];
                    match request {
                        Some(Request::LogPage(page)) if !ui.locked() && set_up => {
                            let mut data = [0; 84];
                            ui.log_page(page, &mut data);
                            let n = encode(0x7c9f, &data, &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::ArtRead(page)) => {
                            let mut data = [0u8; 130];
                            data[1] = page;
                            if display.staging || install.is_some() || !set_up || import_started
                                || storage.layout() != clearwave_storage::Layout::Fusion
                            {
                                data[0] = 1;
                            } else {
                                if !crate::flash::boot_art(&mut display.shown) {
                                    crate::logo::unpack(&mut display.shown);
                                }
                                let start = usize::from(page) * 128;
                                data[2..].copy_from_slice(&display.shown[start..start + 128]);
                                // SAFETY: this loop owns the LCD and the framebuffer.
                                let frame = unsafe { &*core::ptr::addr_of!(CW_FRAME) };
                                display.shown.copy_from_slice(frame.pages());
                            }
                            let n = encode(0x7c9e, &data, &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::ArtBegin(crc)) => {
                            let ok = set_up && !import_started && install.is_none()
                                && !display.staging && chirp_first.is_none()
                                && storage.layout() == clearwave_storage::Layout::Fusion
                                && ui.art_begin();
                            if ok {
                                display.staging = true;
                                art_page = 0;
                                art_crc = crc;
                                dirty = true;
                                last_input = now;
                            }
                            let n = encode(0x7c9b, &[u8::from(!ok)], &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::ArtPage(page, data)) => {
                            let mut ok = display.staging && ui.cable_state() == Some(5) && page == art_page;
                            if ok {
                                let at = usize::from(page) * 128;
                                display.shown[at..at + 128].copy_from_slice(&data);
                                art_page += 1;
                                if art_page == 8 {
                                    ok = clearwave_ui::app::crc32(&display.shown) == art_crc;
                                    if ok {
                                        ui.art_review();
                                        last_input = now;
                                    }
                                }
                            }
                            if !ok { ui.art_close(); }
                            dirty = true;
                            let n = encode(0x7c9c, &[u8::from(!ok), page], &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::ArtCommit(crc)) => {
                            let code = match ui.cable_state() {
                                Some(6) if crc == art_crc => 2,
                                Some(7) if crc == art_crc && display.staging && art_page == 8
                                    && clearwave_ui::app::crc32(&display.shown) == crc => {
                                    if crate::flash::save_art(&display.shown) { 0 } else { 3 }
                                }
                                _ => 1,
                            };
                            if code != 2 {
                                ui.art_close();
                                dirty = true;
                            }
                            let n = encode(0x7c9d, &[code], &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::LinkSpeed(speed)) if !import_started && !uploading && !ui.cable_open() => {
                            let n = encode(0x7c98, &[speed, 0, 0], &mut out);
                            port.send(&out[..n]);
                            link_speed = speed;
                            port.set_baud(clearwave_ui::serial::LINK_BAUD[usize::from(speed)]);
                            mirror.set_interval(clearwave_ui::serial::LINK_INTERVAL_MS[usize::from(speed)]);
                            mirror.refresh();
                            decoder = clearwave_ui::serial::Decoder::new();
                            break;
                        }
                        Some(Request::Lab(data)) if !import_started => {
                            match ui.remote_key(&data) {
                                Some(key) => remote_key = Some(key),
                                None => lab_request = ui.lab_command(&data),
                            }
                            dirty = true;
                            last_input = now;
                            break;
                        }
                        Some(Request::Viewer) if !ui.cable_open() => mirror.ping(now),
                        Some(Request::AppList(first)) if !ui.installing() => {
                            let list = ui.installed();
                            let mut data = [0u8; 116];
                            data[0] = list.len() as u8;
                            data[1] = capacity as u8;
                            data[2] = first;
                            let mut len = 4;
                            for &slot in list.iter().skip(usize::from(first)).take(7) {
                                let Some(name) = crate::installed::title(storage, slot) else { break };
                                data[len..len + 16].copy_from_slice(&name);
                                len += 16;
                                data[3] += 1;
                            }
                            let n = encode(0x7c94, &data[..len], &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::AppSlots(first)) if !ui.installing() => {
                            // Read-only: kind and title of up to seven slots.
                            let mut data = [0u8; 2 + 7 * 17];
                            data[0] = first;
                            let mut len = 2;
                            for slot in first..first.saturating_add(7).min(clearwave_ui::app::SLOTS) {
                                let (kind, name) = crate::installed::describe(storage, slot);
                                data[len] = kind;
                                data[len + 1..len + 17].copy_from_slice(&name);
                                len += 17;
                                data[1] += 1;
                            }
                            let n = encode(0x7c96, &data[..len], &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::AppRemove { slot, name }) => {
                            // Lab asked and its user confirmed there: the radio
                            // checks the slot still holds that exact app, then
                            // erases it. Never retried.
                            use crate::installed::status;
                            let reply = if !ui.lab_linked() || import_started || install.is_some() || !set_up {
                                status::REFUSED
                            } else if crate::installed::removable(storage, slot, &name).is_none() {
                                status::NOT_FOUND
                            } else {
                                status::WAITING
                            };
                            let n = encode(0x7c95, &[reply, 0, 0], &mut out);
                            port.send(&out[..n]);
                            if reply == status::WAITING {
                                let code = crate::installed::remove(storage, slot, &name);
                                capacity = ui.refresh_installed(|apps| crate::installed::scan(storage, apps));
                                let n = encode(0x7c97, &[code, 0, 0], &mut out);
                                port.send(&out[..n]);
                                dirty = true;
                            }
                        }
                        Some(Request::AppRemoveFusion(count)) => {
                            // Every app left by the previous firmware, after the
                            // Lab user confirmed the count shown there.
                            use crate::installed::status;
                            let found = crate::installed::fusion_count(storage);
                            let reply = if !ui.lab_linked() || import_started || install.is_some() || !set_up {
                                status::REFUSED
                            } else if found == 0 || found != count {
                                status::NOT_FOUND
                            } else {
                                status::WAITING
                            };
                            let n = encode(0x7c95, &[reply, 0, 0], &mut out);
                            port.send(&out[..n]);
                            if reply == status::WAITING {
                                // Up to 128 sector erases: say so on the radio.
                                let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
                                ui.render_message(frame, b"Apps", b"Removing...");
                                display.present(frame.pages());
                                let (code, removed) = crate::installed::remove_fusion(storage);
                                capacity = ui.refresh_installed(|apps| crate::installed::scan(storage, apps));
                                let n = encode(0x7c97, &[code, removed, 0], &mut out);
                                port.send(&out[..n]);
                                dirty = true;
                            }
                        }
                        Some(Request::AppBegin(raw)) => {
                            use crate::installed::{Install, status};
                            let mut approved = None;
                            let reply = if !ui.lab_linked() || import_started || install.is_some() || !set_up {
                                status::REFUSED
                            } else {
                                match Install::offer(raw) {
                                    Ok(mut offer) => {
                                        let h = *offer.header();
                                        let update = ui.installed().iter().any(|&slot| {
                                            crate::installed::title(storage, slot) == Some(h.name)
                                        });
                                        if ui.installed().len() >= capacity && !update {
                                            status::NO_SLOT
                                        } else if ui.install_offer(h.name, h.version, offer.total(), update) {
                                            // Confirmed in Lab: no review on the radio. Choose
                                            // and erase the slot now; the radio shows progress.
                                            let code = offer.approve(storage);
                                            // The old header may already be gone, even if
                                            // the next erase or a data block fails.
                                            if update {
                                                capacity = ui.refresh_installed(|apps| crate::installed::scan(storage, apps));
                                            }
                                            if code == status::READY {
                                                ui.install_progress(0, offer.total());
                                                install = Some(offer);
                                            } else {
                                                ui.install_finished(false);
                                            }
                                            approved = Some(code);
                                            dirty = true;
                                            last_input = now;
                                            status::WAITING
                                        } else {
                                            status::REFUSED
                                        }
                                    }
                                    Err(code) => code,
                                }
                            };
                            let n = encode(0x7c90, &[reply, 0, 0], &mut out);
                            port.send(&out[..n]);
                            if let Some(code) = approved {
                                let n = encode(0x7c91, &[code, 0, 0], &mut out);
                                port.send(&out[..n]);
                            }
                        }
                        Some(Request::AppFree { fusion, other }) => {
                            // Confirmed in Lab with the counts it showed.
                            use crate::installed::status;
                            let reply = if !ui.lab_linked() || import_started || install.is_some() || !set_up {
                                status::REFUSED
                            } else if fusion == 0 && other == 0
                                || crate::installed::slot_counts(storage) != (fusion, other)
                            {
                                status::NOT_FOUND
                            } else {
                                status::WAITING
                            };
                            let n = encode(0x7c95, &[reply, 0, 0], &mut out);
                            port.send(&out[..n]);
                            if reply == status::WAITING {
                                let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
                                ui.render_message(frame, b"Apps", b"Freeing space...");
                                display.present(frame.pages());
                                let (code, freed) = crate::installed::free_slots(storage);
                                capacity = ui.refresh_installed(|apps| crate::installed::scan(storage, apps));
                                let n = encode(0x7c97, &[code, freed, 0], &mut out);
                                port.send(&out[..n]);
                                dirty = true;
                            }
                        }
                        Some(Request::AppRead { slot, offset }) if !import_started => {
                            let mut data = [0u8; 3 + 128];
                            data[0] = slot;
                            data[1..3].copy_from_slice(&offset.to_le_bytes());
                            let mut chunk = [0u8; 128];
                            let len = if crate::installed::read_slot(storage, slot, offset, &mut chunk) {
                                data[3..].copy_from_slice(&chunk);
                                131
                            } else {
                                3
                            };
                            let n = encode(0x7c99, &data[..len], &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::AppData { offset, len, data }) if ui.installing() => {
                            let ok = install.as_mut().is_some_and(|i| {
                                i.data(storage, u32::from(offset), &data[..usize::from(len)])
                            });
                            let next = install.as_ref().map_or(0, |i| i.received() as u16);
                            let [lo, hi] = next.to_le_bytes();
                            let code = if ok {
                                crate::installed::status::READY
                            } else {
                                crate::installed::status::WRITE_FAILED
                            };
                            let n = encode(0x7c92, &[code, lo, hi], &mut out);
                            port.send(&out[..n]);
                            if let Some(i) = install.as_ref() {
                                ui.install_progress(i.received(), i.total());
                            }
                            if !ok {
                                // Never retried: the slot stays blank.
                                install = None;
                                ui.install_finished(false);
                            }
                            dirty = true;
                            last_input = now;
                        }
                        Some(Request::AppEnd) if ui.installing() => {
                            use crate::installed::status;
                            let code = install.take().map_or(status::WRITE_FAILED, |mut i| {
                                i.finish(storage)
                            });
                            ui.install_finished(code == status::INSTALLED);
                            capacity = ui.refresh_installed(|apps| crate::installed::scan(storage, apps));
                            let n = encode(0x7c93, &[code, 0, 0], &mut out);
                            port.send(&out[..n]);
                            dirty = true;
                            last_input = now;
                        }
                        Some(Request::Write { offset: 0, session: s, size, data })
                            if !ui.cable_open()
                                && chirp_ok
                                && chirp_first.is_none()
                                && session == Some(s)
                                && set_up =>
                        {
                            // Hold CHIRP's first block unanswered while the owner
                            // decides on the keypad. Nothing is written before M.
                            if ui.chirp_prompt() {
                                chirp_first = Some((size, data, now));
                                dirty = true;
                            }
                        }
                        Some(Request::Write {
                            offset,
                            session: s,
                            size,
                            data,
                        }) if ui.cable_open() && uploading && session == Some(s) && set_up => {
                            import_block(
                                storage, port, &mut ui, &mut radio.squelch, &mut journal, offset, &data[..usize::from(size)],
                                &mut next_block, &mut import_started, &mut uploading, &mut restart_at, now,
                            );
                            dirty = true;
                        }
                        Some(Request::Reset) if restart_at.is_some() => restart_at = Some(now),
                        Some(Request::Status) => {
                            // Read-only: register reads and RAM state only.
                            use clearwave_ui::serial::STATUS_LEN;
                            let mut d = [0u8; STATUS_LEN];
                            let side = &radio.vfo[radio.active];
                            let r = rx.as_ref();
                            d[0] = 1;
                            d[1] = u8::from(cfg!(feature = "transmit"))
                                | u8::from(r.is_some_and(|r| r.open)) << 1
                                | u8::from(r.is_some()) << 2
                                // SAFETY: written once at start-up.
                                | u8::from(unsafe { CW_STORAGE_STATUS } == 0) << 3
                                | u8::from(ui.locked()) << 4
                                | u8::from(keypad::ptt_pressed()) << 5
                                | u8::from(storage.layout() == clearwave_storage::Layout::Stock) << 6
                                | u8::from(r.is_some_and(|r| r.tone().is_some())) << 7;
                            // SAFETY: written once at start-up.
                            d[2] = unsafe { CW_STORAGE_STATUS };
                            d[3] = radio.active as u8;
                            d[4..8].copy_from_slice(&side.frequency_10hz.to_le_bytes());
                            d[8] = side.modulation as u8;
                            d[9] = u8::from(side.narrow);
                            d[10] = radio.squelch;
                            d[11] = r.map_or(0, |r| r.bars);
                            for (i, reg) in [0x67u8, 0x65, 0x63].into_iter().enumerate() {
                                d[12 + 2 * i..14 + 2 * i].copy_from_slice(&receive::sample(reg).to_le_bytes());
                            }
                            d[18..20].copy_from_slice(&board::battery_raw().to_le_bytes());
                            d[20..22].copy_from_slice(&radio.voltage.to_le_bytes());
                            d[22] = radio.battery;
                            d[23] = storage.active_bank();
                            d[24..28].copy_from_slice(&now.to_le_bytes());
                            d[28] = key_held;
                            d[29] = key_last;
                            d[30] = key_count;
                            d[31] = ui.screen() as u8;
                            for (i, reg) in [0x30u8, 0x33, 0x37, 0x43, 0x47, 0x3f].into_iter().enumerate() {
                                d[32 + 2 * i..34 + 2 * i].copy_from_slice(&receive::sample(reg).to_le_bytes());
                            }
                            d[44] = radio.battery_type;
                            d[45] = side.channel.map_or(0xFF, |c| (c >> 8) as u8);
                            d[46] = side.channel.map_or(0xFF, |c| c as u8);
                            let n = encode(0x7c9a, &d, &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::Identify { session: s }) => {
                            mirror.stop();
                            chirp_ok = !import_started
                                && storage.active_bank() == boot_bank
                                && storage.layout() == clearwave_storage::Layout::Fusion;
                            uploading = ui.cable_open() && chirp_ok;
                            if ui.cable_open() && !uploading {
                                ui.cable_result(false, false);
                                dirty = true;
                            }
                            next_block = 0;
                            session = Some(s);
                            let stock = storage.layout() == clearwave_storage::Layout::Stock;
                            let n = encode(0x0515, &identity(stock), &mut out);
                            port.send(&out[..n]);
                        }
                        Some(Request::Read {
                            offset,
                            size,
                            session: s,
                        }) if session == Some(s) => {
                            let size = usize::from(size);
                            let mut data = [0u8; MAX_READ + 4];
                            data[..2].copy_from_slice(&offset.to_le_bytes());
                            data[2] = size as u8;
                            if storage.read_logical(offset, &mut data[4..4 + size]) {
                                // Show CHIRP the settings ClearWave really uses.
                                if storage.layout() == clearwave_storage::Layout::Fusion {
                                    ui.chirp_overlay(radio.squelch, offset, &mut data[4..4 + size]);
                                }
                                let n = encode(0x051C, &data[..4 + size], &mut out);
                                port.send(&out[..n]);
                            }
                        }
                        _ => {}
                    }
                }
                if let Some((size, data, at)) = chirp_first {
                    if ui.cable_open() {
                        chirp_first = None;
                        uploading = chirp_ok;
                        if uploading {
                            import_block(
                                storage, port, &mut ui, &mut radio.squelch, &mut journal, 0, &data[..usize::from(size)],
                                &mut next_block, &mut import_started, &mut uploading, &mut restart_at, now,
                            );
                        }
                        dirty = true;
                    } else if now.wrapping_sub(at) > CHIRP_WAIT_MS || ui.cable_state() != Some(0) {
                        // CHIRP gives up after six seconds; say nothing changed.
                        chirp_first = None;
                        ui.cable_refused();
                        dirty = true;
                    }
                }
                if let Some(request) = lab_request {
                    // Remote tuning is kept like keypad tuning.
                    save_due = true;
                    radio.apply(request, None);
                    rx = Some(radio.tune(radio.active, now));
                    poll_at = now;
                }
            }
            // An install that stalled, was cancelled with EXIT or left its
            // screen is abandoned. Its header was never written.
            if install.is_some() && (ui.screen() != Screen::Install || !ui.installing()) {
                install = None;
                dirty = true;
            }
            if !ui.cable_open() {
                uploading = false;
            } else {
                mirror.stop();
            }
            if rx.is_some() && mirror.due(now) && let Some(port) = serial.as_mut() {
                let mut buf = [0; 43];
                let flags = u8::from(saver.screen_off())
                    | (u8::from(rx.as_ref().is_some_and(|r| r.open && !rx_asleep)) << 2);
                #[cfg(feature = "transmit")]
                let flags = flags
                    | (u8::from(matches!(ptt.state(), clearwave_ui::ptt::State::Active(_))) << 1);
                // SAFETY: single main loop, no mutable frame borrow during send.
                let frame = unsafe { &*core::ptr::addr_of!(CW_FRAME) };
                let n = mirror.next(now, frame.pages(), flags, &mut buf);
                if n > 0 {
                    port.send(&buf[..n]);
                }
            }
            let button = keypad::scan();
            let press = keys.update(button, now);
            key_held = key_code(button);
            if press.is_some() {
                key_last = key_code(press);
                key_count = key_count.wrapping_add(1);
            }
            #[cfg(feature = "transmit")]
            {
                use clearwave_ui::ptt::Mode;
                use clearwave_ui::ptt::State;
                let down = keypad::ptt_pressed();
                let physical = tx_input.physical(now, down, cable_busy || saver.screen_off());
                let before = ptt.state();
                let was = matches!(before, State::Active(_));
                let busy = rx.as_ref().is_some_and(|r| r.open);
                let cancel = cable_busy
                    || (button == Some(Button::Exit) && (was || armed) && ui.ptt_mode() != Mode::Hold);
                if ui.ptt_mode() == Mode::Voice {
                    if cancel
                        || ui.locked()
                        || ui.screen() != Screen::Radio
                        || import_started
                        || (button.is_some() && button != Some(Button::Menu))
                        || matches!(before, State::TimedOut | State::Blocked)
                    {
                        ui.disarm_vox();
                        dirty = true;
                    }
                }
                let enable = ui.ptt_mode() == Mode::Voice && !physical;
                if enable != armed {
                    armed = enable;
                    voice = false;
                    armed_at = now;
                    crate::transmit::vox(if armed { thresholds } else { None });
                }
                if armed && now.wrapping_sub(polled) >= 10 {
                    polled = now;
                    if let Some(sound) = crate::transmit::voice_event() {
                        voice = sound && now.wrapping_sub(armed_at) >= 500 && !busy;
                    }
                    if busy {
                        voice = false;
                    }
                }
                let held = trigger.drive(now, ui.ptt_mode(), physical || voice, cancel, before);
                // Busy lock looks at the signal heard before keying up.
                // Do not read flash calibration in the idle loop.
                let grant = if cable_busy || (!held && !was) {
                    Err(b"" as &[u8])
                } else if import_started {
                    Err(b"Restart after import" as &[u8])
                } else {
                    radio.tx_grant(&ui, busy && !was)
                };
                let station = grant.ok().map(|g| g.frequency_10hz);
                let state = ptt.update(now, held, station, ui.tx_plan().timeout_ms);
                let is = matches!(state, State::Active(_));
                if is && let Some(freq) = station {
                    ui.log_signal(freq, None, 0, true);
                    history_changed = true;
                }
                if is && !was {
                    if let Ok(g) = grant {
                        rx = None;
                        wide = !g.narrow;
                        crate::transmit::key_up(g.frequency_10hz, g.narrow, g.bias, g.code);
                    }
                } else if was && !is {
                    // A roger beep only follows a normal release.
                    if state == State::Idle && ui.tx_plan().roger && !cancel {
                        crate::transmit::roger(wide);
                    }
                    tone = false;
                    pair = None;
                    crate::transmit::unkey();
                    if radio.storage.is_some() {
                        rx = Some(radio.tune(radio.active, now));
                        poll_at = now;
                    }
                }
                let view = if down && tx_input.release_required() && ui.screen() == Screen::Radio {
                    let why: &[u8] = if cable_busy { b"Serial link active" } else { b"Release PTT first" };
                    Some((radio.vfo[radio.active].frequency_10hz, b"" as &[u8], why))
                } else {
                    (held || is || (physical && !matches!(state, State::Idle))).then_some(
                    match grant {
                        Ok(g) => (g.frequency_10hz, g.power, b"" as &[u8]),
                        Err(why) => (radio.vfo[radio.active].frequency_10hz, b"" as &[u8], why),
                    },
                    )
                };
                // Lower side key with PTT: the 1750 Hz repeater tone burst.
                let want_tone = is && button == Some(Button::Side2);
                let dtmf = if is {
                    match button {
                        Some(Button::Digit(n @ 1..=9)) => {
                            Some(usize::from((n - 1) / 3 * 4 + (n - 1) % 3))
                        }
                        Some(Button::Digit(0)) => Some(13),
                        Some(Button::Star) => Some(12),
                        Some(Button::F) => Some(14),
                        Some(Button::Menu) => Some(3),
                        Some(Button::Up) => Some(7),
                        Some(Button::Down) => Some(11),
                        Some(Button::Side1) => Some(15),
                        _ => None,
                    }
                } else {
                    None
                };
                if is && (want_tone != tone || dtmf != pair) {
                    if want_tone {
                        crate::transmit::tone_on(1750);
                    } else if let Some(i) = dtmf {
                        crate::transmit::dtmf(i);
                    } else {
                        crate::transmit::voice_on();
                    }
                    pair = dtmf;
                    tone = want_tone;
                    dirty = true;
                }
                if state != before || view != tx_view {
                    dirty = true;
                }
                tx_view = view;
                if held || is {
                    last_input = now;
                }
            }
            if button.is_some() {
                last_input = now;
            }
            // Receive activity can extend the backlight, never the save timer.
            if ui.light_on_receive()
                && (radio.squelch > 0 || ui.scanning())
                && rx.as_ref().is_some_and(|r| r.open)
            {
                last_rx_light = now;
            }
            let timeout = ui.backlight_ms();
            let lit = !saver.screen_off()
                && (timeout == u32::MAX
                    || now.wrapping_sub(last_input) < timeout
                    || now.wrapping_sub(last_rx_light) < timeout);
            if lit != light_on || (lit && ui.brightness() != brightness) {
                brightness = ui.brightness();
                board::set_brightness(if lit { brightness } else { 0 });
                light_on = lit;
            }
            #[cfg(feature = "transmit")]
            let press = press.filter(|_| tx_view.is_none());
            #[cfg(feature = "transmit")]
            if tx_view.is_some() {
                remote_key = None;
            }
            // Saver: any key, a signal, a menu, a scan or watch keeps everything
            // awake. A key that wakes the screen does nothing else.
            let busy = ui.ptt_mode() == clearwave_ui::ptt::Mode::Voice
                || button.is_some()
                || remote_key.is_some()
                || ui.screen() != Screen::Radio
                || ui.scanning()
                || ui.display_settings().dual_watch_layout
                || rx.as_ref().is_some_and(|r| r.open && !rx_asleep);
            let mut woke_screen = false;
            if busy {
                woke_screen = saver.screen_off();
                for action in saver.activity(now).into_iter().flatten() {
                    match action {
                        clearwave_ui::saver::Action::Listen if rx_asleep => {
                            rx_asleep = false;
                            if rx.is_some() {
                                rx = Some(radio.tune(radio.active, now));
                                poll_at = now;
                            }
                        }
                        clearwave_ui::saver::Action::ScreenOn => {
                            lcd::power(true);
                            light_on = !light_on; // force the backlight update below
                            last_input = now;
                        }
                        _ => {}
                    }
                }
            } else if rx.is_some() {
                let (ratio, auto_off) = ui.saver();
                match saver.tick(now, ratio, auto_off) {
                    Some(clearwave_ui::saver::Action::Sleep) => {
                        receive::sleep();
                        rx_asleep = true;
                    }
                    Some(clearwave_ui::saver::Action::Listen) => {
                        rx_asleep = false;
                        rx = Some(radio.tune(radio.active, now));
                        poll_at = now;
                    }
                    Some(clearwave_ui::saver::Action::ScreenOff) => {
                        board::set_brightness(0);
                        lcd::power(false);
                    }
                    _ => {}
                }
            }
            // The key that woke the screen is ignored until it is released.
            swallow = (swallow || woke_screen) && button.is_some();
            let press = press.filter(|_| !swallow && !woke_screen);
            // Checked again here: the screen may have changed since it arrived.
            let remote = remote_key.take().filter(|_| !ui.remote_blocked());
            if remote.is_some() {
                last_input = now;
            }
            let accept_hold = !swallow && !woke_screen && rx.is_some() && remote.is_none();
            let (press, held_action) = keys.gesture(press, now, |slot| accept_hold && ui.hold_enabled(slot));
            if let Some(key) = held_action.map(Key::Held).or_else(|| press.and_then(to_key)).or(remote) {
                save_due = true;

                let watch = ui.display_settings().dual_watch_layout;
                let ranks = ui.watch_ranks();
                let was_scanning = ui.scanning();
                if ui.screen() == clearwave_ui::Screen::Radio {
                    let rank = radio.vfo[radio.active]
                        .channel
                        .and_then(|id| radio.storage.as_ref()?.channel_rank(id));
                    ui.follow_channel(rank);
                }
                ui.set_edit_target(radio.edit_target());
                let request = ui.press_catalog(key, radio.controls(), radio.catalog());
                if matches!(
                    request,
                    Some(
                        RadioRequest::SaveChannel { .. }
                            | RadioRequest::RenameChannel { .. }
                            | RadioRequest::SetScanList(_)
                            | RadioRequest::DeleteChannel
                    )
                ) {
                    // A staged edit takes a second or two: say so first.
                    // SAFETY: the single-threaded main loop is the only user of CW_FRAME.
                    let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
                    ui.render_message(frame, b"Channel", b"Saving...");
                    display.present(frame.pages());
                }
                if let Some(RadioRequest::InstallApp(yes)) = request {
                    use crate::installed::status;
                    let code = match (install.as_mut(), radio.storage.as_mut()) {
                        (Some(i), Some(storage)) if yes => i.approve(storage),
                        _ => status::DECLINED,
                    };
                    if code != status::READY {
                        install = None;
                        if yes {
                            ui.install_finished(false);
                        }
                    }
                    if let Some(port) = serial.as_mut() {
                        let mut out = [0u8; clearwave_ui::serial::MAX_READ + 16];
                        let n = clearwave_ui::serial::encode(0x7c91, &[code, 0, 0], &mut out);
                        port.send(&out[..n]);
                    }
                }
                // A big app runs in app mode: save the owner's settings, then restart into it.
                if let Some(RadioRequest::LaunchApp(slot)) = request
                    && radio.storage.as_mut().is_some_and(|s| crate::installed::is_big(s, slot))
                {
                    if let Some(pages) = &mut journal {
                        let _ = ui.save_preferences(pages, radio.catalog(), radio.squelch);
                    }
                    board::clear(crate::regs::GPIOA, 1 << 8);
                    crate::installed::enter_app_mode(slot, radio.vfo[radio.active].frequency_10hz);
                }
                if let Some(RadioRequest::LaunchApp(slot)) = request
                    && let Some(storage) = radio.storage.as_mut()
                {
                    // One receiver owner at a time: the app tunes its own.
                    let _ = rx.take();
                    board::clear(crate::regs::GPIOA, 1 << 8);
                    let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
                    let frequency = radio.vfo[radio.active].frequency_10hz;
                    let battery = (radio.battery_calibration, radio.battery_type, u32::from(radio.voltage));
                    if !crate::installed::launch(storage, slot, frame, &mut display, frequency, &mut ui, battery) {
                        ui.render_message(frame, b"App", b"Damaged");
                        display.present(frame.pages());
                        board::delay_ms(1200);
                    }
                    keys = keypad::Keys::default();
                    swallow = true;
                    rx = Some(radio.tune(radio.active, board::millis()));
                    poll_at = board::millis();
                    last_input = board::millis();
                }
                if let Some(ok) = request.and_then(|r| {
                    if (import_started || !set_up)
                        && matches!(
                            r,
                            RadioRequest::SaveChannel { .. }
                                | RadioRequest::RenameChannel { .. }
                                | RadioRequest::SetScanList(_)
                                | RadioRequest::DeleteChannel
                        )
                    {
                        Some(false)
                    } else {
                        radio.edit_channel(r)
                    }
                }) {
                    ui.edit_result(ok);
                    ui.set_edit_target(radio.edit_target());
                }
                if let Some(RadioRequest::SelectBank(bank)) = request {
                    let ok = radio.storage.as_mut().is_some_and(|s| s.select_bank(bank));
                    if ok {
                        for side in &mut radio.vfo[..2] {
                            side.channel = None;
                            side.name = [0; 12];
                        }
                    }
                    ui.bank_result(ok, true);
                }
                let new_ranks = ui.watch_ranks();
                if ranks != new_ranks {
                    radio.load_watch(new_ranks);
                }
                if !was_scanning && ui.scanning() {
                    scan_origin = Some(radio.vfo[radio.active]);
                }
                let restore = was_scanning && !ui.scanning() && key != Key::Menu;
                // Ending a scan always consumes the origin; only some endings restore it.
                if was_scanning
                    && !ui.scanning()
                    && let Some(side) = scan_origin.take()
                    && restore
                {
                    radio.vfo[radio.active] = side;
                }
                if let Some(request) = request {
                    radio.apply(request, scan_origin);
                }
                if matches!(request, Some(RadioRequest::SetSquelch { .. }))
                    || (radio.squelch == 0 && was_scanning != ui.scanning())
                {
                    radio.load_squelch(ui.scanning());
                    // Apply monitor immediately, even just after a receiver poll,
                    // and give the chip the new level's thresholds without a retune.
                    poll_at = now.wrapping_sub(50);
                    if let Some(r) = rx.as_mut() {
                        let side = &radio.vfo[r.side];
                        let listen = side.repeater.link(side.frequency_10hz).listen_10hz;
                        r.set_squelch(radio.thresholds.at(listen));
                    }
                }
                // Step size affects the next key press. Squelch is read by poll().
                // Neither needs a PLL restart or an interruption in audio.
                let retune = matches!(
                    request,
                    Some(
                        RadioRequest::SwitchVfo
                            | RadioRequest::Step { .. }
                            | RadioRequest::TuneFrequency { .. }
                            | RadioRequest::TuneChannel { .. }
                            | RadioRequest::SetBandwidth { .. }
                            | RadioRequest::SetModulation { .. }
                            | RadioRequest::ToggleReverse
                    )
                );
                if rx.is_some()
                    && (restore
                        || retune
                        || ranks != new_ranks
                        || watch != ui.display_settings().dual_watch_layout)
                {
                    rx = Some(radio.tune(radio.active, now));
                    poll_at = now;
                }
                dirty = true;
            }
            // Fast scan: probe each new position after 3 ms and move straight
            // on when it is quiet. Likely signals get the normal check below.
            let mut probed_quiet = rx_asleep;
            if !rx_asleep
                && ui.scan_probe_due()
                && let Some(receiver) = &mut rx
                && now.wrapping_sub(poll_at) >= 3
                && !receiver.likely_signal()
            {
                probed_quiet = true;
                if let Some(next) = ui.scan_skip_quiet(radio.catalog()) {
                    radio.apply(next, scan_origin);
                    *receiver = radio.tune(radio.active, now);
                    poll_at = now;
                    // Redraw progress about ten times a second, not every step.
                    if now.wrapping_sub(drawn_at) >= 100 {
                        dirty = true;
                    }
                }
            }
            if !probed_quiet
                && let Some(receiver) = &mut rx
                && now.wrapping_sub(poll_at) >= 50
            {
                poll_at = now;
                // Monitor opens audio continuously. Scan needs an actual threshold.
                let level = if ui.scanning() {
                    radio.squelch.max(1)
                } else {
                    radio.squelch
                };
                dirty |= receiver.poll(level);
                if receiver.open
                    && level > 0
                {
                    let side = &radio.vfo[receiver.side];
                    ui.observe(side.frequency_10hz, side.channel, receiver.bars);
                    history_changed = true;
                }
                // One tuner. Stay on a busy side until squelch closes.
                if ui.scanning() {
                    if let Some(next) = ui.scan_poll(receiver.open, radio.catalog()) {
                        radio.apply(next, scan_origin);
                        *receiver = radio.tune(radio.active, now);
                        dirty = true;
                    } else if !ui.scanning() {
                        // Stop on signal commits the tuned side, exactly like M.
                        scan_origin = None;
                        if radio.squelch == 0 {
                            radio.thresholds = Squelch::OPEN;
                            receiver.set_squelch(clearwave_storage::SQUELCH_OPEN);
                        }
                        save_due = true;
                        dirty = true;
                    }
                } else if ui.display_settings().dual_watch_layout
                    && !receiver.open
                    && now.wrapping_sub(receiver.since) >= 250
                {
                    let next =
                        Ui::next_watch(receiver.side, radio.vfo.map(|v| v.frequency_10hz));
                    *receiver = radio.tune(next, now);
                    dirty = true;
                }
            }
            if rx.is_some() && ui.sound() != sound {
                sound = ui.sound();
                receive::configure(sound);
                if let Some(r) = rx.as_mut() {
                    *r = radio.tune(r.side, now);
                }
            }
            // Batch unattended activity. Never erase a sector per hit or per step.
            if !import_started
                && (save_due || (history_changed && now.wrapping_sub(saved_at) >= 1_800_000))
                && now.wrapping_sub(last_input) >= SAVE_IDLE_MS
                && rx.is_some()
                && !ui.scan_held()
                // Wait for a quiet moment, but never more than 10 s after the
                // last key: a busy channel must not lose the owner's settings.
                && (!rx.as_ref().is_some_and(|r| r.open)
                    || now.wrapping_sub(last_input) >= 10_000)
            {
                save_due = false;
                history_changed = false;
                saved_at = now;
                if let Some(pages) = &mut journal {
                    let result = ui.save_preferences(pages, radio.catalog(), radio.squelch);
                    // SAFETY: the single-threaded main loop is the only writer.
                    unsafe {
                        match result {
                            Save::Saved(_) => CW_SAVES = CW_SAVES.wrapping_add(1),
                            Save::Unchanged => {}
                            Save::Failed => CW_SAVE_FAILURES = CW_SAVE_FAILURES.wrapping_add(1),
                        }
                    }
                    if result == Save::Failed {
                        journal = None;
                    }
                }
            }
            if now.wrapping_sub(battery_at) >= BATTERY_MS {
                battery_at = now;
                if radio.read_battery() {
                    ui.voltage(radio.voltage);
                    dirty = true;
                }
            }
            if ui.setup_requested() {
                // The owner pressed M on the welcome screen: wipe to the clean
                // layout, write the PMR446 starter set, then restart into it.
                let _ = rx.take();
                receive::sleep();
                // SAFETY: the single-threaded main loop is the only user of CW_FRAME.
                let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
                let mut shown = None;
                let ok = crate::flash::Setup::open().is_some_and(|mut flash| {
                    clearwave_storage::setup::set_up(&mut flash, &mut |p| {
                        if shown != Some(p) {
                            shown = Some(p);
                            ui.setup_status(Some(p));
                            ui.render_catalog(frame, radio.view(None), radio.catalog());
                            display.present(frame.pages());
                        }
                    })
                });
                if ok {
                    board::restart();
                }
                ui.setup_status(None);
                dirty = true;
            }
            if display.staging && !matches!(ui.cable_state(), Some(5..=7)) {
                // Invalidate the borrowed LCD cache even after a timeout.
                let frame = unsafe { &*core::ptr::addr_of!(CW_FRAME) };
                lcd::blit(frame.pages());
                display.shown.copy_from_slice(frame.pages());
                display.staging = false;
                dirty = true;
            }
            if dirty {
                if ui.contrast() != contrast {
                    contrast = ui.contrast();
                    lcd::contrast(contrast);
                }
                dirty = false;
                drawn_at = now;
                // SAFETY: the single-threaded main loop is the only user of CW_FRAME.
                let frame = unsafe { &mut *core::ptr::addr_of_mut!(CW_FRAME) };
                if let Some(r) = rx.as_ref() {
                    ui.watch_signal(if r.open { r.side } else { 0 }, r.bars);
                    ui.heard_tone(r.tone());
                }
                #[cfg(feature = "transmit")]
                if let Some((freq, power, why)) = tx_view {
                    ui.render_tx(frame, ptt.state(), freq, power, why, tone);
                    display.present(frame.pages());
                    continue;
                }
                if ui.screen() == Screen::Apps && let Some(storage) = radio.storage.as_mut() {
                    ui.load_app_labels(|slot| crate::installed::title(storage, slot));
                }
                ui.render_catalog(frame, radio.view(rx.as_ref()), radio.catalog());
                display.present(frame.pages());
            }
        }
    }
}

#[cfg(target_os = "none")]
fn main_loop() -> ! {
    // A note left before a restart: run a big app, or come back from one.
    match installed::take_mode() {
        Some(installed::Mode::Launch { slot, frequency }) => app::app_mode(slot, frequency),
        mode => app::run(matches!(mode, Some(installed::Mode::Return))),
    }
}
