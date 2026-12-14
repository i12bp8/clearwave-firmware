// SPDX-License-Identifier: Apache-2.0
//! Sub-audible tone recognition for received signals: CTCSS (continuous tone)
//! and DCS (digital code). Pure logic, no hardware access.
//!
//! The tone and code lists are the published EIA/TIA standard sets. DCS words
//! use the standard Golay (23,12) code with generator x^11+x^10+x^6+x^5+x^4+x^2+1.
//! The BK4829 reports a tone in register 0x68 and a DCS word in 0x69/0x6A;
//! bit 15 clear means "found" (Fusion v7.0.0 `App/driver/bk4829.c`).

/// The 50 standard CTCSS tones, in tenths of a hertz.
pub const CTCSS: [u16; 50] = [
    670, 693, 719, 744, 770, 797, 825, 854, 885, 915, 948, 974, 1000, 1035, 1072, 1109, 1148,
    1188, 1230, 1273, 1318, 1365, 1413, 1462, 1514, 1567, 1598, 1622, 1655, 1679, 1713, 1738,
    1773, 1799, 1835, 1862, 1899, 1928, 1966, 1995, 2035, 2065, 2107, 2181, 2257, 2291, 2336,
    2418, 2503, 2541,
];

/// The 104 standard DCS codes, written as their usual octal names.
pub const DCS: [u16; 104] = [
    0o023, 0o025, 0o026, 0o031, 0o032, 0o036, 0o043, 0o047, 0o051, 0o053, 0o054, 0o065, 0o071,
    0o072, 0o073, 0o074, 0o114, 0o115, 0o116, 0o122, 0o125, 0o131, 0o132, 0o134, 0o143, 0o145,
    0o152, 0o155, 0o156, 0o162, 0o165, 0o172, 0o174, 0o205, 0o212, 0o223, 0o225, 0o226, 0o243,
    0o244, 0o245, 0o246, 0o251, 0o252, 0o255, 0o261, 0o263, 0o265, 0o266, 0o271, 0o274, 0o306,
    0o311, 0o315, 0o325, 0o331, 0o332, 0o343, 0o346, 0o351, 0o356, 0o364, 0o365, 0o371, 0o411,
    0o412, 0o413, 0o423, 0o431, 0o432, 0o445, 0o446, 0o452, 0o454, 0o455, 0o462, 0o464, 0o465,
    0o466, 0o503, 0o506, 0o516, 0o523, 0o526, 0o532, 0o546, 0o565, 0o606, 0o612, 0o624, 0o627,
    0o631, 0o632, 0o654, 0o662, 0o664, 0o703, 0o712, 0o723, 0o731, 0o732, 0o734, 0o743, 0o754,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Tenths of a hertz, one of [`CTCSS`].
    Ctcss(u16),
    /// One of [`DCS`], as the normal-polarity code. Every inverted standard
    /// code is bit-identical to a rotated normal one, so a receiver cannot
    /// tell `023N` from `047I`; like other radios, report the normal name.
    Dcs(u16),
}

const MASK: u32 = (1 << 23) - 1;

/// The 23-bit DCS word for a code: 9 code bits, the fixed `100` marker, then
/// 11 parity bits.
pub fn dcs_word(code: u16) -> u32 {
    let data = u32::from(code & 0x1FF) | 0x800;
    let mut remainder = data << 11;
    for bit in (11..23).rev() {
        if remainder >> bit & 1 == 1 {
            remainder ^= 0xC75 << (bit - 11);
        }
    }
    data | (remainder & 0x7FF) << 12
}

fn match_word(word: u32) -> Option<u16> {
    let mut w = word & MASK;
    for _ in 0..23 {
        if (w >> 9) & 7 == 4 {
            let code = (w & 0x1FF) as u16;
            if DCS.contains(&code) && dcs_word(code) == w {
                return Some(code);
            }
        }
        w = (w >> 1) | (w & 1) << 22;
    }
    None
}

/// Identify a received DCS word at any bit rotation.
pub fn dcs_from_word(word: u32) -> Option<Tone> {
    match_word(word).map(Tone::Dcs)
}

/// The standard tone nearest a measurement in tenths of a hertz, if it is
/// within 1.5 %. Adjacent standard tones are at least about 1.5 % apart.
pub fn ctcss_nearest(tenths: u16) -> Option<u16> {
    let best = *CTCSS.iter().min_by_key(|&&t| t.abs_diff(tenths))?;
    (u32::from(best.abs_diff(tenths)) * 1000 <= u32::from(best) * 15).then_some(best)
}

/// Debounces chip reports into one heard tone. A CTCSS tone must be measured
/// twice in a row. A DCS word carries its own Golay check and counts at once.
#[derive(Default)]
pub struct ToneDetector {
    candidate: Option<u16>,
    heard: Option<Tone>,
}

impl ToneDetector {
    pub const fn new() -> Self {
        Self {
            candidate: None,
            heard: None,
        }
    }

    pub fn heard(&self) -> Option<Tone> {
        self.heard
    }

    /// Forget everything, for example after retuning or when squelch closes.
    pub fn reset(&mut self) -> bool {
        self.candidate = None;
        self.heard.take().is_some()
    }

