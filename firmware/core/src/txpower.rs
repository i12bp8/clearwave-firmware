// SPDX-License-Identifier: Apache-2.0
//! Transmit power levels and the power-amplifier bias derived from the radio's
//! own factory calibration. Pure logic, no hardware access. The seven levels
//! and their scaling are Fusion's, so output matches Fusion on the same radio.
//!
//! Calibration layout and level scaling follow Fusion v7.0.0
//! (`App/radio.c` `RADIO_ConfigureSquelchAndOutputPower`): for each band, three
//! bias bytes (band low edge, middle, high edge) for each of the factory Low,
//! Mid and High settings, at `0x0100D0 + band × 16`. ClearWave interpolates
//! linearly between the points, so a result never exceeds the calibrated
//! values around it (Fusion's interpolation overshoots in the lower half).

use crate::bandplan::Grant;

/// Fusion's seven output levels, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Low1,
    Low2,
    Low3,
    Low4,
    Low5,
    Mid,
    High,
}

pub const LEVELS: [Level; 7] = [
    Level::Low1,
    Level::Low2,
    Level::Low3,
    Level::Low4,
    Level::Low5,
    Level::Mid,
    Level::High,
];

impl Level {
    /// Nominal output from Fusion's documentation, for display and limits.
    pub const fn milliwatts(self) -> u16 {
        match self {
            Level::Low1 => 20,
            Level::Low2 => 125,
            Level::Low3 => 250,
            Level::Low4 => 500,
            Level::Low5 => 1_000,
            Level::Mid => 2_000,
            Level::High => 5_000,
        }
    }

    pub const fn label(self) -> &'static [u8] {
        match self {
            Level::Low1 => b"20 mW",
            Level::Low2 => b"125 mW",
            Level::Low3 => b"250 mW",
            Level::Low4 => b"0.5 W",
            Level::Low5 => b"1 W",
            Level::Mid => b"2 W",
            Level::High => b"5 W",
        }
    }

    /// The highest level at or below `self` that the grant allows.
    pub fn within(self, grant: Grant) -> Level {
        let cap = grant.max_mw.unwrap_or(u16::MAX);
        LEVELS
            .iter()
            .rev()
            .copied()
            .find(|l| *l <= self && l.milliwatts() <= cap)
            .unwrap_or(Level::Low1)
    }
}

/// A calibrated transmit band, in Fusion's band numbering (bands 1–7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Band {
    B18,
    B108,
    B137,
    B174,
    B350,
    B400,
    B470,
}

impl Band {
    pub fn of(frequency_10hz: u32) -> Option<Band> {
        match frequency_10hz {
            1_800_000..10_800_000 => Some(Band::B18),
            10_800_000..13_700_000 => Some(Band::B108),
            13_700_000..17_400_000 => Some(Band::B137),
            17_400_000..35_000_000 => Some(Band::B174),
            35_000_000..40_000_000 => Some(Band::B350),
            40_000_000..47_000_000 => Some(Band::B400),
            47_000_000..130_000_000 => Some(Band::B470),
            _ => None,
        }
    }

    /// Calibration table index in Fusion's band numbering.
    pub const fn index(self) -> u32 {
        match self {
            Band::B18 => 0,
            Band::B108 => 1,
            Band::B137 => 2,
            Band::B174 => 3,
            Band::B350 => 4,
            Band::B400 => 5,
            Band::B470 => 6,
        }
    }

    /// Interpolation edges: Fusion's band table.
    const fn edges(self) -> (u32, u32) {
        match self {
            Band::B18 => (1_800_000, 10_800_000),
            Band::B108 => (10_800_000, 13_700_000),
            Band::B137 => (13_700_000, 17_400_000),
            Band::B174 => (17_400_000, 35_000_000),
            Band::B350 => (35_000_000, 40_000_000),
            Band::B400 => (40_000_000, 47_000_000),
            Band::B470 => (47_000_000, 130_000_000),
        }
    }
}

/// Flash address of a band's nine calibration bytes.
pub const fn calibration_address(band: Band) -> u32 {
    0x01_00D0 + band.index() * 16
}

