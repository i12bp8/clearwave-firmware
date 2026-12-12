// SPDX-License-Identifier: Apache-2.0
//! ClearWave's visual language: sentence-case type, medium-weight numerals, whitespace
//! instead of rules and boxes, and one filled element, the rounded selection pill.
//! Nothing relies on square pixels; the UV-K5 LCD pixel is 4 wide by 5 tall.
use clearwave_apps::App;
use clearwave_core::cw_format_frequency_v1;

use crate::art::{
    Font, ICON_APPS, ICON_BANKS, ICON_CHANNELS, ICON_CONTROLS, ICON_DISPLAY, ICON_EDIT, ICON_POWER,
    ICON_SCAN, ICON_TX, Icon, draw_icon, measure, text,
};
use crate::{
    ChannelCatalog, Framebuffer, LAUNCHER, Modulation, RadioControls, RadioView, Screen, Ui, Vfo,
    WIDTH,
};

/// First list row, below the header.
const TOP: usize = 12;
/// List row pitch.
const ROW: usize = 11;
const LIST_ROWS: usize = 4;

pub(crate) fn screen(
    ui: &Ui,
    frame: &mut Framebuffer,
    radio: RadioView<'_>,
    channels: &(impl ChannelCatalog + ?Sized),
) {
    frame.clear();
    let receiving = ui.receiving_extra.is_some()
        || radio.vfo_a.receiving
        || radio.vfo_b.is_some_and(|vfo| vfo.receiving);
    battery(frame, radio.battery_percent, receiving);
    match ui.screen {
        Screen::Power => draw_power(ui, frame, radio.battery_percent),
        Screen::Transmit => draw_transmit(ui, frame),
        Screen::Sound => draw_sound(ui, frame),
        Screen::Install => draw_install(ui, frame),
        Screen::Edit => draw_edit(ui, frame),
        Screen::About => {
            let mut channels_line = decimal(channels.count() as u32);
            channels_line.push(b" in bank ");
            channels_line.push(&[b'1' + channels.active_bank()]);
            let battery_line = charge(ui, radio.battery_percent, true);
            let rows: [(&[u8], &[u8], RowKind); 4] = [
                (b"Firmware", crate::serial::IDENTITY, RowKind::Info),
                (
                    b"Build",
                    if ui.transmit_build {
                        b"Transmit"
                    } else {
                        b"Receive only"
                    },
                    RowKind::Info,
                ),
                (b"Channels", channels_line.as_slice(), RowKind::Info),
                (b"Battery", battery_line.as_slice(), RowKind::Info),
            ];
            settings_page(frame, b"About", &rows, 4, Some(b"EXIT BACK"));
        }
        Screen::Fm => {
            header(frame, b"FM radio");
            if ui.fm.entry > 0 {
                let mut typed = Line::new();
                typed.push(decimal(u32::from(ui.fm.entry)).as_slice());
                centered(frame, Font::Big, 16, typed.as_slice());
                centered(frame, Font::Tiny, 58, b"M TUNE   * DELETE");
            } else {
                frequency(frame, u32::from(ui.fm.station) * 10_000, 16);
                if ui.fm.seeking() {
                    centered(frame, Font::Ui, 38, b"Seeking...");
                    centered(frame, Font::Tiny, 58, b"EXIT CANCEL");
                } else {
                    let label: &[u8] = if ui.fm.empty_band {
                        b"No station found"
                    } else if ui.fm.marked() {
                        b"Saved"
                    } else {
                        b"Broadcast FM"
                    };
                    centered(frame, Font::Ui, 35, label);
                    centered(
                        frame,
                        Font::Tiny,
                        48,
                        if ui.fm.marked() {
                            b"M REMOVE    * NEXT SAVED"
                        } else {
                            b"M SAVE    * NEXT SAVED"
                        },
                    );
                    centered(frame, Font::Tiny, 57, b"UP DOWN TUNE   SIDE 1 SEEK");
                }
            }
        }
        Screen::Radio => draw_radio(ui, frame, radio, channels),
        Screen::Launcher => draw_launcher(ui, frame),
        Screen::Banks => draw_bank(ui, frame, channels.active_bank()),
        Screen::Channels => draw_channels(ui, frame, channels),
        Screen::Controls => draw_controls(ui, frame, radio.controls),
        Screen::Settings => draw_settings(ui, frame),
        Screen::Scan | Screen::Scanning | Screen::Range => draw_scan(ui, frame, radio, channels),
        Screen::Spectrum => draw_spectrum(ui, frame),
        Screen::Heard => draw_heard(ui, frame, channels),
        Screen::Instrument => draw_instrument(ui, frame, radio),
        Screen::Lab => draw_lab(ui, frame, radio),
        Screen::Cable => {
            header(frame, b"Cable import");
            let (title, hint): (&[u8], &[u8]) = match ui.cable {
                1 => (b"Ready for CHIRP", b"EXIT CLOSE"),
                2 => (b"Import complete", b"RESTART BEFORE USE"),
                3 => (b"Import stopped", b"RESTART AND CHECK DATA"),
                _ => (b"Allow channel edits?", b"M ALLOW 60 SEC   EXIT BACK"),
            };
            centered(frame, Font::Ui, 20, title);
            centered(frame, Font::Tiny, 37, b"ACTIVE BANK ONLY");
            centered(frame, Font::Tiny, 57, hint);
        }
        Screen::Apps => draw_apps(ui, frame),
        Screen::App => {
            if let Some(app) = &ui.app {
                let view = app.view();
                header(frame, super::app_name(ui.app_index));
                centered(frame, Font::Big, 17, view.digits.trim_ascii());
                centered(frame, Font::Ui, 38, view.caption);
                centered(frame, Font::Tiny, 56, view.hint);
            }
        }
    }
    if ui.settings.inverted {
        frame.invert();
    }
}

// ---------------------------------------------------------------- primitives

/// A filled rectangle with softly rounded corners (three pixels cleared per corner).
fn pill(frame: &mut Framebuffer, x: usize, y: usize, w: usize, h: usize, ink: bool) {
    frame.fill(x, y, w, h, ink);
    let (r, b) = (x + w - 1, y + h - 1);
    for (cx, cy, nx, ny) in [
        (x, y, x + 1, y + 1),
        (r, y, r - 1, y + 1),
        (x, b, x + 1, b - 1),
        (r, b, r - 1, b - 1),
    ] {
        frame.fill(cx, cy, 1, 1, !ink);
        frame.fill(nx, cy, 1, 1, !ink);
        frame.fill(cx, ny, 1, 1, !ink);
    }
}

/// A one-letter VFO chip, filled when active.
fn chip(frame: &mut Framebuffer, x: usize, y: usize, label: &[u8], filled: bool) -> usize {
    let w = measure(Font::Tiny, label) + 4;
    if filled {
        frame.fill(x, y, w, 7, true);
        for (cx, cy) in [(x, y), (x + w - 1, y), (x, y + 6), (x + w - 1, y + 6)] {
            frame.fill(cx, cy, 1, 1, false);
        }
    } else {
        frame.fill(x + 1, y, w - 2, 1, true);
        frame.fill(x + 1, y + 6, w - 2, 1, true);
        frame.fill(x, y + 1, 1, 5, true);
        frame.fill(x + w - 1, y + 1, 1, 5, true);
    }
    text(frame, Font::Tiny, x + 2, y + 1, label, !filled);
    x + w
}

fn centered(frame: &mut Framebuffer, font: Font, y: usize, value: &[u8]) {
    let x = WIDTH.saturating_sub(measure(font, value)) / 2;
    text(frame, font, x, y, value, true);
}

fn right_aligned(frame: &mut Framebuffer, font: Font, right: usize, y: usize, value: &[u8]) {
    text(
        frame,
        font,
        right.saturating_sub(measure(font, value)),
        y,
        value,
        true,
    );
}

/// Up to 16 bytes of `name` in title case: `RIDGE 2` becomes `Ridge 2`.
fn title_case(name: &[u8]) -> ([u8; 16], usize) {
    let mut out = [0; 16];
    let len = name.len().min(out.len());
    let mut start = true;
    for (dst, &src) in out.iter_mut().zip(&name[..len]) {
        *dst = if start {
            src.to_ascii_uppercase()
        } else {
            src.to_ascii_lowercase()
        };
        start = !src.is_ascii_alphanumeric();
    }
    (out, len)
}

// ---------------------------------------------------------------- header

/// Battery outline with a nine-step level, and a signal mark to its left while receiving.
fn battery(frame: &mut Framebuffer, percent: u8, receiving: bool) {
    frame.fill(114, 1, 11, 1, true);
    frame.fill(114, 7, 11, 1, true);
    frame.fill(113, 2, 1, 5, true);
    frame.fill(125, 2, 1, 5, true);
    frame.fill(126, 3, 1, 3, true);
    let level = usize::from(percent.min(100)) * 9 / 100;
    frame.fill(115, 3, level, 3, true);
    if receiving {
        // Three rising bars: a signal is open.
        for (i, height) in [2, 4, 6].into_iter().enumerate() {
            frame.fill(104 + i * 2, 8 - height, 1, height, true);
        }
    }
}

