// SPDX-License-Identifier: Apache-2.0
//! CHIRP sees Fusion v7.0.0's settings block at logical 0xA000..0xA178, as
//! described by Fusion's `f4hwn.chirp.v7.0.0.py`. ClearWave keeps its own
//! settings in the journal, so this module translates in both directions:
//! reads show ClearWave's live values in Fusion's encoding, and after an
//! upload the fields ClearWave supports are applied from the written block.
//!
//! Transmit settings (band profile, power, time limit, legal limits, PTT mode
//! and roger beep) stay radio-only: they are shown as stored and never
//! applied from a cable. Every other Fusion field is kept as written, so a
//! return to Fusion finds it, but has no effect on ClearWave.
use super::Ui;

/// First and one-past-last logical address of Fusion's settings block.
pub const SETTINGS: u16 = 0xA000;
pub const SETTINGS_END: u16 = 0xA178;
pub const SETTINGS_LEN: usize = (SETTINGS_END - SETTINGS) as usize;

// Offsets into the settings block (the driver's `#seekto 0x00A000` layout).
const RX_PROFILES: usize = 0x00; // set_rxa_am:4 (high), set_rxa_fm:4 (low)
const SQUELCH: usize = 0x01;
const BRIGHTNESS: usize = 0x08; // backlight_min:4 (high), backlight_max:4 (low)
const BATTERY_SAVE: usize = 0x0B;
const DUAL_WATCH: usize = 0x0C;
const BACKLIGHT: usize = 0x0D;
const NFM: usize = 0x0E;
const SCAN_RESUME: usize = 0xAD;
const AUTO_LOCK: usize = 0xAE;
const BATTERY_TYPE: usize = 0xC4;
const DISPLAY: usize = 0x157; // backlight on TX/RX:2, AM fix, mic bar, battery text:2, DTMF, -
const AUTO_OFF: usize = 0x15C; // set_off_tmr:7 (minutes, high bits), set_tmr:1
const SCREEN: usize = 0x15D; // set_gui, set_met, -, set_inv, contrast:4
const SCAN_SPEED: usize = 0x15F; // set_pwr:4, set_sav:2, set_scn:1 (0 = FAST), set_ptt:1

/// What changed when a CHIRP upload was applied.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Applied {
    pub squelch: u8,
    /// Any setting ClearWave uses changed.
    pub changed: bool,
}

fn minutes_to_auto_off(minutes: u8) -> u8 {
    // The closest ClearWave choice that is not longer than asked for.
    let minutes = u16::from(minutes);
    crate::saver::AUTO_OFF_MIN
        .iter()
        .rposition(|&m| m <= minutes)
        .unwrap_or(0) as u8
}

impl Ui {
    /// Rewrite the bytes of a CHIRP read at `offset` that fall in the settings
    /// block, so CHIRP shows what the radio is really using.
    pub fn chirp_overlay(&self, squelch: u8, offset: u16, data: &mut [u8]) {
        let start = usize::from(offset);
        let block = usize::from(SETTINGS);
        let mut put = |at: usize, keep: u8, value: u8| {
            let Some(i) = (block + at).checked_sub(start) else { return };
            if let Some(byte) = data.get_mut(i) {
                *byte = (*byte & keep) | (value & !keep);
            }
        };
        put(RX_PROFILES, 0, self.sound.am << 4 | (self.sound.fm & 15));
        put(SQUELCH, 0, squelch);
        put(BRIGHTNESS, 0xF0, self.brightness.min(10));
        put(BATTERY_SAVE, 0, self.power.saver);
        put(DUAL_WATCH, 0, u8::from(self.settings.dual_watch_layout));
        put(NFM, 0xF9, u8::from(self.sound.narrower) << 1);
        put(BACKLIGHT, 0, self.scan.light as u8);
        let resume = if self.scan.resume >= super::scan::STOP { 0 } else { self.scan.resume.max(1) as u8 };
        put(SCAN_RESUME, 0, resume);
        put(AUTO_LOCK, 0, self.keys.values[0] as u8);
        put(BATTERY_TYPE, 0, self.power.pack);
        put(DISPLAY, 0x73, u8::from(self.power.wake) << 7 | (self.power.mode as u8) << 2);
        let minutes = crate::saver::AUTO_OFF_MIN[usize::from(self.power.auto_off)] as u8;
        put(AUTO_OFF, 0x01, minutes << 1);
        put(SCREEN, 0xE0, (u8::from(self.settings.inverted) << 4) | self.keys.contrast);
        put(SCAN_SPEED, 0xFD, u8::from(!self.scan.fast) << 1);
    }

