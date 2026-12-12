// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(target_os = "none", no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
#![cfg(target_os = "none")]

use clearwave_ui::{
    ChannelCatalog, ChannelRow, DisplaySettings, Framebuffer, Key, Modulation, RadioControls,
    RadioRequest, RadioView, Ui, Vfo,
};
use core::cell::UnsafeCell;

#[repr(C)]
struct CwVfo {
    freq: u32,
    name: [u8; 12],
    modulation: u8,
    receiving: u8,
    signal: u8,
    reserved: u8,
}

#[repr(C)]
struct CwRadio {
    a: CwVfo,
    b: CwVfo,
    battery: u8,
    active_b: u8,
    squelch: u8,
    narrow: u8,
    step_10hz: u16,
    modulation: u8,
    reserved: u8,
}

#[repr(C)]
#[derive(Default)]
struct CwChannel {
    freq: u32,
    name: [u8; 12],
    id: u16,
    reserved: u16,
}

const _: () = {
    assert!(core::mem::size_of::<CwVfo>() == 20);
    assert!(core::mem::size_of::<CwRadio>() == 48);
    assert!(core::mem::size_of::<CwChannel>() == 20);
};

unsafe extern "C" {
    fn cw_fusion_read_radio(out: *mut CwRadio) -> u32;
    fn cw_fusion_read_channel(index: u32, out: *mut CwChannel) -> u32;
    fn cw_fusion_lcd_buffer() -> *mut u8;
    fn cw_fusion_publish_frame();
    fn cw_fusion_request(kind: u32, value: u32);
}

fn modulation(code: u8) -> Modulation {
    match code {
        1 => Modulation::Am,
        2 => Modulation::Usb,
        _ => Modulation::Fm,
    }
}

const fn modulation_code(modulation: Modulation) -> u32 {
    match modulation {
        Modulation::Fm => 0,
        Modulation::Am => 1,
        Modulation::Usb => 2,
    }
}

impl CwRadio {
    fn controls(&self) -> RadioControls {
        RadioControls {
            squelch: self.squelch.min(9),
            step_10hz: u32::from(self.step_10hz),
            narrow: self.narrow != 0,
            modulation: modulation(self.modulation),
        }
    }

    fn view(&self) -> RadioView<'_> {
        RadioView {
            vfo_a: self.a.view(),
            vfo_b: Some(self.b.view()),
            active_b: self.active_b != 0,
            battery_percent: self.battery,
            controls: self.controls(),
        }
    }
}

/// Read Fusion's live state. `None` while the VFOs are not yet configured.
fn read_radio() -> Option<CwRadio> {
    let mut snapshot = core::mem::MaybeUninit::<CwRadio>::uninit();
    // SAFETY: the aligned writable snapshot size matches the header. C returns
    // success only after writing the entire record.
    if unsafe { cw_fusion_read_radio(snapshot.as_mut_ptr()) } == 0 {
        return None;
    }
    // SAFETY: successful read initializes every field in CwRadio.
    Some(unsafe { snapshot.assume_init() })
}

impl CwVfo {
    fn view(&self) -> Vfo<'_> {
        let end = self
            .name
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(self.name.len());
        Vfo {
            repeater: clearwave_ui::repeater::Repeater::NONE,
            frequency_10hz: self.freq,
            name: &self.name[..end],
            modulation: modulation(self.modulation),
            receiving: self.receiving != 0,
            signal_segments: self.signal,
        }
    }
}

struct FusionChannels(usize);

impl ChannelCatalog for FusionChannels {
    fn count(&self) -> usize {
        self.0
    }

    fn get(&self, index: usize) -> Option<ChannelRow> {
        if index >= self.0 {
            return None;
        }
        let mut channel = CwChannel::default();
        // SAFETY: C receives a writable, aligned CwChannel for this call.
        if unsafe { cw_fusion_read_channel(index as u32, &mut channel) } == 0 {
            return None;
        }
        Some(ChannelRow {
            id: channel.id,
            name: channel.name,
            frequency_10hz: channel.freq,
        })
    }
}

struct MainLoopPanel(UnsafeCell<Ui>);

// SAFETY: the C hooks call these exports from Fusion's cooperative main loop.
// The C callbacks never re-enter a Rust export or retain a pointer.
unsafe impl Sync for MainLoopPanel {}

const DISPLAY: DisplaySettings = DisplaySettings {
    dual_watch_layout: false,
    inverted: false,
};
static PANEL: MainLoopPanel = MainLoopPanel(UnsafeCell::new(Ui::new(DISPLAY)));

#[unsafe(no_mangle)]
pub extern "C" fn cw_panel_open() {
    // SAFETY: the calling C main loop has exclusive, non-reentrant access.
    unsafe { *PANEL.0.get() = Ui::new(DISPLAY) };
}

#[unsafe(no_mangle)]
pub extern "C" fn cw_panel_key(key: u32, count: u32) {
    let key = match key {
        0..=9 => Key::Digit(key as u8),
        10 => Key::Menu,
        11 => Key::Up,
        12 => Key::Down,
        13 => Key::Exit,
        _ => return,
    };
    let Some(snapshot) = read_radio() else {
        return;
    };
    // SAFETY: only the C main loop enters, and the snapshot callbacks do not re-enter.
    let panel = unsafe { &mut *PANEL.0.get() };
    let request = panel.press_catalog(
        key,
        snapshot.controls(),
        &FusionChannels(count.min(1024) as usize),
    );
    if let Some(request) = request {
        // Kinds are the CW_REQUEST_* values in firmware/compat/front-panel.c.
        let (kind, value) = match request {
            RadioRequest::SwitchVfo
            | RadioRequest::SelectBank(_)
            | RadioRequest::ToggleReverse
            | RadioRequest::SaveChannel { .. }
            | RadioRequest::RenameChannel { .. }
            | RadioRequest::SetScanList(_)
            | RadioRequest::DeleteChannel
            | RadioRequest::FmRadio(_)
            | RadioRequest::InstallApp(_)
            | RadioRequest::LaunchApp(_) => return,
            RadioRequest::TuneFrequency { frequency_10hz } => (1, frequency_10hz),
            RadioRequest::TuneChannel { id } => (2, u32::from(id)),
            RadioRequest::Step { up } => (3, u32::from(up)),
            RadioRequest::SetSquelch { level } => (4, u32::from(level)),
            RadioRequest::SetStep { step_10hz } => (5, step_10hz),
            RadioRequest::SetBandwidth { narrow } => (6, u32::from(narrow)),
            RadioRequest::SetModulation { modulation } => (7, modulation_code(modulation)),
        };
        // SAFETY: fixed-width scalars and no Rust state pointer crosses into C.
        unsafe { cw_fusion_request(kind, value) };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn cw_panel_draw(count: u32) -> u32 {
    let Some(snapshot) = read_radio() else {
        return 0;
    };
    let radio = snapshot.view();
    // SAFETY: only the C main loop enters and the callbacks do not re-enter.
    let panel = unsafe { &mut *PANEL.0.get() };
    // SAFETY: the C layout asserts a 1024-byte LCD object with byte alignment.
    // The main loop borrows the entire display exclusively until render returns.
    let frame = unsafe { &mut *cw_fusion_lcd_buffer().cast::<Framebuffer>() };
    panel.render_catalog(frame, radio, &FusionChannels(count.min(1024) as usize));
    // SAFETY: the exclusive Rust frame borrow has ended. C owns display transfer.
    unsafe { cw_fusion_publish_frame() };
    1
}