fn header(frame: &mut Framebuffer, title: &[u8]) {
    text(frame, Font::Ui, 1, 1, title, true);
}

// ---------------------------------------------------------------- radio

fn vfo_name(vfo: &Vfo<'_>) -> ([u8; 16], usize) {
    if vfo.name.is_empty() {
        title_case(b"Frequency")
    } else {
        title_case(vfo.name)
    }
}

fn draw_radio(
    ui: &Ui,
    frame: &mut Framebuffer,
    radio: RadioView<'_>,
    channels: &(impl ChannelCatalog + ?Sized),
) {
    if ui.entry.len > 0 {
        draw_entry(ui, frame);
        return;
    }
    let (active, label, other, other_label) = match radio.vfo_b {
        Some(vfo_b) if radio.active_b => (vfo_b, b"B", Some(radio.vfo_a), b"A"),
        vfo_b => (radio.vfo_a, b"A", vfo_b, b"B"),
    };
    let after = chip(frame, 1, 2, label, true);
    let (name, mut len) = vfo_name(&active);
    let name: &[u8] = if ui.locked() && ui.settings.dual_watch_layout {
        let hint: &[u8] = if ui.unlock_pending() {
            b"* to unlock"
        } else {
            b"Locked  M *"
        };
        len = hint.len();
        hint
    } else {
        &name
    };
    let max_right = if ui.transmit.mode != 0 {
        let label = if ui.transmit.mode == 2 {
            b"VOX ARMED" as &[u8]
        } else {
            b"ONEPUSH"
        };
        right_aligned(frame, Font::Tiny, 100, 2, label);
        96 - measure(Font::Tiny, label)
    } else if ui.power.mode != 0 {
        let value = charge(ui, radio.battery_percent, ui.power.mode == 1);
        right_aligned(frame, Font::Tiny, 100, 2, value.as_slice());
        96 - measure(Font::Tiny, value.as_slice())
    } else {
        100
    };
    while len > 0 && after + 4 + measure(Font::Ui, &name[..len]) > max_right {
        len -= 1;
    }
    text(frame, Font::Ui, after + 4, 1, &name[..len], true);

    if let Some(other) = other.filter(|_| ui.settings.dual_watch_layout) {
        let extra = ui.receiving_extra.and_then(|(side, bars)| {
            let rank = ui.watch_ranks()[side - 2]?;
            Some((side, bars, channels.get(rank as usize)?))
        });
        let (other, other_label) = if let Some((side, bars, row)) = &extra {
            (
                Vfo {
                    frequency_10hz: row.frequency_10hz,
                    name: row.trimmed_name(),
                    receiving: true,
                    signal_segments: *bars,
                    ..other
                },
                if *side == 2 { b"C" } else { b"D" },
            )
        } else {
            (other, other_label)
        };
        // Dual watch: the active VFO large, the other one quiet on one line.
        frequency(frame, active.frequency_10hz, 13);
        meter(
            frame,
            33,
            if other.receiving {
                other.signal_segments
            } else {
                active.signal_segments
            },
        );
        if let Some(message) = ui.alert() {
            centered(frame, Font::Tiny, 39, message);
        } else if active.receiving || other.receiving {
            let source = if other.receiving { other_label } else { label };
            let mut line = Line::new();
            line.push(&[b'R', b'X', b' ', source[0]]);
            if let Some(tone) = ui.heard_tone {
                let mut buf = [0; 12];
                line.push(b"   ");
                line.push(crate::tones::label(tone, &mut buf));
            }
            centered(frame, Font::Tiny, 39, line.as_slice());
        }
        let after = chip(frame, 1, 49, other_label, other.receiving);
        let (name, mut len) = vfo_name(&other);
        let value = short_frequency(other.frequency_10hz);
        while len > 0
            && after + 9 + measure(Font::Ui, &name[..len]) + measure(Font::Ui, value.as_slice())
                > 127
        {
            len -= 1;
        }
        text(frame, Font::Ui, after + 4, 48, &name[..len], true);
        right_aligned(frame, Font::Ui, 127, 48, value.as_slice());
        return;
    }

    // Keep the dial fixed when a call opens. The status strip changes in place.
    frequency(frame, active.frequency_10hz, 15);
    // Show the arrow increment unless the user is monitoring with squelch open.
    let mut details = Line::new();
    details.push(mode(active.modulation));
    details.push(b"   ");
    let mut tone_text = [0; 12];
    let mut repeater_text = [0; 24];
    if let Some(tone) = ui.heard_tone.filter(|_| active.receiving) {
        // The heard code is what a listener needs to reply on a repeater.
        details.push(crate::tones::label(tone, &mut tone_text));
    } else if active.repeater.is_set() {
        details.push(active.repeater.label(&mut repeater_text));
    } else if radio.controls.squelch == 0 {
        details.push(b"Monitor");
    } else {
        details.push(trimmed(&step_label(radio.controls.step_10hz)));
    }
    if let Some(message) = ui.alert() {
        centered(frame, Font::Tiny, 39, message);
    } else if active.repeater.is_set() || ui.heard_tone.is_some() && active.receiving {
        centered(frame, Font::Ui, 37, details.as_slice());
    } else {
        let end = chip(frame, 2, 36, mode(active.modulation), true);
        text(
            frame,
            Font::Tiny,
            end + 3,
            37,
            if radio.controls.narrow {
                b"NAR"
            } else {
                b"WIDE"
            },
            true,
        );
        let step = step_label(radio.controls.step_10hz);
        centered(frame, Font::Tiny, 37, trimmed(&step));
        if radio.controls.squelch == 0 {
            right_aligned(frame, Font::Tiny, 125, 37, b"MONITOR");
        } else {
            let mut sql = Line::new();
            sql.push(b"SQL ");
            sql.push(decimal(radio.controls.squelch.into()).as_slice());
            right_aligned(frame, Font::Tiny, 125, 37, sql.as_slice());
        }
    }
    if active.signal_segments > 0 {
        meter(frame, 48, active.signal_segments);
    }
    if ui.locked() {
        centered(
            frame,
            Font::Tiny,
            56,
            if ui.unlock_pending() {
                b"PRESS * TO UNLOCK"
            } else {
                b"LOCKED   M * TO UNLOCK"
            },
        );
        return;
    }
    for (x, key, action) in [(1, b"*", b"LIST"), (44, b"M", b"MENU"), (89, b"F", b"TUNE")] {
        let end = chip(frame, x, 55, key, true);
        text(frame, Font::Tiny, end + 3, 56, action, true);
    }
}

/// Tabular numerals to three decimals; any further non-zero digits in small type.
fn frequency(frame: &mut Framebuffer, frequency_10hz: u32, y: usize) {
    let formatted = cw_format_frequency_v1(frequency_10hz);
    let value = clean_frequency(&formatted.bytes);
    let split = value
        .iter()
        .position(|&b| b == b'.')
        .map_or(value.len(), |dot| (dot + 4).min(value.len()));
    let (major, minor) = value.split_at(split);
    let minor: &[u8] = if minor.iter().all(|&b| b == b'0') {
        b""
    } else {
        minor
    };
    let gap = if minor.is_empty() { 0 } else { 2 };
    let width = measure(Font::Big, major) + gap + measure(Font::Ui, minor);
    let x = WIDTH.saturating_sub(width) / 2;
    let after = text(frame, Font::Big, x, y, major, true);
    text(frame, Font::Ui, after - 2 + gap, y + 8, minor, true);
}

/// Eight equal segments, with a centered tick for each unfilled position.
fn meter(frame: &mut Framebuffer, y: usize, segments: u8) {
    for index in 0..8 {
        let x = 5 + index * 15;
        if index < usize::from(segments) {
            frame.fill(x, y, 13, 2, true);
        } else {
            frame.fill(x + 6, y + 1, 1, 1, true);
        }
    }
}

fn draw_entry(ui: &Ui, frame: &mut Framebuffer) {
    header(frame, b"Frequency");
    let display = ui.entry.display();
    let end = display
        .iter()
        .rposition(|&b| b != b' ')
        .map_or(0, |last| last + 1);
    let digits = &display[..end];
    let x = WIDTH.saturating_sub(measure(Font::Big, digits)) / 2;
    text(frame, Font::Big, x, 16, digits, true);
    if ui.entry.len < 6 {
        centered(frame, Font::Ui, 36, b"Enter kHz");
    } else {
        centered(
            frame,
            Font::Ui,
            36,
            if ui.entry.frequency().is_some() {
                b"MHz"
            } else {
                b"Check frequency"
            },
        );
    }
    centered(frame, Font::Tiny, 55, b"* DELETE    M TUNE");
}