    /// Feed raw registers 0x68, 0x69 and 0x6A. Returns true when the heard
    /// tone changed.
    pub fn update(&mut self, reg68: u16, reg69: u16, reg6a: u16) -> bool {
        let before = self.heard;
        if reg69 & 0x8000 == 0 {
            self.candidate = None;
            let word = u32::from(reg69 & 0xFFF) << 12 | u32::from(reg6a & 0xFFF);
            if let Some(tone) = dcs_from_word(word) {
                self.heard = Some(tone);
            }
        } else if reg68 & 0x8000 == 0 {
            // 13-bit measurement; 0.4843 tenths of a hertz per count.
            let tenths = (u32::from(reg68 & 0x1FFF) * 4843 / 10000) as u16;
            match ctcss_nearest(tenths) {
                Some(tone) if self.candidate == Some(tone) => {
                    self.heard = Some(Tone::Ctcss(tone));
                }
                other => self.candidate = other,
            }
        } else {
            self.candidate = None;
        }
        before != self.heard
    }
}

/// A short label such as `CTCSS 88.5` or `DCS 023`.
pub fn label(tone: Tone, out: &mut [u8; 12]) -> &[u8] {
    let mut n = 0;
    let mut push = |b: u8, n: &mut usize| {
        out[*n] = b;
        *n += 1;
    };
    match tone {
        Tone::Ctcss(tenths) => {
            for &b in b"CTCSS " {
                push(b, &mut n);
            }
            let whole = tenths / 10;
            if whole >= 100 {
                push(b'0' + (whole / 100) as u8, &mut n);
            }
            push(b'0' + (whole / 10 % 10) as u8, &mut n);
            push(b'0' + (whole % 10) as u8, &mut n);
            push(b'.', &mut n);
            push(b'0' + (tenths % 10) as u8, &mut n);
        }
        Tone::Dcs(code) => {
            for &b in b"DCS " {
                push(b, &mut n);
            }
            for shift in [6, 3, 0] {
                push(b'0' + (code >> shift & 7) as u8, &mut n);
            }
        }
    }
    &out[..n]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw_tone(tenths: u16) -> u16 {
        // Inverse of the chip scale, rounded up so the decode floors to `tenths`.
        ((u32::from(tenths) * 10000).div_ceil(4843)) as u16
    }

    fn registers(word: u32) -> (u16, u16) {
        ((word >> 12 & 0xFFF) as u16, (word & 0xFFF) as u16)
    }

    #[test]
    fn known_codeword_and_every_code_round_trips_at_every_rotation() {
        assert_eq!(dcs_word(0o023), 0x76_3813);
        for &code in &DCS {
            let word = dcs_word(code);
            let mut w = word;
            for _ in 0..23 {
                assert_eq!(match_word(w), Some(code), "{code:o}");
                w = (w >> 1) | (w & 1) << 22;
            }
        }
    }

    #[test]
    fn every_inverted_code_reads_as_a_normal_code() {
        for &code in &DCS {
            assert!(matches!(dcs_from_word(!dcs_word(code) & MASK), Some(Tone::Dcs(_))));
        }
        assert_eq!(dcs_from_word(0x12_3456), None);
    }

    #[test]
    fn ctcss_needs_two_matching_reads_and_rejects_off_list_tones() {
        let mut d = ToneDetector::new();
        let none = 0x8000;
        assert!(!d.update(raw_tone(885), none, 0));
        assert_eq!(d.heard(), None);
        assert!(d.update(raw_tone(885), none, 0));
        assert_eq!(d.heard(), Some(Tone::Ctcss(885)));
        assert!(!d.update(raw_tone(885), none, 0));
        // 95.0 Hz sits between 94.8 and 97.4 but within 1.5 % of 94.8.
        assert_eq!(ctcss_nearest(950), Some(948));
        assert_eq!(ctcss_nearest(500), None);
        assert_eq!(ctcss_nearest(3000), None);
        assert!(d.reset());
        assert!(!d.reset());
    }

    #[test]
    fn interrupted_ctcss_samples_do_not_open_tone_squelch() {
        let none = 0x8000;
        for gap in [(none, none, 0), (none, 0x123, 0x456)] {
            let mut d = ToneDetector::new();
            assert!(!d.update(raw_tone(885), none, 0));
            assert!(!d.update(gap.0, gap.1, gap.2));
            assert!(!d.update(raw_tone(885), none, 0));
            assert_eq!(d.heard(), None);
            assert!(d.update(raw_tone(885), none, 0));
            assert_eq!(d.heard(), Some(Tone::Ctcss(885)));
        }
    }

    #[test]
    fn a_valid_dcs_word_counts_at_once_and_wins_over_ctcss() {
        let mut d = ToneDetector::new();
        let (hi, lo) = registers(dcs_word(0o754));
        assert!(d.update(raw_tone(885), hi, lo));
        assert_eq!(d.heard(), Some(Tone::Dcs(0o754)));
        // A damaged word changes nothing.
        let (hi, lo) = registers(dcs_word(0o754) ^ 0b101);
        assert!(!d.update(0x8000, hi, lo));
    }

    #[test]
    fn labels() {
        let mut buf = [0; 12];
        assert_eq!(label(Tone::Ctcss(885), &mut buf), b"CTCSS 88.5");
        assert_eq!(label(Tone::Ctcss(2541), &mut buf), b"CTCSS 254.1");
        assert_eq!(label(Tone::Dcs(0o023), &mut buf), b"DCS 023");
    }
}
