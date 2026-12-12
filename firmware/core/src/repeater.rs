// SPDX-License-Identifier: Apache-2.0
//! Repeater settings of a channel: transmit shift and offset, the receive and
//! transmit sub-audible codes, and reverse. Pure logic, decoded from the
//! 16-byte Fusion v7.0.0 channel record (`RADIO_ConfigureChannel` in
//! `App/radio.c`): offset in bytes 4–7, code indexes in 8 (receive) and 9
//! (transmit), code types in byte 10 (receive low nibble, transmit high),
//! shift direction in the low nibble of byte 11 and reverse in bit 0 of byte 12.

use crate::tones::{CTCSS, DCS, Tone, dcs_from_word, dcs_word};

/// A sub-audible code to send, or to require before audio opens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Code {
    #[default]
    Off,
    /// Tenths of a hertz, one of [`CTCSS`].
    Ctcss(u16),
    /// One of [`DCS`] in normal polarity.
    Dcs(u16),
    /// One of [`DCS`] sent inverted.
    DcsInverted(u16),
}

impl Code {
    /// Fusion's code type (0 off, 1 CTCSS, 2 DCS, 3 inverted DCS) and index.
    pub fn from_record(kind: u8, index: u8) -> Code {
        let i = usize::from(index);
        match kind {
            1 => CTCSS.get(i).map_or(Code::Off, |&t| Code::Ctcss(t)),
            2 => DCS.get(i).map_or(Code::Off, |&c| Code::Dcs(c)),
            3 => DCS.get(i).map_or(Code::Off, |&c| Code::DcsInverted(c)),
            _ => Code::Off,
        }
    }

    /// The 23-bit word to transmit for a DCS code.
    pub fn dcs_transmit_word(self) -> Option<u32> {
        match self {
            Code::Dcs(c) => Some(dcs_word(c)),
            Code::DcsInverted(c) => Some(!dcs_word(c) & 0x7F_FFFF),
            _ => None,
        }
    }

    /// Does a heard tone satisfy this squelch code? An inverted DCS code is
    /// heard as the normal code that shares its bit pattern.
    pub fn matches(self, heard: Option<Tone>) -> bool {
        match self {
            Code::Off => true,
            Code::Ctcss(t) => heard == Some(Tone::Ctcss(t)),
            Code::Dcs(c) => heard == Some(Tone::Dcs(c)),
            Code::DcsInverted(_) => {
                heard.is_some() && heard == self.dcs_transmit_word().and_then(dcs_from_word)
            }
        }
    }