fn clean_frequency(bytes: &[u8]) -> &[u8] {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    bytes[..end].trim_ascii_start()
}

/// Frequency to three decimals for list rows, for example `145.525`.
fn short_frequency(frequency_10hz: u32) -> Line {
    let formatted = cw_format_frequency_v1(frequency_10hz);
    let value = clean_frequency(&formatted.bytes);
    let end = value
        .iter()
        .position(|&b| b == b'.')
        .map_or(value.len(), |dot| (dot + 4).min(value.len()));
    let mut line = Line::new();
    line.push(&value[..end]);
    line
}

fn mode(modulation: Modulation) -> &'static [u8] {
    match modulation {
        Modulation::Fm => b"FM",
        Modulation::Am => b"AM",
        Modulation::Usb => b"USB",
    }
}

/// A small fixed buffer for composing one line of text.
struct Line {
    bytes: [u8; 32],
    len: usize,
}

impl Line {
    const fn new() -> Self {
        Self {
            bytes: [0; 32],
            len: 0,
        }
    }

    fn push(&mut self, value: &[u8]) {
        for &byte in value {
            if self.len < self.bytes.len() {
                self.bytes[self.len] = byte;
                self.len += 1;
            }
        }
    }

    fn as_slice(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

// ---------------------------------------------------------------- menu

fn menu_entry(screen: Screen) -> (&'static [u8], &'static Icon) {
    match screen {
        Screen::Channels => (b"Channels", &ICON_CHANNELS),
        Screen::Controls => (b"Tune", &ICON_CONTROLS),
        Screen::Settings => (b"Settings", &ICON_DISPLAY),
        Screen::Scan => (b"Scan", &ICON_SCAN),
        Screen::Apps => (b"Apps", &ICON_APPS),
        Screen::Banks => (b"Channel banks", &ICON_BANKS),
        Screen::Power => (b"Battery", &ICON_POWER),
        Screen::Transmit => (b"Transmit", &ICON_TX),
        Screen::Edit => (b"Edit channel", &ICON_EDIT),
        _ => unreachable!("menu entries are destination screens"),
    }
}

fn charge(ui: &Ui, percent: u8, volts: bool) -> Line {
    if volts {
        let v = u32::from(ui.power.voltage);
        if v == 0 {
            let mut l = Line::new();
            l.push(b"-- V");
            return l;
        }
        let mut l = decimal(v / 100);
        l.push(&[
            b'.',
            b'0' + (v / 10 % 10) as u8,
            b'0' + (v % 10) as u8,
            b'V',
        ]);
        l
    } else {
        let mut l = decimal(u32::from(percent.min(100)));
        l.push(b"%");
        l
    }
}

fn draw_power(ui: &Ui, frame: &mut Framebuffer, percent: u8) {
    use super::power::{MODES, SAVERS};
    let labels: [&[u8]; 6] = [
        b"Home shows",
        b"Light on RX",
        b"Battery saver",
        b"Auto off",
        b"Charge",
        b"Pack",
    ];
    let shown = |row: usize, value: usize| -> Line {
        let mut line = Line::new();
        match row {
            0 => line.push(MODES[value]),
            2 => line.push(SAVERS[value]),
            _ => {
                let minutes = u32::from(crate::saver::AUTO_OFF_MIN[value]);
                if minutes == 0 {
                    line.push(b"Off");
                } else if minutes < 60 {
                    line.push(decimal(minutes).as_slice());
                    line.push(b" min");
                } else {
                    line.push(decimal(minutes / 60).as_slice());
                    line.push(b" h");
                }
            }
        }
        line
    };
    let row = ui.power.row;
    if let Some(i) = ui.power.edit {
        let n = Ui::power_count(row);
        adjust(
            frame,
            labels[row],
            shown(row, i).as_slice(),
            shown(row, (i + 1) % n).as_slice(),
            shown(row, (i + n - 1) % n).as_slice(),
        );
        return;
    }
    let packs: [&[u8]; 5] = [
        b"1600 mAh",
        b"2200 mAh",
        b"3500 mAh",
        b"1400 mAh",
        b"2500 mAh",
    ];
    let mut charge_text = charge(ui, percent, false);
    charge_text.push(b"  ");
    charge_text.push(charge(ui, percent, true).as_slice());
    let home = shown(0, ui.power.mode);
    let saver = shown(2, usize::from(ui.power.saver));
    let auto_off = shown(3, usize::from(ui.power.auto_off));
    let rows: [(&[u8], &[u8], RowKind); 6] = [
        (labels[0], home.as_slice(), RowKind::Choice),
        (
            labels[1],
            if ui.power.wake { b"On" } else { b"Off" },
            RowKind::Switch,
        ),
        (labels[2], saver.as_slice(), RowKind::Choice),
        (labels[3], auto_off.as_slice(), RowKind::Choice),
        (labels[4], charge_text.as_slice(), RowKind::Info),
        (labels[5], packs[ui.power.pack as usize], RowKind::Info),
    ];
    settings_page(frame, b"Battery", &rows, row, None);
}

fn scan_list_label(list: u8) -> Line {
    let mut line = Line::new();
    match list {
        0 => line.push(b"Off"),
        25 => line.push(b"All"),
        n => {
            line.push(b"List ");
            line.push(decimal(u32::from(n)).as_slice());
        }
    }
    line
}

fn draw_edit(ui: &Ui, frame: &mut Framebuffer) {
    use super::editor::Mode;
    let e = &ui.editor;
    match e.mode {
        Mode::Name { saving } => {
            header(
                frame,
                if saving {
                    b"Name new channel"
                } else {
                    b"Rename channel"
                },
            );
            let mut shown = Line::new();
            shown.push(&e.name[..e.len]);
            shown.push(b"_");
            centered(frame, Font::Ui, 26, shown.as_slice());
            centered(frame, Font::Tiny, 50, b"2-9 LETTERS  UP DOWN ABC");
            centered(frame, Font::Tiny, 58, b"* DELETE    M SAVE");
            return;
        }
        Mode::ScanList(list) => {
            let n = |l: u8| scan_list_label(l);
            adjust(
                frame,
                b"Scan list",
                n(list).as_slice(),
                n((list + 1) % 26).as_slice(),
                n((list + 25) % 26).as_slice(),
            );
            return;
        }
        Mode::ConfirmDelete => {
            header(frame, b"Delete channel");
            if let Some(t) = e.target {
                let mut line = Line::new();
                line.push(b"Channel ");
                line.push(decimal(u32::from(t.id) + 1).as_slice());
                centered(frame, Font::Ui, 20, line.as_slice());
                centered(frame, Font::Ui, 32, &t.name[..t.len]);
            }
            centered(frame, Font::Tiny, 58, b"M DELETE    EXIT KEEP");
            return;
        }
        Mode::List => {}
    }
    let mut title = Line::new();
    let list = e.target.map(|t| scan_list_label(t.list));
    match e.target {
        Some(t) => {
            title.push(b"Channel ");
            title.push(decimal(u32::from(t.id) + 1).as_slice());
        }
        None => title.push(b"Frequency"),
    }
    let none: &[u8] = b"-";
    let rows: [(&[u8], &[u8], RowKind); 4] = [
        (b"Save as new channel", b">", RowKind::Link),
        (
            b"Name",
            e.target.as_ref().map_or(none, |t| &t.name[..t.len]),
            RowKind::Choice,
        ),
        (
            b"Scan list",
            list.as_ref().map_or(none, |l| l.as_slice()),
            RowKind::Choice,
        ),
        (b"Delete", b"", RowKind::Action(b"M DELETE      EXIT BACK")),
    ];
    let note: Option<&'static [u8]> = match e.result {
        Some(true) => Some(b"SAVED"),
        Some(false) if e.target.is_none() && e.row > 0 => Some(b"PICK A CHANNEL FIRST"),
        Some(false) => Some(b"NOT SAVED"),
        None if e.target.is_none() && e.row > 0 => Some(b"PICK A CHANNEL FIRST"),
        None => None,
    };
    settings_page(frame, title.as_slice(), &rows, e.row, note);
}

fn draw_sound(ui: &Ui, frame: &mut Framebuffer) {
    use super::sound::{AM_PROFILES, FM_PROFILES, SoundPage};
    let s = &ui.sound;
    let labels: [&[u8]; 4] = [b"Audio level", b"FM sound", b"AM sound", b"Noise gate"];
    let shown = |row: usize, value: usize| -> Line {
        let mut line = Line::new();
        match row {
            0 => line.push(decimal(value as u32 + 1).as_slice()),
            1 => line.push(FM_PROFILES[value]),
            2 => line.push(AM_PROFILES[value]),
            _ => line.push(if value == 1 { b"On" } else { b"Off" }),
        }
        line
    };
    if let Some(value) = s.edit {
        let n = SoundPage::count(s.row);
        adjust(
            frame,
            labels[s.row],
            shown(s.row, value).as_slice(),
            shown(s.row, (value + 1) % n).as_slice(),
            shown(s.row, (value + n - 1) % n).as_slice(),
        );
        return;
    }
    let values = [0, 1, 2, 3].map(|row| shown(row, s.value(row)));
    let rows: [(&[u8], &[u8], RowKind); 4] = [
        (labels[0], values[0].as_slice(), RowKind::Choice),
        (labels[1], values[1].as_slice(), RowKind::Choice),
        (labels[2], values[2].as_slice(), RowKind::Choice),
        (labels[3], values[3].as_slice(), RowKind::Switch),
    ];
    settings_page(frame, b"Sound", &rows, s.row, None);
}

fn draw_transmit(ui: &Ui, frame: &mut Framebuffer) {
    use super::transmit::Transmit;
    let t = &ui.transmit;
    let labels: [&[u8]; 6] = [
        b"Band",
        b"Power",
        b"Time limit",
        b"Legal limits",
        b"Roger beep",
        b"PTT mode",
    ];
    let shown = |row: usize, value: usize| -> Line {
        let mut line = Line::new();
        match row {
            0 => line.push(crate::bandplan::name(crate::bandplan::REGIONS[value])),
            1 => line.push(crate::txpower::LEVELS[value].label()),
            2 => {
                let s = u32::from(super::TIMEOUTS_S[value]);
                if s < 60 {
                    line.push(decimal(s).as_slice());
                    line.push(b" sec");
                } else {
                    line.push(decimal(s / 60).as_slice());
                    line.push(b" min");
                }
            }
            3 => line.push(if value == 0 { b"On" } else { b"Off" }),
            5 => line.push(super::transmit::MODES[value]),
            _ => line.push(if value == 1 { b"On" } else { b"Off" }),
        }
        line
    };
    if let Some(value) = t.edit {
        let n = Transmit::count(t.row);
        adjust(
            frame,
            if t.row == 5 && value == 2 {
                if t.vox_available {
                    b"Arm VOX? 10s"
                } else {
                    b"VOX unavailable"
                }
            } else if t.row == 5 && value == 1 {
                b"Tap to stop"
            } else {
                labels[t.row]
            },
            shown(t.row, value).as_slice(),
            shown(t.row, (value + 1) % n).as_slice(),
            shown(t.row, (value + n - 1) % n).as_slice(),
        );
        return;
    }
    let values = [0, 1, 2, 3, 4, 5].map(|row| shown(row, t.value(row)));
    let rows: [(&[u8], &[u8], RowKind); 6] = [
        (labels[0], values[0].as_slice(), RowKind::Choice),
        (labels[1], values[1].as_slice(), RowKind::Choice),
        (labels[2], values[2].as_slice(), RowKind::Choice),
        (labels[3], values[3].as_slice(), RowKind::Switch),
        (labels[4], values[4].as_slice(), RowKind::Switch),
        (labels[5], values[5].as_slice(), RowKind::Choice),
    ];
    // Shown whenever unlock all or limits off is in effect.
    let note: Option<&'static [u8]> = t.relaxed().then_some(b"YOUR LICENCE  YOUR RESPONSIBILITY");
    settings_page(frame, b"Transmit", &rows, t.row, note);
}

fn draw_bank(ui: &Ui, frame: &mut Framebuffer, active: u8) {
    header(frame, b"Channel bank");
    right_aligned(frame, Font::Tiny, 100, 2, &[b'1' + ui.bank, b'/', b'5']);
    let mut label = Line::new();
    label.push(b"Bank ");
    label.push(&[b'1' + ui.bank]);
    if active == ui.bank {
        label.push(b"   Active");
    }
    centered(frame, Font::Ui, 15, label.as_slice());
    let mut hint: &[u8] = b"1-5 PICK   EXIT BACK";
    if let Some(preview) = ui.preview {
        if let Some(first) = preview.first {
            let mut info = decimal(preview.count as u32);
            info.push(if preview.count == 1 {
                b" channel"
            } else {
                b" channels"
            });
            centered(frame, Font::Ui, 28, info.as_slice());
            let (name, len) = title_case(first.trimmed_name());
            let mut example = Line::new();
            example.push(&name[..len]);
            example.push(b"  ");
            example.push(short_frequency(first.frequency_10hz).as_slice());
            centered(frame, Font::Tiny, 43, example.as_slice());
            hint = b"1-5 PICK   M OPEN   EXIT";
        } else {
            centered(
                frame,
                Font::Ui,
                32,
                if preview.count == 0 {
                    b"Empty"
                } else {
                    b"Unavailable"
                },
            );
        }
    } else {
        centered(frame, Font::Ui, 32, b"Unavailable");
    }
    centered(frame, Font::Tiny, 57, hint);
}

// Three rows leave a full line of breathing room around each label.
fn nav_header(frame: &mut Framebuffer, title: &[u8], page: usize, pages: usize) {
    text(frame, Font::Tiny, 5, 2, title, true);
    for i in 0..pages {
        let x = 76 + 8 * i;
        if page == i {
            frame.fill(x, 3, 6, 3, true);
        } else {
            frame.fill(x, 4, 6, 1, true);
        }
    }
}

fn nav_row(frame: &mut Framebuffer, slot: usize, selected: bool, code: &[u8]) -> usize {
    let y = 11 + slot * 14;
    if selected {
        pill(frame, 1, y, 124, 13, true);
    }
    text(
        frame,
        Font::Ui,
        118 - measure(Font::Ui, code),
        y + 2,
        code,
        !selected,
    );
    y + 2
}

fn draw_launcher(ui: &Ui, frame: &mut Framebuffer) {
    let page = ui.launcher / 3;
    nav_header(frame, b"MENU", page, 3);
    for slot in 0..3 {
        let i = page * 3 + slot;
        let selected = i == ui.launcher;
        let y = nav_row(frame, slot, selected, &[b'1' + i as u8]);
        let (label, icon) = menu_entry(LAUNCHER[i]);
        draw_icon(frame, 7, y, icon, !selected);
        text(frame, Font::Ui, 26, y, label, !selected);
    }
    text(frame, Font::Tiny, 5, 57, b"0 A/B", true);
    centered(frame, Font::Tiny, 57, b"5 APPS");
    right_aligned(frame, Font::Tiny, 119, 57, b"* LOCK");
}

/// The install review: what is being installed, the trust warning, and progress.
fn draw_install(ui: &Ui, frame: &mut Framebuffer) {
    use super::installed::{Action, Stage};
    let Some(offer) = ui.installed.offer else { return };
    let name = &offer.name[..offer.name.iter().position(|&c| c == 0).unwrap_or(16)];
    let version = &offer.version[..offer.version.iter().position(|&c| c == 0).unwrap_or(8)];
    if let Action::Remove { fusion } = offer.action {
        header(frame, b"Remove app");
        centered(frame, Font::Ui, 13, name);
        centered(frame, Font::Tiny, 25, if fusion { b"FROM PREVIOUS FIRMWARE" } else { b"CLEARWAVE APP" });
        match offer.stage {
            Stage::Finished(true) => {
                centered(frame, Font::Ui, 36, b"Removed");
                centered(frame, Font::Tiny, 57, b"ANY KEY  APPS");
            }
            Stage::Finished(false) => {
                centered(frame, Font::Ui, 36, b"Not removed");
                centered(frame, Font::Tiny, 57, b"ANY KEY  APPS");
            }
            _ => {
                centered(frame, Font::Tiny, 36, b"ERASES THE APP AND");
                centered(frame, Font::Tiny, 43, b"ITS SETTINGS FOR GOOD");
                centered(frame, Font::Tiny, 57, b"M REMOVE    EXIT KEEP");
            }
        }
        return;
    }
    header(frame, if offer.action == Action::Update { b"Update app" } else { b"Install app" });
    centered(frame, Font::Ui, 13, name);
    let mut line = Line::new();
    if !version.is_empty() {
        line.push(b"v");
        line.push(version);
        line.push(b"  ");
    }
    line.push(decimal(offer.bytes).as_slice());
    line.push(b" bytes");
    centered(frame, Font::Tiny, 25, line.as_slice());
    match offer.stage {
        Stage::Review => {
            centered(frame, Font::Tiny, 36, b"APPS RUN WITH FULL ACCESS");
            centered(frame, Font::Tiny, 43, b"INSTALL ONLY APPS YOU TRUST");
            centered(frame, Font::Tiny, 57, b"M INSTALL    EXIT CANCEL");
        }
        Stage::Receiving { done, total } => {
            let width = (116 * done.min(total) / total.max(1)) as usize;
            frame.fill(6, 38, 116, 1, true);
            frame.fill(6, 36, width, 5, true);
            centered(frame, Font::Tiny, 57, b"INSTALLING  KEEP CABLE IN");
        }
        Stage::Finished(true) => {
            centered(frame, Font::Ui, 36, b"Installed");
            centered(frame, Font::Tiny, 57, b"ANY KEY  APPS");
        }
        Stage::Finished(false) => {
            centered(frame, Font::Ui, 36, b"Not installed");
            centered(frame, Font::Tiny, 57, b"NOTHING ELSE CHANGED");
        }
    }
}

fn draw_apps(ui: &Ui, frame: &mut Framebuffer) {
    use super::{AppInput, app_group, app_id, app_position};
    let pos = app_position(ui.app_index);
    let group = app_group(pos);
    let (start, count, offset) = ui.app_window();
    let focus = if let AppInput::First(_) = ui.app_input {
        if count == 0 {
            centered(frame, Font::Ui, 25, b"No matches");
        }
        text(frame, Font::Tiny, 5, 2, b"APP NUMBER", true);
        None
    } else {
        let title: &[u8] =
            [b"APPS / RADIO" as &[u8], b"APPS / DECODE", b"APPS / TOOLS", b"APPS / INSTALLED"][group];
        nav_header(frame, title, group, ui.app_groups());
        Some(pos)
    };
    if count > 3 {
        let thumb = (40 * 3 / count).max(4);
        frame.fill(
            127,
            11 + (40 - thumb) * offset / (count - 3),
            1,
            thumb,
            true,
        );
    }
    for slot in 0..count.min(3) {
        let i = start + offset + slot;
        let id = app_id(i);
        let code = (i + 1) as u8;
        let y = nav_row(
            frame,
            slot,
            Some(i) == focus,
            &[b'0' + code / 10, b'0' + code % 10],
        );
        text(frame, Font::Ui, 8, y, ui.app_label(id), Some(i) != focus);
        if id < super::APP_COUNT && !super::is_tool(id) && ui.parked[super::app_slot(id)].is_some() {
            frame.fill(96, y + 3, 3, 3, Some(i) != focus);
        }
    }
    match ui.app_input {
        AppInput::Browsing => {
            text(frame, Font::Tiny, 5, 57, b"* GROUP", true);
            right_aligned(frame, Font::Tiny, 119, 57, b"M OPEN");
        }
        AppInput::First(d) => {
            text(frame, Font::Tiny, 5, 57, b"OPEN", true);
            text(frame, Font::Ui, 27, 55, &[b'0' + d], true);
            frame.fill(35, 62, 6, 1, true);
            right_aligned(frame, Font::Tiny, 119, 57, b"EXIT CANCEL");
        }
        AppInput::Invalid => centered(frame, Font::Tiny, 57, b"NO SUCH APP   TRY AGAIN"),
    }
}

// ---------------------------------------------------------------- lists

/// Scroll window and a slim scrollbar. Returns the first visible row and the
/// right edge for row content.
fn list(frame: &mut Framebuffer, selected: usize, count: usize) -> (usize, usize) {
    let first = selected
        .saturating_sub(LIST_ROWS / 2)
        .min(count.saturating_sub(LIST_ROWS));
    if count <= LIST_ROWS {
        return (first, WIDTH);
    }
    let track = LIST_ROWS * ROW - 1;
    let thumb = (track * LIST_ROWS / count).max(5);
    let offset = (track - thumb) * first / (count - LIST_ROWS);
    frame.fill(127, TOP + offset, 1, thumb, true);
    (first, WIDTH - 3)
}

/// Draws the row background and returns the ink for its text.
fn row(frame: &mut Framebuffer, y: usize, right: usize, selected: bool) -> bool {
    if selected {
        pill(frame, 0, y, right, ROW, true);
    }
    !selected
}

fn draw_channels(ui: &Ui, frame: &mut Framebuffer, channels: &(impl ChannelCatalog + ?Sized)) {
    if ui.entry.len > 0 {
        header(frame, b"Channel number");
        let mut number = [b'0'; 4];
        for (i, d) in ui.entry.digits[..ui.entry.len].iter().enumerate() {
            number[i] += d;
        }
        centered(frame, Font::Big, 16, &number[..ui.entry.len]);
        let name = ui.entered_channel(channels);
        if let Some(channel) = name {
            let (label, len) = title_case(channel.trimmed_name());
            centered(frame, Font::Ui, 37, &label[..len]);
        } else {
            centered(frame, Font::Ui, 37, b"No match yet");
        }
        centered(frame, Font::Tiny, 56, b"* DELETE    M TUNE");
        return;
    }
    header(
        frame,
        if ui.favorite_index.is_some() {
            b"Favorites"
        } else if ui.showing_recent() {
            b"Recent"
        } else {
            b"Channels"
        },
    );
    let count = if ui.favorite_index.is_some() {
        ui.scan.fav_len
    } else if ui.showing_recent() {
        ui.recent_len
    } else {
        channels.count()
    };
    if count == 0 {
        centered(frame, Font::Ui, 26, b"No channels yet");
        centered(frame, Font::Ui, 38, b"EXIT to go back");
        return;
    }
    let selected = ui
        .favorite_index
        .or(ui.recent_index)
        .unwrap_or_else(|| ui.channel_index(count));
    let (first, right) = list(frame, selected, count);
    for index in first..(first + LIST_ROWS).min(count) {
        let Some(channel) = channels.get(ui.visible_rank(index)) else {
            continue;
        };
        let y = TOP + (index - first) * ROW;
        let ink = row(frame, y, right, index == selected);
        if index == selected {
            let mut digits = [0; 5];
            let mut number = u32::from(channel.id) + 1;
            let mut start = digits.len();
            while number != 0 {
                start -= 1;
                digits[start] = b'0' + (number % 10) as u8;
                number /= 10;
            }
            right_aligned(frame, Font::Tiny, 98, 2, &digits[start..]);
            if ui.scan.favorites[..ui.scan.fav_len].contains(&(ui.visible_rank(index) as u16)) {
                chip(frame, 60, 1, b"*", true);
            }
        }
        let value = short_frequency(channel.frequency_10hz);
        let value_x = right - 4 - measure(Font::Ui, value.as_slice());
        text(frame, Font::Ui, value_x, y + 1, value.as_slice(), ink);
        let name = channel.trimmed_name();
        let (name, mut len) = title_case(if name.is_empty() { b"Channel" } else { name });
        while len > 0 && 4 + measure(Font::Ui, &name[..len]) + 6 > value_x {
            len -= 1;
        }
        text(frame, Font::Ui, 4, y + 1, &name[..len], ink);
    }
    centered(
        frame,
        Font::Tiny,
        58,
        if ui.scan.fav_len == ui.scan.favorites.len()
            && !ui
                .scan
                .favorites
                .contains(&(ui.visible_rank(selected) as u16))
        {
            b"FAVORITES FULL   M TUNE"
        } else if ui.favorite_index.is_some() {
            b"SIDE UNPIN   * ALL"
        } else if ui.showing_recent() && ui.scan.fav_len > 0 {
            b"M LISTEN    * FAVORITES"
        } else if ui.showing_recent() {
            b"M LISTEN    * ALL"
        } else if ui.recent_len > 1 || ui.scan.fav_len > 0 {
            b"M TUNE  SIDE PIN  * MORE"
        } else {
            b"M LISTEN    0-9 FIND"
        },
    );
}

/// A label on the left and a value on the right.
fn setting_row(frame: &mut Framebuffer, index: usize, selected: bool, label: &[u8], value: &[u8]) {
    setting_row_in(frame, index, selected, label, value, WIDTH);
}

fn setting_row_in(
    frame: &mut Framebuffer,
    index: usize,
    selected: bool,
    label: &[u8],
    value: &[u8],
    right: usize,
) {
    let y = TOP + index * ROW;
    let ink = row(frame, y, right, selected);
    text(frame, Font::Ui, 4, y + 1, label, ink);
    let value_x = right.min(124) - measure(Font::Ui, value);
    text(frame, Font::Ui, value_x, y + 1, value, ink);
}

/// How M behaves on a settings row. Every settings page uses the same rule:
/// two-way settings switch in place, longer lists open the focused editor,
/// links open a page, and information rows only show a value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowKind {
    Choice,
    Switch,
    Link,
    Info,
    Action(&'static [u8]),
}

/// A scrolling settings page: header, rows and the one shared hint.
fn settings_page(
    frame: &mut Framebuffer,
    title: &[u8],
    rows: &[(&[u8], &[u8], RowKind)],
    selected: usize,
    note: Option<&'static [u8]>,
) {
    header(frame, title);
    if selected < rows.len() {
        let mut page = decimal(selected as u32 + 1);
        page.push(b"/");
        page.push(decimal(rows.len() as u32).as_slice());
        right_aligned(frame, Font::Tiny, 100, 2, page.as_slice());
    }
    let (first, right) = if rows.len() == super::DISPLAY_ROWS {
        ((selected / 4) * 4, WIDTH)
    } else {
        list(frame, selected, rows.len())
    };
    // Leave one pixel between the selection and the scrollbar.
    let right = if right < WIDTH { WIDTH - 2 } else { WIDTH };
    for (slot, i) in (first..(first + LIST_ROWS).min(rows.len())).enumerate() {
        let (label, value, _) = rows[i];
        setting_row_in(frame, slot, i == selected, label, value, right);
    }
    let hint: &[u8] = note.unwrap_or(match rows[selected.min(rows.len() - 1)].2 {
        RowKind::Choice => b"M CHANGE      EXIT BACK",
        RowKind::Switch => b"M SWITCH      EXIT BACK",
        RowKind::Link => b"M OPEN        EXIT BACK",
        RowKind::Info => b"EXIT BACK",
        RowKind::Action(hint) => hint,
    });
    centered(frame, Font::Tiny, 58, hint);
}

fn draw_controls(ui: &Ui, frame: &mut Framebuffer, controls: RadioControls) {
    let controls = ui.draft.unwrap_or(controls);
    let squelch_digit = [b'0' + controls.squelch.min(9)];
    let squelch: &[u8] = if controls.squelch == 0 {
        b"Open"
    } else {
        &squelch_digit
    };
    let step = step_label(controls.step_10hz);
    let rows: [(&[u8], &[u8]); 4] = [
        (b"Squelch", squelch),
        (b"Step", trimmed(&step)),
        (
            b"Bandwidth",
            if controls.narrow { b"Narrow" } else { b"Wide" },
        ),
        (b"Mode", mode(controls.modulation)),
    ];
    if ui.draft.is_some() {
        let (label, value) = rows[ui.control_row];
        let above = controls.adjusted(ui.control_row, true);
        let below = controls.adjusted(ui.control_row, false);
        let name = |c: RadioControls| {
            let mut line = Line::new();
            if c != controls {
                match ui.control_row {
                    0 if c.squelch == 0 => line.push(b"Open"),
                    0 => line.push(&[b'0' + c.squelch]),
                    1 => line.push(trimmed(&step_label(c.step_10hz))),
                    _ => line.push(mode(c.modulation)),
                }
            }
            line
        };
        adjust(
            frame,
            label,
            value,
            name(above).as_slice(),
            name(below).as_slice(),
        );
        return;
    }
    let kinds = [
        RowKind::Choice,
        RowKind::Choice,
        RowKind::Switch,
        RowKind::Choice,
    ];
    let rows = [0, 1, 2, 3].map(|i| (rows[i].0, rows[i].1, kinds[i]));
    // Squelch also takes a digit directly: 0 opens, 1-9 set the level.
    let note: Option<&'static [u8]> =
        (ui.control_row == 0).then_some(b"0-9 SQL  * SOUND  SIDE 1 STEP");
    settings_page(frame, b"Tune", &rows, ui.control_row, note);
}

fn adjust(frame: &mut Framebuffer, label: &[u8], value: &[u8], up: &[u8], down: &[u8]) {
    header(frame, label);
    for (y, option) in [(12, up), (43, down)] {
        if !option.is_empty() {
            centered(frame, Font::Ui, y, option);
            for n in 0..3 {
                frame.fill(
                    13 - n,
                    y + if y == 12 { 2 + n } else { 5 - n },
                    2 * n + 1,
                    1,
                    true,
                );
            }
        }
    }
    pill(frame, 4, 23, 120, 16, true);
    text(
        frame,
        Font::Ui,
        (WIDTH - measure(Font::Ui, value)) / 2,
        27,
        value,
        false,
    );
    centered(
        frame,
        Font::Tiny,
        57,
        if label == b"Scan resume" {
            b"1 WAIT   2 TIMER   3 STOP"
        } else {
            b"M APPLY    EXIT CANCEL"
        },
    );
}

fn resume_value(index: usize, detail: bool) -> Line {
    let mut line = Line::new();
    match index {
        0 => line.push(if detail { b"After signal" } else { b"Next" }),
        super::scan::STOP => line.push(if detail { b"Stop on signal" } else { b"Stop" }),
        1..=80 => {
            if detail {
                line.push(b"After ");
            }
            line.push(decimal((index / 4) as u32).as_slice());
            line.push(match index % 4 {
                1 => b".25",
                2 => b".5",
                3 => b".75",
                _ => b"",
            });
            line.push(b" sec");
        }
        _ => {
            line.push(if detail { b"Timer " } else { b"T " });
            line.push(decimal(((index - 80) * 5) as u32).as_slice());
            line.push(b" sec");
        }
    }
    line
}

fn timer_label(index: usize, light: bool) -> Line {
    let mut line = Line::new();
    if index == 0 {
        line.push(b"Off");
    } else if light && index == 61 {
        line.push(b"Always");
    } else {
        let seconds = index as u32 * if light { 5 } else { 15 };
        if seconds > 60 && seconds.is_multiple_of(60) {
            line.push(decimal(seconds / 60).as_slice());
            line.push(b" min");
        } else {
            line.push(decimal(seconds).as_slice());
            line.push(b" sec");
        }
    }
    line
}

fn adjust_timer(frame: &mut Framebuffer, label: &[u8], i: usize, light: bool) {
    let n = if light {
        super::scan::LIGHT_COUNT
    } else {
        super::keys::LOCK_COUNT
    };
    adjust(
        frame,
        label,
        timer_label(i, light).as_slice(),
        timer_label((i + 1) % n, light).as_slice(),
        timer_label((i + n - 1) % n, light).as_slice(),
    );
}

fn draw_keys(ui: &Ui, frame: &mut Framebuffer) {
    use super::keys::ACTIONS;
    let names: [&[u8]; 4] = [b"Auto lock", b"Upper key", b"Lower key", b"Lock now"];
    let row = ui.settings_row;
    if let Some(i) = ui.keys.edit {
        if row == 0 {
            adjust_timer(frame, names[row], i, false);
            return;
        }
        let values = &ACTIONS;
        let n = values.len();
        adjust(
            frame,
            names[row],
            values[i],
            values[(i + 1) % n],
            values[(i + n - 1) % n],
        );
        return;
    }
    let [delay, upper, lower] = ui.keys.values;
    let delay = timer_label(delay, false);
    let rows: [(&[u8], &[u8], RowKind); 4] = [
        (names[0], delay.as_slice(), RowKind::Choice),
        (names[1], ACTIONS[upper], RowKind::Choice),
        (names[2], ACTIONS[lower], RowKind::Choice),
        (
            names[3],
            b"M *",
            RowKind::Action(b"M LOCK        EXIT BACK"),
        ),
    ];
    settings_page(frame, b"Keys", &rows, row, None);
}

pub(crate) const WATCH: [&[u8]; 3] = [b"Single", b"Dual", b"Full"];

fn draw_settings(ui: &Ui, frame: &mut Framebuffer) {
    if ui.key_settings() {
        draw_keys(ui, frame);
        return;
    }
    let light = timer_label(ui.scan.light, true);
    use super::scan::RESUME_COUNT;
    if let Some(i) = ui.scan.option {
        use super::row;
        match ui.settings_row {
            row::WATCH => {
                let n = ui.watch_choices();
                adjust(
                    frame,
                    b"Watch",
                    WATCH[i],
                    WATCH[(i + 1) % n],
                    WATCH[(i + n - 1) % n],
                );
            }
            row::LIGHT => adjust_timer(frame, b"Backlight", i, true),
            row::BRIGHTNESS => {
                let n = super::BRIGHTNESS_STEPS;
                let step = |v: usize| decimal(v as u32 + 1);
                adjust(
                    frame,
                    b"Brightness",
                    step(i).as_slice(),
                    step((i + 1) % n).as_slice(),
                    step((i + n - 1) % n).as_slice(),
                );
            }
            _ => adjust(
                frame,
                b"Scan resume",
                resume_value(i, true).as_slice(),
                resume_value((i + 1) % RESUME_COUNT, true).as_slice(),
                resume_value((i + RESUME_COUNT - 1) % RESUME_COUNT, true).as_slice(),
            ),
        }
        return;
    }
    let resume = resume_value(ui.scan.resume, false);
    let region = crate::bandplan::name(ui.tx_plan().region);
    let brightness = decimal(u32::from(ui.brightness()));
    let rows: [(&[u8], &[u8], RowKind); 12] = [
        (b"Watch", WATCH[ui.watch_index()], RowKind::Choice),
        (
            b"Screen",
            if ui.settings.inverted {
                b"Inverted"
            } else {
                b"Normal"
            },
            RowKind::Switch,
        ),
        (b"Backlight", light.as_slice(), RowKind::Choice),
        (b"Brightness", brightness.as_slice(), RowKind::Choice),
        (b"Scan resume", resume.as_slice(), RowKind::Choice),
        (
            b"Scan speed",
            if ui.scan.fast { b"Fast" } else { b"Normal" },
            RowKind::Switch,
        ),
        (b"Sound", b">", RowKind::Link),
        (b"Keys", b">", RowKind::Link),
        (b"Battery", b">", RowKind::Link),
        (b"Transmit", region, RowKind::Link),
        (b"Channel bank", b">", RowKind::Link),
        (b"About", b">", RowKind::Link),
    ];
    let title: &[u8] = match ui.settings_row {
        0..=3 => b"Display",
        4..=7 => b"Radio",
        _ => b"System",
    };
    settings_page(
        frame,
        title,
        &rows,
        ui.settings_row,
        Some(b"M SELECT    SIDE 1 NEXT PAGE"),
    );
}

fn trimmed(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())]
}