/// The PA bias for `level` at `frequency_10hz`, from the band's nine
/// calibration bytes (`[low edge, middle, high edge]` for factory Low, Mid,
/// High). `None` when the frequency is outside both bands or the calibration
/// is blank or implausible: then the radio must not transmit.
pub fn bias(level: Level, calibration: &[u8; 9], frequency_10hz: u32) -> Option<u8> {
    let band = Band::of(frequency_10hz)?;
    if calibration.iter().any(|&b| b == 0 || b == 0xFF) {
        return None;
    }
    // Low 1–5 scale the factory Low set, Mid the factory Mid set, and High
    // adds 24 to the factory High set (Fusion's V3 values).
    let set = match level {
        Level::Mid => 1,
        Level::High => 2,
        _ => 0,
    };
    // Fusion measured VHF separately; every other band uses the UHF divisors.
    let divisors: [u32; 6] = if band == Band::B137 {
        [20, 15, 10, 8, 6, 4]
    } else {
        [25, 19, 13, 9, 6, 4]
    };
    let index = LEVELS.iter().position(|&l| l == level).unwrap_or(0);
    let scale = |b: u8| -> u32 {
        let b = u32::from(b);
        match level {
            Level::High => (b + 24).min(255),
            Level::Mid => b * 3 / divisors[5],
            _ => b * 4 / divisors[index],
        }
    };
    let points = [
        scale(calibration[set * 3]),
        scale(calibration[set * 3 + 1]),
        scale(calibration[set * 3 + 2]),
    ];
    let (low, high) = band.edges();
    let middle = (low + high) / 2;
    let f = frequency_10hz;
    let value = if f <= middle {
        lerp(points[0], points[1], f - low, middle - low)
    } else {
        lerp(points[1], points[2], f - middle, high - middle)
    };
    u8::try_from(value).ok().filter(|&v| v > 0)
}

fn lerp(a: u32, b: u32, num: u32, den: u32) -> u32 {
    if b >= a {
        a + (b - a) * (num / 100) / (den / 100)
    } else {
        a - (a - b) * (num / 100) / (den / 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bandplan::{check, Region};

    // A UV-K5 V3 calibration row, as commonly seen: 5f 5f 5f / 69 69 69 / 87 87 87.
    const FLAT: [u8; 9] = [0x5f, 0x5f, 0x5f, 0x69, 0x69, 0x69, 0x87, 0x87, 0x87];

    #[test]
    fn levels_rise_and_match_fusion_scaling_on_a_flat_row() {
        let f = 14_550_000;
        let all = LEVELS.map(|l| bias(l, &FLAT, f).unwrap());
        // Fusion VHF divisors 20, 15, 10, 8, 6 on Low; 3/4 of Mid; High + 24.
        assert_eq!(all, [19, 25, 38, 47, 63, 78, 159]);
        assert!(all.windows(2).all(|w| w[0] < w[1]));
        let uhf = LEVELS.map(|l| bias(l, &FLAT, 43_500_000).unwrap());
        assert_eq!(uhf[..5], [15, 20, 29, 42, 63]);
    }

    #[test]
    fn interpolation_never_leaves_the_calibrated_span() {
        let cal = [0x40, 0x60, 0x50, 0x50, 0x70, 0x60, 0x80, 0x90, 0x70];
        for f in (40_000_000..47_000_000).step_by(10_000) {
            let high = u32::from(bias(Level::High, &cal, f).unwrap());
            assert!((0x70 + 24..=0x90 + 24).contains(&high), "{f}: {high}");
        }
        assert_eq!(bias(Level::High, &cal, 43_500_000), Some(0x90 + 24));
    }

    #[test]
    fn blank_calibration_or_outside_bands_refuses() {
        assert_eq!(bias(Level::Low4, &[0xFF; 9], 14_550_000), None);
        let mut one_blank = FLAT;
        one_blank[4] = 0;
        assert_eq!(bias(Level::Mid, &one_blank, 14_550_000), None);
        assert_eq!(bias(Level::Low1, &FLAT, 1_700_000), None);
        assert_eq!(bias(Level::Low1, &FLAT, 130_000_000), None);
    }

    #[test]
    fn every_permitted_frequency_has_a_calibrated_band() {
        for region in crate::bandplan::REGIONS {
            for range in crate::bandplan::ranges(region) {
                assert!(Band::of(range.low).is_some() && Band::of(range.high).is_some(), "{region:?}");
            }
        }
    }

    #[test]
    fn band_plan_caps_lower_the_level() {
        let pmr = check(Region::Pmr446, 44_600_625).unwrap();
        assert_eq!(Level::High.within(pmr), Level::Low4);
        let frs = check(Region::FrsGmrsMurs, 46_256_250).unwrap();
        assert_eq!(Level::High.within(frs), Level::Mid);
        assert_eq!(Level::Low2.within(frs), Level::Low2);
        let ham = check(Region::Europe, 14_550_000).unwrap();
        assert_eq!(Level::High.within(ham), Level::High);
        assert_eq!(calibration_address(Band::B400), 0x01_0120);
    }
}