    /// Compact form for the home screen: `T88.5`, `D023`, `D023I`.
    pub fn short(self, out: &mut [u8; 8]) -> &[u8] {
        let mut n = 0;
        let mut push = |b: u8| {
            out[n] = b;
            n += 1;
        };
        match self {
            Code::Off => {}
            Code::Ctcss(t) => {
                push(b'T');
                let whole = t / 10;
                if whole >= 100 {
                    push(b'0' + (whole / 100) as u8);
                }
                push(b'0' + (whole / 10 % 10) as u8);
                push(b'0' + (whole % 10) as u8);
                push(b'.');
                push(b'0' + (t % 10) as u8);
            }
            Code::Dcs(c) | Code::DcsInverted(c) => {
                push(b'D');
                for shift in [6, 3, 0] {
                    push(b'0' + (c >> shift & 7) as u8);
                }
                if matches!(self, Code::DcsInverted(_)) {
                    push(b'I');
                }
            }
        }
        &out[..n]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shift {
    #[default]
    Off,
    Plus,
    Minus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Repeater {
    pub shift: Shift,
    pub offset_10hz: u32,
    pub rx: Code,
    pub tx: Code,
    pub reverse: bool,
}

/// Per-channel transmit options from byte 12 of the Fusion record: power
/// (bits 2–4: 0 uses the global level, 1–7 are Low 1 to High), busy-channel
/// lock (bit 5) and transmit lock (bit 6). An erased byte is Fusion's default.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TxOptions {
    /// `None` uses the global power setting.
    pub power: Option<crate::txpower::Level>,
    /// Refuse to transmit while this channel is receiving a signal.
    pub busy_lock: bool,
    /// Obey the band plan. Off lets this one channel transmit outside it,
    /// once the owner has chosen a band. Set in CHIRP or UV Studio.
    pub tx_lock: bool,
}

impl TxOptions {
    /// Typed frequencies and empty sides: global power, no busy lock, locked.
    pub const DEFAULT: TxOptions = TxOptions {
        power: None,
        busy_lock: false,
        tx_lock: true,
    };

    pub fn from_record(bytes: &[u8; 16]) -> TxOptions {
        let flags = bytes[12];
        if flags == 0xFF {
            // Fusion's default for an erased record: Low 1, unlocked busy, locked TX.
            return TxOptions {
                power: Some(crate::txpower::Level::Low1),
                ..TxOptions::DEFAULT
            };
        }
        let power = usize::from(flags >> 2 & 7);
        TxOptions {
            power: power.checked_sub(1).map(|i| crate::txpower::LEVELS[i]),
            busy_lock: flags & 1 << 5 != 0,
            tx_lock: flags & 1 << 6 != 0,
        }
    }
}

impl Default for TxOptions {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where and how to listen and transmit, after shift and reverse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub listen_10hz: u32,
    pub listen_code: Code,
    /// `None` when the shift would leave the radio's range.
    pub transmit_10hz: Option<u32>,
    pub transmit_code: Code,
}

impl Repeater {
    /// Simplex with no codes.
    pub const NONE: Repeater = Repeater {
        shift: Shift::Off,
        offset_10hz: 0,
        rx: Code::Off,
        tx: Code::Off,
        reverse: false,
    };

    pub fn from_record(bytes: &[u8; 16]) -> Repeater {
        let offset = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let kinds = bytes[10];
        let shift = match bytes[11] & 0x0F {
            1 => Shift::Plus,
            2 => Shift::Minus,
            _ => Shift::Off,
        };
        // An erased offset reads as all ones: treat it as no shift.
        let (shift, offset) = if offset == u32::MAX || offset == 0 {
            (Shift::Off, 0)
        } else {
            (shift, offset)
        };
        Repeater {
            shift,
            offset_10hz: offset,
            rx: Code::from_record(kinds & 0x0F, bytes[8]),
            tx: Code::from_record(kinds >> 4, bytes[9]),
            reverse: bytes[12] != 0xFF && bytes[12] & 1 == 1,
        }
    }

    /// True when anything differs from simplex with no codes.
    pub fn is_set(&self) -> bool {
        self.shift != Shift::Off || self.rx != Code::Off || self.tx != Code::Off
    }

    pub fn link(&self, frequency_10hz: u32) -> Link {
        let shifted = match self.shift {
            Shift::Off => Some(frequency_10hz),
            Shift::Plus => frequency_10hz.checked_add(self.offset_10hz),
            Shift::Minus => frequency_10hz.checked_sub(self.offset_10hz),
        }
        .filter(|f| (1_800_000..=130_000_000).contains(f));
        if self.reverse && self.shift != Shift::Off {
            // Listen on the input; transmit on the output frequency.
            Link {
                listen_10hz: shifted.unwrap_or(frequency_10hz),
                listen_code: self.tx,
                transmit_10hz: shifted.map(|_| frequency_10hz),
                transmit_code: self.rx,
            }
        } else {
            Link {
                listen_10hz: frequency_10hz,
                listen_code: self.rx,
                transmit_10hz: shifted,
                transmit_code: self.tx,
            }
        }
    }

    /// The home-screen summary, for example `-0.6 T88.5` or `R +5 D023`.
    pub fn label<'a>(&self, out: &'a mut [u8; 24]) -> &'a [u8] {
        let mut n = 0;
        let mut push = |s: &[u8]| {
            for &b in s {
                if n < out.len() {
                    out[n] = b;
                    n += 1;
                }
            }
        };
        if self.reverse && self.shift != Shift::Off {
            push(b"R ");
        }
        if self.shift != Shift::Off {
            push(if self.shift == Shift::Plus { b"+" } else { b"-" });
            let mhz = self.offset_10hz / 100_000;
            let mut digits = [0u8; 5];
            let mut len = 0;
            let mut m = mhz;
            loop {
                digits[len] = b'0' + (m % 10) as u8;
                len += 1;
                m /= 10;
                if m == 0 || len == digits.len() {
                    break;
                }
            }
            digits[..len].reverse();
            push(&digits[..len]);
            // Up to three decimals, trailing zeros dropped.
            let frac = self.offset_10hz % 100_000 / 100;
            if frac > 0 {
                let d = [
                    b'0' + (frac / 100) as u8,
                    b'0' + (frac / 10 % 10) as u8,
                    b'0' + (frac % 10) as u8,
                ];
                let keep = d.iter().rposition(|&b| b != b'0').map_or(0, |i| i + 1);
                push(b".");
                push(&d[..keep]);
            }
        }
        let code = self.link(0).transmit_code;
        if code != Code::Off {
            if self.shift != Shift::Off {
                push(b" ");
            }
            let mut buf = [0; 8];
            push(code.short(&mut buf));
        }
        &out[..n]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(offset: u32, rx: (u8, u8), tx: (u8, u8), shift: u8, flags: u8) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[..4].copy_from_slice(&14_570_000u32.to_le_bytes());
        b[4..8].copy_from_slice(&offset.to_le_bytes());
        b[8] = rx.1;
        b[9] = tx.1;
        b[10] = rx.0 | tx.0 << 4;
        b[11] = shift;
        b[12] = flags;
        b
    }

