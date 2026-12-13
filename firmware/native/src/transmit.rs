// SPDX-License-Identifier: Apache-2.0
//! Transmitter driver, built only with the `transmit` feature. The caller
//! must hold a band-plan grant, a calibrated bias and an active PTT state
//! machine before keying up, and must unkey as soon as any of them lapses.
//! Register sequence from Fusion v7.0.0 `RADIO_SetTxParametersEx` and
//! `App/driver/bk4829.c`; the code is ClearWave's own.
use crate::board::{clear, delay_ms};
use crate::receive::{SPEAKER, SQUELCH_EVENTS, VOX_EVENTS, sample, send, take_events};
use crate::regs::GPIOA;
use clearwave_ui::repeater::Code;

/// BK4829 GPIO outputs on register 0x33.
const GPIO_BASE: u16 = 0x9000;
const PA_ENABLE: u16 = 0x20;
const RED_LED: u16 = 0x01; // Fusion BK4819_GPIO5_PIN1_RED, 0x40 >> 6

fn lna(frequency_10hz: u32) -> u16 {
    if frequency_10hz < 28_000_000 {
        0x04
    } else {
        0x08
    }
}

/// Key up on `frequency_10hz` with FM, the given filter width, PA bias and
/// sub-audible code.
pub fn key_up(frequency_10hz: u32, narrow: bool, bias: u8, code: Code) {
    clear(GPIOA, SPEAKER);
    send(0x47, 0x6042); // receive audio muted
    let lna = lna(frequency_10hz);
    send(0x33, GPIO_BASE | lna); // receiver enable off
    send(0x43, if narrow { 0x4048 } else { 0x3028 });
    send(0x38, frequency_10hz as u16);
    send(0x39, (frequency_10hz >> 16) as u16);
    send(0x31, sample(0x31) & !(1 | 8)); // FM, compander off
    send(0x7d, 0xe960); // microphone gain 32 of 63, Fusion's default
    sub_audio(code);
    send(0x50, 0x3b18); // transmit audio unmuted
    send(0x36, 0); // PA off while the link starts
    send(0x37, 0x9d1f);
    send(0x52, 0x028f);
    send(0x30, 0);
    send(0x30, 0xc1fe); // transmit link, PLL, microphone ADC and DSP
    delay_ms(10);
    send(0x33, GPIO_BASE | PA_ENABLE | RED_LED | lna);
    delay_ms(5);
    let gain = if frequency_10hz < 28_000_000 {
        0x08
    } else {
        0x22
    };
    send(0x36, u16::from(bias) << 8 | 0x80 | gain);
    delay_ms(10);
}

/// The transmitted CTCSS tone or DCS code (Fusion `BK4819_SetCTCSSFrequency`
/// and `BK4819_SetCDCSSCodeWord`).
fn sub_audio(code: Code) {
    match code {
        Code::Off => send(0x51, 0),
        Code::Ctcss(tenths) => {
            send(0x51, 0x9040);
            // CTC1 frequency word: tenths of a hertz × 20.6488, rounded.
            send(
                0x07,
                ((u32::from(tenths) * 206_488 + 50_000) / 100_000) as u16,
            );
        }
        Code::Dcs(_) | Code::DcsInverted(_) => {
            let word = code.dcs_transmit_word().unwrap_or(0);
            send(0x51, 0xa033);
            send(0x07, 2775); // 134.4 Hz DCS bit clock
            send(0x08, (word & 0x0fff) as u16);
            send(0x08, 0x8000 | (word >> 12 & 0x0fff) as u16);
        }
    }
}

/// The transmit link with microphone (voice) and without (tone only).
const VOICE_LINK: u16 = 0xc1fe;
const TONE_LINK: u16 = 0xc3fa;

/// Tone generator word for a frequency in hertz (Fusion `scale_freq`).
fn tone_word(hz: u32) -> u16 {
    ((hz * 1_353_245 + (1 << 16)) >> 17) as u16
}

/// Replace the microphone with a steady tone, for the 1750 Hz repeater burst.
pub fn tone_on(hz: u32) {
    send(0x50, 0xbb18);
    send(0x70, 1 << 15 | 66 << 8);
    send(0x71, tone_word(hz));
    send(0x30, TONE_LINK);
    delay_ms(50);
    send(0x50, 0x3b18);
}

/// Back to the microphone after a tone.
pub fn voice_on() {
    send(0x70, 0);
    send(0x30, VOICE_LINK);
}

/// Fusion's roger beep, 1540 Hz then 1310 Hz for 80 ms each, sent before
/// unkeying. The PA stays on throughout.
pub fn roger(wide: bool) {
    send(0x50, 0xbb18);
    send(0x71, tone_word(1540));
    send(0x30, TONE_LINK);
    delay_ms(50);
    send(0x70, 1 << 15 | if wide { 32 } else { 67 } << 8);
    send(0x50, 0x3b18);
    delay_ms(80);
    send(0x50, 0xbb18);
    send(0x71, tone_word(1310));
    send(0x50, 0x3b18);
    delay_ms(80);
    send(0x50, 0xbb18);
    send(0x70, 0);
}

/// Stop transmitting: PA bias first, then the PA and LED, then the link.
/// The caller retunes the receiver afterwards.
pub fn unkey() {
    send(0x36, 0);
    send(0x33, GPIO_BASE);
    send(0x50, 0xbb18);
    send(0x30, 0);
}

pub fn dtmf(index: usize) {
    let low = [697, 770, 852, 941][index / 4];
    let high = [1209, 1336, 1477, 1633][index % 4];
    send(0x50, 0xbb18);
    send(0x71, tone_word(low));
    send(0x72, tone_word(high));
    send(0x70, 0xc3c3);
    send(0x30, TONE_LINK);
    send(0x50, 0x3b18);
}

/// BK4829 VOX thresholds come from the selected factory calibration pair.
/// No writes to calibration, no uncalibrated fallback.
pub fn vox(pair: Option<(u16, u16)>) {
    let value = sample(0x31) & !4;
    // Keep the receiver's squelch events enabled and collected.
    send(0x3f, SQUELCH_EVENTS);
    let _ = take_events(VOX_EVENTS);
    if let Some((on, off)) = pair {
        send(0x46, 0xa000 | on);
        send(0x79, 0x1800 | off);
        send(0x7a, 0x289a);
        send(0x31, value | 4);
        send(0x3f, SQUELCH_EVENTS | VOX_EVENTS);
    } else {
        send(0x31, value);
    }
}

pub fn voice_event() -> Option<bool> {
    // VOX lost (bit 4) is Fusion's "voice heard"; squelch events stay
    // collected for the receiver.
    match take_events(VOX_EVENTS) {
        0x10 => Some(true),
        0x20 | 0x30 => Some(false),
        _ => None,
    }
}