/// Format a 10 Hz step in kHz, for example `6.25 kHz`, `9 kHz` or `100 kHz`.
pub(crate) fn step_label(step_10hz: u32) -> [u8; 12] {
    let mut out = [0; 12];
    let mut len = 0;
    let mut push = |byte: u8| {
        if len < out.len() {
            out[len] = byte;
            len += 1;
        }
    };
    let khz = step_10hz / 100;
    let frac = step_10hz % 100;
    let mut digits = [0u8; 5];
    let mut count = 0;
    let mut value = khz;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 || count == digits.len() {
            break;
        }
    }
    for &digit in digits[..count].iter().rev() {
        push(digit);
    }
    if frac != 0 {
        push(b'.');
        push(b'0' + (frac / 10) as u8);
        if !frac.is_multiple_of(10) {
            push(b'0' + (frac % 10) as u8);
        }
    }
    for &byte in b" kHz" {
        push(byte);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{step_label, title_case};

    #[test]
    fn step_labels_drop_trailing_zeros() {
        for (step, label) in [
            (250, "2.5 kHz"),
            (625, "6.25 kHz"),
            (833, "8.33 kHz"),
            (900, "9 kHz"),
            (1250, "12.5 kHz"),
            (10000, "100 kHz"),
        ] {
            let bytes = step_label(step);
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            assert_eq!(&bytes[..end], label.as_bytes());
        }
    }

    #[test]
    fn names_are_title_cased() {
        let (name, len) = title_case(b"RIDGE 2M-NORTH");
        assert_eq!(&name[..len], b"Ridge 2m-North");
    }
}