    #[test]
    fn decodes_a_two_metre_repeater_with_tone() {
        // −600 kHz, transmit CTCSS 88.5 (index 8), no receive code.
        let r = Repeater::from_record(&record(60_000, (0, 0), (1, 8), 2, 0));
        assert_eq!(r, Repeater {
            shift: Shift::Minus,
            offset_10hz: 60_000,
            rx: Code::Off,
            tx: Code::Ctcss(885),
            reverse: false,
        });
        let link = r.link(14_570_000);
        assert_eq!(link.listen_10hz, 14_570_000);
        assert_eq!(link.transmit_10hz, Some(14_510_000));
        assert_eq!(link.transmit_code, Code::Ctcss(885));
        let mut buf = [0; 24];
        assert_eq!(r.label(&mut buf), b"-0.6 T88.5");
    }

    #[test]
    fn reverse_swaps_frequencies_and_codes() {
        let r = Repeater::from_record(&record(760_000, (2, 0), (1, 8), 1, 1));
        let link = r.link(43_000_000);
        assert_eq!(link.listen_10hz, 43_760_000);
        assert_eq!(link.transmit_10hz, Some(43_000_000));
        assert_eq!(link.listen_code, Code::Ctcss(885));
        assert_eq!(link.transmit_code, Code::Dcs(0o023));
        let mut buf = [0; 24];
        assert_eq!(r.label(&mut buf), b"R +7.6 D023");
    }

    #[test]
    fn erased_or_out_of_range_offsets_do_not_transmit_elsewhere() {
        let r = Repeater::from_record(&record(u32::MAX, (0, 0), (0, 0), 1, 0xFF));
        assert_eq!(r, Repeater::default());
        assert!(!r.is_set());
        let far = Repeater { shift: Shift::Minus, offset_10hz: 20_000_000, ..Repeater::default() };
        assert_eq!(far.link(14_500_000).transmit_10hz, None);
        // Invalid code indexes and types are treated as no code.
        assert_eq!(Code::from_record(1, 50), Code::Off);
        assert_eq!(Code::from_record(7, 0), Code::Off);
    }

    #[test]
    fn tone_squelch_matching() {
        assert!(Code::Off.matches(None));
        assert!(Code::Ctcss(885).matches(Some(Tone::Ctcss(885))));
        assert!(!Code::Ctcss(885).matches(Some(Tone::Ctcss(670))));
        assert!(!Code::Ctcss(885).matches(None));
        assert!(Code::Dcs(0o023).matches(Some(Tone::Dcs(0o023))));
        // Every inverted code is heard as the normal code sharing its pattern.
        for &c in &DCS {
            let heard = dcs_from_word(Code::DcsInverted(c).dcs_transmit_word().unwrap());
            assert!(Code::DcsInverted(c).matches(heard), "{c:o}");
            assert!(!Code::DcsInverted(c).matches(None));
        }
        let mut buf = [0; 8];
        assert_eq!(Code::DcsInverted(0o754).short(&mut buf), b"D754I");
        assert_eq!(Code::Ctcss(2541).short(&mut buf), b"T254.1");
    }

    #[test]
    fn transmit_options_follow_fusion_flags() {
        use crate::txpower::Level;
        let mut b = [0u8; 16];
        b[12] = 0xFF;
        assert_eq!(TxOptions::from_record(&b), TxOptions { power: Some(Level::Low1), ..TxOptions::DEFAULT });
        b[12] = 7 << 2 | 1 << 5 | 1 << 6;
        assert_eq!(
            TxOptions::from_record(&b),
            TxOptions { power: Some(Level::High), busy_lock: true, tx_lock: true }
        );
        b[12] = 0;
        assert_eq!(
            TxOptions::from_record(&b),
            TxOptions { power: None, busy_lock: false, tx_lock: false }
        );
    }

    #[test]
    fn offset_labels() {
        let mut buf = [0; 24];
        for (offset, text) in [(500_000, &b"+5"[..]), (160_000, b"+1.6"), (12_500, b"+0.125")] {
            let r = Repeater { shift: Shift::Plus, offset_10hz: offset, ..Repeater::default() };
            assert_eq!(r.label(&mut buf), text);
        }
    }
}