    /// Apply the settings block CHIRP wrote. Values outside ClearWave's
    /// ranges are ignored field by field. Transmit settings are never read.
    pub fn chirp_apply(&mut self, s: &[u8; SETTINGS_LEN], squelch: u8) -> Applied {
        let before = self.chirp_snapshot(squelch);
        let mut squelch = squelch;
        let (am, fm) = (s[RX_PROFILES] >> 4, s[RX_PROFILES] & 15);
        if usize::from(fm) < super::sound::FM_PROFILES.len() && usize::from(am) < super::sound::AM_PROFILES.len() {
            self.sound.fm = fm;
            self.sound.am = am;
        }
        if s[SQUELCH] <= 9 {
            squelch = s[SQUELCH];
        }
        if s[NFM] & 4 == 0 { self.sound.narrower = s[NFM] & 2 != 0; }
        let level = s[BRIGHTNESS] & 15;
        if level <= 10 {
            self.brightness = level.max(1);
        }
        if s[BATTERY_SAVE] <= 5 {
            self.power.saver = s[BATTERY_SAVE].min(4);
        }
        if s[DUAL_WATCH] <= 3 {
            let on = s[DUAL_WATCH] != 0;
            self.settings.dual_watch_layout = on;
            self.full_watch &= on;
        }
        // Fusion has no immediate resume. Preserve it when its nearest
        // representation (250 ms) comes back unchanged in a channel edit.
        let resume = if self.scan.resume == 0 && s[SCAN_RESUME] == 1 {
            u8::MAX
        } else {
            s[SCAN_RESUME]
        };
        self.load_timers(s[BACKLIGHT], s[AUTO_LOCK], resume);
        if s[BATTERY_TYPE] < 5 {
            self.power.pack = s[BATTERY_TYPE];
        }
        let display = s[DISPLAY];
        if (display >> 2) & 3 <= 2 {
            self.power.mode = usize::from((display >> 2) & 3);
        }
        self.power.wake = display & 0x80 != 0;
        if s[AUTO_OFF] >> 1 <= 120 {
            self.power.auto_off = minutes_to_auto_off(s[AUTO_OFF] >> 1);
        }
        if s[SCREEN] & 15 != 0 {
            self.keys.contrast = s[SCREEN] & 15;
        }
        self.settings.inverted = s[SCREEN] & 0x10 != 0;
        self.scan.fast = s[SCAN_SPEED] & 0x02 == 0;
        Applied {
            squelch,
            changed: self.chirp_snapshot(squelch) != before,
        }
    }

    fn chirp_snapshot(&self, squelch: u8) -> [u8; SETTINGS_LEN] {
        let mut s = [0u8; SETTINGS_LEN];
        self.chirp_overlay(squelch, SETTINGS, &mut s);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DisplaySettings;

    fn block(ui: &Ui, squelch: u8) -> [u8; SETTINGS_LEN] {
        let mut s = [0xA5u8; SETTINGS_LEN];
        ui.chirp_overlay(squelch, SETTINGS, &mut s);
        s
    }

    #[test]
    fn overlay_round_trips_through_apply() {
        let mut ui = Ui::new(DisplaySettings::default());
        ui.sound.fm = 3;
        ui.sound.am = 2;
        ui.brightness = 7;
        ui.power.saver = 2;
        ui.power.pack = 1;
        ui.power.mode = 2;
        ui.power.wake = true;
        ui.power.auto_off = 4;
        ui.settings.inverted = true;
        ui.settings.dual_watch_layout = true;
        ui.scan.light = 12;
        ui.scan.resume = 30;
        ui.scan.fast = false;
        ui.keys.values[0] = 8;
        let s = block(&ui, 6);
        assert_eq!(s[SQUELCH], 6);
        assert_eq!(s[RX_PROFILES], 0x23);
        assert_eq!(s[BRIGHTNESS], 0xA7, "BLMin kept, BLMax = brightness");
        assert_eq!(s[AUTO_OFF], 30 << 1 | 1, "minutes, set_tmr kept");
        assert_eq!(s[DISPLAY], 0x80 | 0x08 | (0xA5 & 0x73));
        assert_eq!(s[SCREEN] & 0x10, 0x10);
        assert_eq!(s[SCAN_SPEED] & 0x02, 0x02, "normal speed stores 1");
        let mut other = Ui::new(DisplaySettings::default());
        let applied = other.chirp_apply(&s, 3);
        assert_eq!(applied, Applied { squelch: 6, changed: true });
        assert_eq!(block(&other, 6), s);
        assert!(!other.chirp_apply(&s, 6).changed, "applying the same block changes nothing");
    }

    #[test]
    fn channel_only_upload_preserves_every_scan_mode() {
        let mut ui = Ui::new(DisplaySettings::default());
        for mode in 0..=super::super::scan::STOP {
            ui.scan.resume = mode;
            let s = block(&ui, 3);
            assert_eq!(s[SCAN_RESUME] == 0, mode == super::super::scan::STOP);
            ui.chirp_apply(&s, 3);
            assert_eq!(ui.scan.resume, mode);
        }
    }

    #[test]
    fn overlay_respects_read_windows() {
        let ui = Ui::new(DisplaySettings::default());
        let mut chunk = [0u8; 128];
        ui.chirp_overlay(4, 0xA000 - 127, &mut chunk);
        assert_eq!(chunk[..126], [0; 126]);
        let mut tail = [0u8; 120];
        ui.chirp_overlay(4, 0xA100, &mut tail);
        assert_eq!(tail[0x5D] & 0x10, 0);
        let mut far = [9u8; 16];
        ui.chirp_overlay(4, 0xB000, &mut far);
        assert_eq!(far, [9; 16]);
    }

    #[test]
    fn out_of_range_values_are_ignored_and_transmit_is_untouched() {
        let mut ui = Ui::new(DisplaySettings::default());
        let (level, region, timeout) = (ui.transmit.level, ui.transmit.region, ui.transmit.timeout);
        let (saver, pack, light) = (ui.power.saver, ui.power.pack, ui.scan.light);
        let mut s = [0xFFu8; SETTINGS_LEN];
        let applied = ui.chirp_apply(&s, 2);
        assert_eq!(applied.squelch, 2);
        assert_eq!((ui.power.saver, ui.power.pack, ui.scan.light), (saver, pack, light));
        s[0x150] = 10; // F_LOCK: Unlock all in Fusion
        s[0x15F] = 0x6F; // set_pwr HIGH
        s[0x02] = 5; // max talk time
        ui.chirp_apply(&s, 2);
        assert_eq!((ui.transmit.level, ui.transmit.region, ui.transmit.timeout), (level, region, timeout));
    }

    #[test]
    fn auto_off_rounds_down_to_a_choice() {
        assert_eq!(minutes_to_auto_off(0), 0);
        assert_eq!(minutes_to_auto_off(7), 2);
        assert_eq!(minutes_to_auto_off(120), 6);
    }
}