fn list_name(n: u8, channels: &(impl ChannelCatalog + ?Sized)) -> Line {
    let mut line = Line::new();
    line.push(match n {
        27 => b"Favorites",
        25 => b"All",
        26 => b"Mix",
        _ => {
            let name = channels.list_label(n);
            let len = name.iter().take_while(|c| c.is_ascii_graphic()).count();
            if len > 0 {
                line.push(&name[..len]);
                line.push(b" ");
            } else {
                line.push(b"List ");
            }
            line.push(&[b'0' + n / 10, b'0' + n % 10]);
            return line;
        }
    });
    line
}

fn draw_scan(
    ui: &Ui,
    frame: &mut Framebuffer,
    radio: RadioView<'_>,
    channels: &(impl ChannelCatalog + ?Sized),
) {
    let scan = &ui.scan;
    if let Some(i) = scan.option {
        let label = |n| {
            let mut l = list_name(n, channels);
            l.push(b"  ");
            l.push(decimal(scan.size(channels, n) as u32).as_slice());
            l
        };
        let n = i as u8 + 1;
        adjust(
            frame,
            b"Channel list",
            label(n).as_slice(),
            label(scan.next_list(channels, n, true)).as_slice(),
            label(scan.next_list(channels, n, false)).as_slice(),
        );
        return;
    }
    if ui.screen == Screen::Range {
        header(
            frame,
            if scan.lower.is_some() {
                b"Upper limit"
            } else {
                b"Lower limit"
            },
        );
        centered(frame, Font::Big, 17, ui.entry.display().trim_ascii());
        centered(
            frame,
            Font::Ui,
            38,
            if scan.error { b"Check range" } else { b"MHz" },
        );
        centered(frame, Font::Tiny, 56, b"* DELETE    M NEXT");
        return;
    }
    if ui.scanning() {
        let vfo = if radio.active_b {
            radio.vfo_b.unwrap_or(radio.vfo_a)
        } else {
            radio.vfo_a
        };
        header(
            frame,
            if vfo.receiving {
                b"Listening"
            } else if scan.held {
                b"Resuming"
            } else {
                b"Scanning"
            },
        );
        if let Some(pin) = scan.checking {
            right_aligned(
                frame,
                Font::Tiny,
                100,
                2,
                if pin == 0 {
                    b"PRIORITY 1"
                } else {
                    b"PRIORITY 2"
                },
            );
        } else if scan.row == 0 {
            right_aligned(
                frame,
                Font::Tiny,
                100,
                2,
                list_name(scan.list, channels).as_slice(),
            );
        }
        frequency(frame, vfo.frequency_10hz, 16);
        let (name, len) = vfo_name(&vfo);
        centered(
            frame,
            Font::Ui,
            37,
            if scan.row == 0 || scan.checking.is_some() {
                &name[..len]
            } else if scan.up {
                b"Up"
            } else {
                b"Down"
            },
        );
        frame.fill(
            4,
            49,
            scan.progress(if scan.list == 27 {
                scan.fav_len
            } else {
                channels.count()
            }),
            1,
            true,
        );
        let hint: &[u8] = if scan.error {
            b"CANNOT SKIP    EXIT RETURN"
        } else if scan.skip_count > 0 {
            b"* SKIP   0 UNDO   M KEEP"
        } else if scan.row == 0 {
            b"* SKIP   1 LIST   M KEEP"
        } else {
            b"* SKIP   M KEEP   EXIT BACK"
        };
        centered(frame, Font::Tiny, 56, hint);
        return;
    }
    header(
        frame,
        if scan.interrupted {
            b"Resume scan?"
        } else {
            b"Scan"
        },
    );
    if !scan.interrupted && scan.fav_len > 0 {
        chip(frame, 42, 1, b"2", true);
        right_aligned(
            frame,
            Font::Tiny,
            100,
            2,
            match scan.priority {
                1 => b"PRIORITY 1",
                2 => b"PRIORITY 1+2",
                _ => b"PRIORITY OFF",
            },
        );
    }
    setting_row(
        frame,
        0,
        scan.row == 0,
        b"Channels",
        list_name(scan.list, channels).as_slice(),
    );
    for (i, (lo, hi)) in super::scan::RANGES.into_iter().enumerate() {
        let mut line = short_frequency(lo);
        line.push(b" - ");
        line.push(short_frequency(hi).as_slice());
        setting_row(
            frame,
            i + 1,
            scan.row == i + 1,
            if i == 0 { b"VHF" } else { b"UHF" },
            line.as_slice(),
        );
    }
    if let Some((lo, hi)) = scan.custom {
        setting_row(
            frame,
            3,
            scan.row == 3,
            short_frequency(lo).as_slice(),
            short_frequency(hi).as_slice(),
        );
    } else {
        setting_row(frame, 3, scan.row == 3, b"Custom range", b">");
    }
    let hint: &[u8] = match scan.row {
        _ if scan.interrupted => b"M RESUME    EXIT CANCEL",
        _ if scan.error => b"NO CHANNELS    * LIST",
        0 => b"M START    * LIST",
        3 if scan.custom.is_none() => b"M SET LIMITS",
        3 => b"M START    * EDIT",
        _ => b"M START    EXIT BACK",
    };
    centered(frame, Font::Tiny, 58, hint);
}

