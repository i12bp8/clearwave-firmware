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
// Fusion BK4819_GPIO6_PIN2_GREEN is output index 5 (0x40 >> 5).
const GREEN_LED: u16 = 0x02;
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
    // The rest of Fusion v7.0.0 `BK4819_Init` for the V3's BK4829. A reset
    // leaves these at defaults that are wrong for this board: without 0x40
    // the transmitter sends a carrier with no deviation (no voice), and
    // without the RF and band-threshold setup (0x1C-0x1F, 0x3E) reception
    // reads a high RSSI on noise. Registers ClearWave sets per tune (0x28
    // noise gate, 0x2A, 0x07, 0x46 VOX) are overwritten there as before.
    for (reg, value) in [
        (0x40, 0x3516), // transmit deviation enabled, 0x516
        (0x1c, 0x07c0),
        (0x1d, 0xe555),
        (0x1e, 0x4c58),
        (0x1f, 0xc65a),
        (0x3e, 0x94c6), // VHF/UHF band threshold
        (0x19, 0x1041), // microphone AGC
        (0x2a, 0x6600),
        (0x46, 0x600a),
        (0x4a, 0x5430),
        (0x07, 0x61ce),
    ] {
        send(reg, value);
    }
    // DTMF detector coefficients, Fusion's table.
    for (i, c) in [111u16, 107, 103, 98, 80, 71, 58, 44, 65, 55, 37, 23, 228, 203, 181, 159]
        .into_iter()
        .enumerate()
    {
        send(0x09, (i as u16) << 12 | c);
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

// The BK4829 reports loss of mute (bit 2) on a carrier, and mute
// found (bit 3) when it disappears. VOX uses the next pair of bits.
pub const SQUELCH_EVENTS: u16 = 0x0c;
pub const VOX_EVENTS: u16 = 0x30;

/// The two consumers poll at different rates. Preserve the latest event for
/// each detector, including when both report in one interrupt. Bound the
/// drain so a stuck interrupt cannot stall the keypad or transmit timeout.
pub fn take_events(mask: u16) -> u16 {
    static mut PENDING: u16 = 0;
    // SAFETY: the single-threaded main loop is the only caller.
    let mut pending = unsafe { PENDING };
    for _ in 0..8 {
        let status = sample(0x0c);
        if status & 1 == 0 {
            break;
        }
        if status == 0xffff {
            pending = 0x28; // disconnected bus: mute and release VOX
            break;
        }
        send(0x02, 0);
        let events = sample(0x02);
        for pair in [SQUELCH_EVENTS, VOX_EVENTS] {
            if events & pair != 0 {
                pending = (pending & !pair) | (events & pair);
            }
        }
    }
    // SAFETY: as above.
    unsafe { PENDING = pending & !mask };
    pending & mask
}

/// Program the chip's own squelch with Fusion's thresholds (RSSI open and
/// close, noise open and close, glitch close and open), as `BK4819_SetupSquelch`.
fn set_squelch(t: [u8; 6]) {
    let [rssi_open, rssi_close, noise_open, noise_close, glitch_close, glitch_open] =
        t.map(u16::from);
    send(0x4d, 0xa000 | glitch_close);
    // Open delay 5, close delay 3, as Fusion and stock BK4829.
    send(0x4e, 1 << 14 | 5 << 11 | 3 << 9 | 1 << 8 | glitch_open);
    send(0x4f, noise_close << 8 | noise_open);
    send(0x78, rssi_open << 8 | rssi_close);
}

pub struct Receiver {
    pub side: usize,
    pub open: bool,
    pub bars: u8,
    pub since: u32,
    audio: u16,
    tones: ToneDetector,
    /// Tone squelch: audio opens only when this code is heard.
    code: Code,
    thresholds: [u8; 6],
    rx_gpio: u16,
    /// The chip's squelch says a signal is present.
    signal: bool,
    probed: bool,
}

impl Receiver {
    pub fn tune(
        side: usize,
        hz10: u32,
        mode: Modulation,
        narrow: bool,
        squelch_code: Code,
        squelch: [u8; 6],
        now: u32,
    ) -> Self {
        clear(GPIOA, SPEAKER);
        send(0x47, 0x6042);
        send(0x30, 0);
        let am = mode == Modulation::Am;
        let usb = mode == Modulation::Usb;
        // BK4829 GPIO0 enables reception independently of the two LNA paths.
        let lna = if hz10 < 28_000_000 { 0x04 } else { 0x08 };
        let rx_gpio = 0x9040 | lna;
        send(0x33, rx_gpio);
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
        // Fusion 7 BK4829 FM receive filters. TX retains its own bandwidth.
        send(0x43, if !narrow { 0x3028 } else if sound.narrower && !am && !usb {
            0x2058
        } else { 0x4048 });
        // Sub-audio detector in CTCSS mode with the 55 Hz tail reference, as
        // Fusion configures untoned channels. Detection only: the transmitter
        // stays disabled in register 0x30. 0x07 words: 55.0 Hz x 20.6488,
        // then tail detection 253910 / 550.
        send(0x51, 0x9040);
        send(0x07, 0x0470);
        send(0x07, 0x2000 | 0x01ce);
        send(0x3d, if usb { 0 } else { 0x2aab });
        send(0x73, (sample(0x73) & !16) | if am || usb { 16 } else { 0 });
        send(0x70, 0); // disable tone generators on return to RX
        set_squelch(squelch);
        // Squelch events on, VOX events kept; forget a previous channel's.
        let _ = take_events(SQUELCH_EVENTS);
        let mask = SQUELCH_EVENTS;
        #[cfg(feature = "transmit")]
        let mask = mask | (sample(0x3f) & VOX_EVENTS);
        send(0x3f, mask);
        send(0x37, 0x9f1f);
        send(0x30, 0);
        send(0x30, 0xbff1); // receive link, PLL, AF and receive DSP
        Self {
            side,
            open: false,
            bars: 0,
            since: now,
            audio: if usb { 0x6542 } else { 0x6142 },
            tones: ToneDetector::new(),
            code: squelch_code,
            thresholds: squelch,
            rx_gpio,
            signal: false,
            probed: false,
        }
    }

    pub fn set_squelch(&mut self, thresholds: [u8; 6]) {
        self.thresholds = thresholds;
        set_squelch(thresholds);
    }

    /// The chip's squelch, with this radio's calibrated RSSI, noise and
    /// glitch thresholds, decides when a carrier is present; level 0 (monitor)
    /// always opens. With a squelch code, a carrier opens audio only once its
    /// code is heard.
    pub fn poll(&mut self, level: u8) -> bool {
        let events = take_events(SQUELCH_EVENTS);
        let raw = sample(0x67);
        let valid = raw != 0xffff;
        let strength = if valid { raw & 511 } else { 0 };
        crate::installed::observe(strength);
        match events {
            0x04 => self.signal = true,
            0x08 => self.signal = false,
            SQUELCH_EVENTS => {
                // Both edges latched between polls. Their order is lost.
                // Require a clean carrier on both sides of the hysteresis
                // window. RSSI alone cannot distinguish strong interference.
                let [on, off, noise_on, noise_off, glitch_off, glitch_on] = self.thresholds;
                let noise = sample(0x65);
                let glitch = sample(0x63);
                self.signal = valid && noise != 0xffff && glitch != 0xffff
                    && strength >= u16::from(on.max(off))
                    && noise & 127 <= u16::from(noise_on.min(noise_off))
                    && glitch & 255 <= u16::from(glitch_on.min(glitch_off));
            }
            _ => {}
        }
        let bars = (strength.saturating_sub(90) / 12).min(8) as u8;
        let carrier = valid && (level == 0 || self.signal);
        let tone_changed = if carrier {
            self.tones.update(sample(0x68), sample(0x69), sample(0x6a))
        } else {
            self.tones.reset()
        };
        // Monitor (level 0) bypasses tone squelch, as it does carrier squelch.
        let open = carrier && (level == 0 || self.code.matches(self.tones.heard()));
        let changed = self.bars != bars || self.open != open;
        self.bars = bars;
        if open != self.open {
            if open {
                send(0x47, self.audio);
                set(GPIOA, SPEAKER);
            } else {
                clear(GPIOA, SPEAKER);
                send(0x47, 0x6042);
            }
            send(0x33, self.rx_gpio | if open { GREEN_LED } else { 0 });
            self.open = open;
        }
        changed || tone_changed
    }

    /// Fast-scan probe (Fusion's FAST pre-check): let the glitch indicator
    /// settle, discard the first RSSI read after tuning, then ask whether the
    /// level is within 4 dB of the squelch threshold. False means quiet.
    pub fn likely_signal(&mut self) -> bool {
        // The caller waits for settling. Once a candidate passes, let the
        // full squelch and tone checks decide, even if RSSI briefly dips.
        if self.probed {
            return true;
        }
        self.probed = true;
        for _ in 0..50 {
            if sample(0x63) & 0xff < 200 {
                break;
            }
            delay_us(1);
        }
        let _ = sample(0x67);
        let raw = sample(0x67);
        raw != 0xffff && (raw & 511) + 8 >= u16::from(self.thresholds[0])
    }

    /// The CTCSS tone or DCS code heard on the open signal, if any.
    pub fn tone(&self) -> Option<Tone> {
        self.tones.heard()
    }
}
