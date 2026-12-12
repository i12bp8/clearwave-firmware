// SPDX-License-Identifier: Apache-2.0
//! Receive-only three-wire bus and audio gate. Hardware reference:
//! Fusion v7 App/driver/bk4829.c, bk4819-regs.h and App/radio.c.
use crate::board::{clear, delay_us, set};
use crate::regs::*;
use clearwave_ui::Modulation;
use clearwave_ui::Sound;
use clearwave_ui::repeater::Code;
use clearwave_ui::tones::{Tone, ToneDetector};

const CLOCK: u32 = 1 << 8;
const DATA: u32 = 1 << 9;
const SELECT: u32 = 1 << 9;
pub(crate) const SPEAKER: u32 = 1 << 8;

fn shift(value: u32, bits: u32) {
    for n in (0..bits).rev() {
        if value & (1 << n) == 0 {
            clear(GPIOB, DATA);
        } else {
            set(GPIOB, DATA);
        }
        delay_us(1);
        set(GPIOB, CLOCK);
        delay_us(1);
        clear(GPIOB, CLOCK);
    }
}

fn begin(address: u8) {
    clear(GPIOB, CLOCK);
    delay_us(1);
    clear(GPIOF, SELECT);
    shift(u32::from(address), 8);
}

fn release() {
    set(GPIOF, SELECT);
    delay_us(1);
    set(GPIOB, CLOCK | DATA);
}

pub(crate) fn send(address: u8, value: u16) {
    begin(address);
    delay_us(1);
    shift(u32::from(value), 16);
    delay_us(1);
    release();
}

pub(crate) fn sample(address: u8) -> u16 {
    begin(address | 0x80);
    modify(GPIOB + MODER, 3 << 18, 0);
    let mut value = 0;
    for _ in 0..16 {
        delay_us(1);
        value = (value << 1) | u16::from(read(GPIOB + IDR) & DATA != 0);
        set(GPIOB, CLOCK);
        delay_us(1);
        clear(GPIOB, CLOCK);
    }
    release();
    modify(GPIOB + MODER, 3 << 18, 1 << 18);
    value
}

pub fn init() {
    release();
    send(0, 0x8000);
    send(0, 0);
    send(0x37, 0x9d1f);
    send(0x33, 0x9000);
    send(0x47, 0x6042);
    send(0x48, 0x33a8);
    // V3 BK4829 uses one automatic gain profile across receive modes.
    for (reg, value) in [
        (0x10, 0x0318),
        (0x11, 0x033a),
        (0x12, 0x03db),
        (0x13, 0x03df),
        (0x7b, 0x73dc),
        (0x14, 0x0210),
        (0x49, 0x2ab2),
        (0x7e, 0x303e),
        (0x28, 0x0a40), // Leave the AF noise gate off, including for monitor.
        (0x29, 0xaa00),
        (0x2c, 0x1822),
        (0x2f, 0x9890),
        (0x53, 0x2028),
        (0x73, 0x4691),
        (0x77, 0x88ef),
        (0x54, 0x9009),
        (0x55, 0x31a9),
    ] {
        send(reg, value);
    }
}

/// The owner's Sound settings, applied at every tune. Single-threaded main
/// loop only.
static mut SOUND: Sound = Sound::DEFAULT;

/// Apply new Sound settings now: level and noise gate take effect at once,
/// profiles at the next tune.
pub fn configure(sound: Sound) {
    // SAFETY: only the single-threaded main loop touches SOUND.
    unsafe { SOUND = sound };
    send(0x48, sound.reg48());
    send(0x28, if sound.gate { 0x0b40 } else { 0x0a40 });
}

fn sound() -> Sound {
    // SAFETY: as above.
    unsafe { SOUND }
}

/// Battery saver: power the receiver down until the next tune.
pub fn sleep() {
    clear(GPIOA, SPEAKER);
    send(0x47, 0x6042);
    send(0x33, 0x9000); // receiver enable off
    send(0x30, 0);
    send(0x37, 0x1d00);
}

pub struct Receiver {
    pub side: usize,
    pub open: bool,
    pub bars: u8,
    pub strength: u16,
    pub since: u32,
    audio: u16,
    tones: ToneDetector,
    /// Tone squelch: audio opens only when this code is heard.
    code: Code,
    carrier: bool,
}