fn elapsed(ms: u32) -> Line {
    let seconds = ms / 1000;
    let (value, unit) = if seconds < 60 {
        (seconds, b's')
    } else if seconds < 3600 {
        (seconds / 60, b'm')
    } else {
        (seconds / 3600, b'h')
    };
    let mut line = decimal(value);
    line.push(&[unit]);
    line
}

fn decimal(mut value: u32) -> Line {
    let mut digits = [0; 5];
    let mut start = digits.len();
    loop {
        start -= 1;
        digits[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let mut line = Line::new();
    line.push(&digits[start..]);
    line
}

fn draw_heard(ui: &Ui, frame: &mut Framebuffer, channels: &(impl ChannelCatalog + ?Sized)) {
    let d = &ui.discovery;
    header(frame, b"Last heard");
    right_aligned(
        frame,
        Font::Tiny,
        100,
        2,
        super::discovery::FILTERS[d.filter],
    );
    if d.clearing {
        centered(frame, Font::Ui, 24, b"Clear history?");
        centered(frame, Font::Tiny, 44, b"M CLEAR    EXIT CANCEL");
        return;
    }
    let count = d.visible().count();
    if count == 0 && d.count > 0 {
        centered(frame, Font::Ui, 24, b"No matches");
        centered(frame, Font::Tiny, 44, b"* CHANGE FILTER");
        return;
    }
    if d.count == 0 {
        centered(frame, Font::Ui, 24, b"No activity yet");
        centered(frame, Font::Tiny, 43, b"TRY A CHANNEL SCAN");
        return;
    }
    let first = d.selected.saturating_sub(1).min(count.saturating_sub(3));
    for (i, h) in d.visible().enumerate().skip(first).take(3) {
        let y = 12 + (i - first) * 11;
        let ink = row(frame, y, WIDTH, i == d.selected);
        let mut name = short_frequency(h.freq);
        if let Some(ch) = h.channel.and_then(|id| channels.by_id(id)) {
            let (label, len) = title_case(ch.trimmed_name());
            if len > 0 {
                name = Line::new();
                name.push(&label[..len]);
            }
        }
        let age = if h.previous {
            let mut label = Line::new();
            label.push(b"Previous");
            label
        } else {
            elapsed(ui.now.wrapping_sub(h.last))
        };
        let x = 124 - measure(Font::Ui, age.as_slice());
        while name.len > 0 && measure(Font::Ui, name.as_slice()) + 10 > x {
            name.len -= 1;
        }
        text(frame, Font::Ui, 4, y + 1, name.as_slice(), ink);
        text(frame, Font::Ui, x, y + 1, age.as_slice(), ink);
    }
    let Some(h) = d.visible().nth(d.selected) else {
        return;
    };
    let mut info = short_frequency(h.freq);
    info.push(b"   ");
    info.push(elapsed(h.last.wrapping_sub(h.start)).as_slice());
    info.push(b"   ");
    info.push(&[b'0' + h.peak, b'/', b'8']);
    centered(frame, Font::Tiny, 47, info.as_slice());
    centered(frame, Font::Tiny, 57, b"* FILTER   M LISTEN   0 CLEAR");
}

fn draw_spectrum(ui: &Ui, frame: &mut Framebuffer) {
    let d = &ui.discovery;
    let mut title = Line::new();
    title.push(if d.frozen {
        b"Hold "
    } else if d.peaks {
        b"Max "
    } else {
        b"Live "
    });
    title.push(super::discovery::LABELS[d.spacing]);
    header(frame, title.as_slice());
    let formatted = cw_format_frequency_v1(d.frequency(d.cursor));
    right_aligned(frame, Font::Tiny, 100, 2, clean_frequency(&formatted.bytes));
    for (i, &bars) in d.levels.iter().enumerate() {
        let x = 2 + 4 * i;
        let height = 1 + usize::from(bars) * 4;
        frame.fill(x, 46 - height, 3, height, true);
        if !d.frozen && i == d.probe {
            frame.fill(x, 11, 3, 1, true);
        }
        if i == d.cursor {
            for n in 0..3 {
                frame.fill(x + 1 - n, 48 + n, 2 * n + 1, 1, true);
            }
        }
    }
    centered(
        frame,
        Font::Tiny,
        57,
        if d.frozen {
            b"* LIVE   M TUNE   EXIT BACK"
        } else {
            b"1 STEP   2 MAX   * PEAK   M TUNE"
        },
    );
}

impl Ui {
    /// Virtual transmitter presentation. Never used to assert a hardware state.
    /// A short full-screen message while the radio is busy, such as saving.
    pub fn render_message(&self, frame: &mut Framebuffer, title: &[u8], text: &[u8]) {
        frame.clear();
        header(frame, title);
        centered(frame, Font::Ui, 28, text);
        if self.settings.inverted {
            frame.invert();
        }
    }

    /// Full-screen transmit status while PTT is held: elapsed time and power,
    /// the time limit, or why transmission is not allowed.
    pub fn render_tx(
        &self,
        frame: &mut Framebuffer,
        state: crate::ptt::State,
        freq: u32,
        power: &[u8],
        refusal: &[u8],
        tone: bool,
    ) {
        use crate::ptt::State::*;
        frame.clear();
        let transmitting = matches!(state, Active(_));
        header(
            frame,
            if transmitting {
                b"Transmitting"
            } else {
                b"Not transmitting"
            },
        );
        frequency(frame, freq, 16);
        let mut line = Line::new();
        match state {
            Active(_) if tone => {
                line.push(b"1750 Hz    ");
                line.push(power);
            }
            Active(seconds) => {
                // Count down the last ten seconds before the time limit.
                let left = self.tx_plan().timeout_ms / 1000
                    - seconds.min(self.tx_plan().timeout_ms / 1000);
                if left <= 10 {
                    line.push(decimal(left).as_slice());
                    line.push(b" s left    ");
                } else {
                    line.push(b"TX  ");
                    line.push(decimal(seconds).as_slice());
                    line.push(b" s    ");
                }
                line.push(power);
            }
            TimedOut => line.push(b"Time limit reached"),
            ReleaseRequired => line.push(b"Release PTT first"),
            _ => line.push(refusal),
        }
        centered(frame, Font::Ui, 38, line.as_slice());
        if let Active(seconds) = state {
            let total = self.tx_plan().timeout_ms / 1000;
            let remaining = total.saturating_sub(seconds);
            frame.fill(0, 49, (128 * remaining / total.max(1)) as usize, 2, true);
        }
        centered(
            frame,
            Font::Tiny,
            56,
            match self.transmit.mode {
                1 => b"TAP PTT OR EXIT TO STOP",
                2 => b"VOX   EXIT DISARM",
                _ => b"RELEASE PTT TO LISTEN",
            },
        );
        if self.settings.inverted {
            frame.invert();
        }
    }

    pub fn render_virtual_ptt(&self, frame: &mut Framebuffer, state: crate::ptt::State, freq: u32) {
        use crate::ptt::State::*;
        frame.clear();
        header(frame, b"PTT preview");
        frequency(frame, freq, 16);
        let mut line = Line::new();
        match state {
            Active(seconds) => {
                line.push(b"Sim TX  ");
                line.push(decimal(seconds).as_slice());
                line.push(b" sec");
            }
            TimedOut => line.push(b"Time limit"),
            _ => line.push(b"Unavailable"),
        }
        centered(frame, Font::Ui, 38, line.as_slice());
        centered(frame, Font::Tiny, 56, b"RELEASE TO LISTEN");
        if self.settings.inverted {
            frame.invert();
        }
    }
}

fn draw_instrument(ui: &Ui, frame: &mut Framebuffer, radio: RadioView<'_>) {
    let d = &ui.instruments;
    header(frame, super::app_name(ui.app_index));
    let freq = if radio.active_b {
        radio.vfo_b.unwrap_or(radio.vfo_a)
    } else {
        radio.vfo_a
    };
    right_aligned(
        frame,
        Font::Tiny,
        100,
        2,
        short_frequency(freq.frequency_10hz).as_slice(),
    );
    if ui.app_index == 6 {
        for (i, &bars) in d.history.iter().enumerate() {
            // Zoom the top 96 RSSI units around the strongest reading.
            let h = 1 + usize::from(bars.saturating_sub(d.peak.max(120) - 96).min(96)) / 4;
            frame.fill(4 + i * 2, 39 - h, 1, h, true);
        }
        let mut line = Line::new();
        line.push(b"RSSI ");
        line.push(decimal(d.history[59].into()).as_slice());
        line.push(b"   PEAK ");
        line.push(decimal(d.peak.into()).as_slice());
        centered(frame, Font::Tiny, 43, line.as_slice());
    } else {
        if d.len == 0 {
            centered(
                frame,
                Font::Ui,
                22,
                if d.paused { b"Paused" } else { b"Listening..." },
            );
        }
        for (i, line) in d.text[..d.len].chunks(20).enumerate() {
            text(frame, Font::Ui, 3, 12 + 10 * i, line, true);
        }
        if ui.app_index == 7 {
            let mut line = decimal(d.wpm as u32);
            line.push(b" WPM   UP DOWN   700 HZ");
            centered(frame, Font::Tiny, 46, line.as_slice());
        }
    }
    centered(
        frame,
        Font::Tiny,
        57,
        if d.paused {
            b"M LIVE    * RESET   EXIT BACK"
        } else {
            b"M HOLD    * RESET   EXIT BACK"
        },
    );
}

fn draw_lab(ui: &Ui, frame: &mut Framebuffer, radio: RadioView<'_>) {
    use super::lab::Page;
    let lab = &ui.lab;
    match lab.page {
        Page::Closed => {
            header(frame, b"Lab link");
            centered(frame, Font::Ui, 17, b"Allow RX control?");
            centered(frame, Font::Tiny, 32, b"60 SEC IDLE TIMEOUT");
            centered(frame, Font::Tiny, 56, b"M LINK    EXIT BACK");
        }
        Page::Linked => {
            header(frame, b"Lab linked");
            let active = if radio.active_b {
                radio.vfo_b.unwrap_or(radio.vfo_a)
            } else {
                radio.vfo_a
            };
            frequency(frame, active.frequency_10hz, 17);
            meter(frame, 40, active.signal_segments);
            centered(frame, Font::Tiny, 56, b"RX CONTROL     EXIT STOP");
        }
    }
}