impl Receiver {
    pub fn tune(
        side: usize,
        hz10: u32,
        mode: Modulation,
        narrow: bool,
        squelch_code: Code,
        now: u32,
    ) -> Self {
        clear(GPIOA, SPEAKER);
        send(0x47, 0x6042);
        send(0x30, 0);
        let am = mode == Modulation::Am;
        let usb = mode == Modulation::Usb;
        // BK4829 GPIO0 enables reception independently of the two LNA paths.
        let lna = if hz10 < 28_000_000 { 0x04 } else { 0x08 };
        send(0x33, 0x9000 | 0x40 | lna);
        send(0x38, hz10 as u16);
        send(0x39, (hz10 >> 16) as u16);
        send(0x31, (sample(0x31) & !1) | u16::from(am));
        send(0x42, if am { 0x6f5c } else { 0x6b5a });
        send(0x2a, if am { 0x7434 } else { 0x7400 });
        // Fusion's receive audio profiles; USB keeps the stock filter.
        let sound = sound();
        let [r2b, r2f, r54, r55] = if am {
            sound.am_regs()
        } else {
            let (r54, r55) = if usb {
                (0x9009, 0x31a9)
            } else {
                sound.fm_regs()
            };
            [0, 0x9890, r54, r55]
        };
        send(0x2b, r2b);
        send(0x2f, r2f);
        send(0x54, r54);
        send(0x55, r55);
        send(0x43, if narrow { 0x4048 } else { 0x3028 });
        // Sub-audio detector in CTCSS mode with the 55 Hz tail reference, as
        // Fusion configures untoned channels. Detection only: the transmitter
        // stays disabled in register 0x30. 0x07 words: 55.0 Hz x 20.6488,
        // then tail detection 253910 / 550.
        send(0x51, 0x9040);
        send(0x07, 0x0470);
        send(0x07, 0x2000 | 0x01ce);
        send(0x3d, if usb { 0 } else { 0x2aab });
        send(0x73, (sample(0x73) & !16) | if am || usb { 16 } else { 0 });
        send(0x37, 0x9f1f);
        send(0x30, 0);
        send(0x30, 0xbff1); // receive link, PLL, AF and receive DSP
        Self {
            side,
            open: false,
            bars: 0,
            strength: 0,
            since: now,
            audio: if usb { 0x6542 } else { 0x6142 },
            tones: ToneDetector::new(),
            code: squelch_code,
            carrier: false,
        }
    }

    /// Sample the sweep without opening the amplifier at every frequency.
    pub fn spectrum_level(&self) -> u8 {
        let raw = sample(0x67);
        if raw == 0xffff {
            0
        } else {
            (((raw & 511).saturating_sub(90)) / 12).min(8) as u8
        }
    }

    /// Provisional raw RSSI levels. Allow 3 dB of hysteresis before closing.
    /// With a squelch code, a carrier opens audio only once its code is heard.
    pub fn poll(&mut self, level: u8) -> bool {
        let raw = sample(0x67);
        let valid = raw != 0xffff;
        let strength = if valid { raw & 511 } else { 0 };
        let bars = (strength.saturating_sub(90) / 12).min(8) as u8;
        let threshold = 90 + 8 * u16::from(level) - if self.carrier { 6 } else { 0 };
        let carrier = valid && (level == 0 || strength >= threshold);
        let tone_changed = if carrier {
            self.tones.update(sample(0x68), sample(0x69), sample(0x6a))
        } else {
            self.tones.reset()
        };
        self.carrier = carrier;
        // Monitor (level 0) bypasses tone squelch, as it does carrier squelch.
        let open = carrier && (level == 0 || self.code.matches(self.tones.heard()));
        let changed = self.bars != bars || self.open != open;
        self.strength = strength;
        self.bars = bars;
        if open != self.open {
            if open {
                send(0x47, self.audio);
                set(GPIOA, SPEAKER);
            } else {
                clear(GPIOA, SPEAKER);
                send(0x47, 0x6042);
            }
            self.open = open;
        }
        changed || tone_changed
    }

    /// Fast-scan probe (Fusion's FAST pre-check): let the glitch indicator
    /// settle, discard the first RSSI read after tuning, then ask whether the
    /// level is within 4 dB of the squelch threshold. False means quiet.
    pub fn likely_signal(&self, level: u8) -> bool {
        for _ in 0..50 {
            if sample(0x63) & 0xff < 200 {
                break;
            }
            delay_us(1);
        }
        let _ = sample(0x67);
        let raw = sample(0x67);
        raw != 0xffff && (raw & 511) + 8 >= 90 + 8 * u16::from(level)
    }

    /// The CTCSS tone or DCS code heard on the open signal, if any.
    pub fn tone(&self) -> Option<Tone> {
        self.tones.heard()
    }
}
