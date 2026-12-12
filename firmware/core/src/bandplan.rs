// SPDX-License-Identifier: Apache-2.0
//! Where the radio may transmit. Pure logic: the transmit path must ask
//! [`check`] for every key-up and honor the returned power cap and bandwidth.
//!
//! The profiles are Fusion v7.0.0's `F Lock` choices (`TX_freq_check` in
//! `App/frequencies.c`), so owners get the same transmit coverage. ClearWave
//! differs in two ways: a new radio asks for a profile before its first
//! transmission, and the UK 2 m band ends at its legal edge, 146 MHz (Fusion's
//! GB profile allows to 148). Licence-free services carry their legal power and
//! bandwidth limits in the [`Grant`]; the owner can turn those limits off, and
//! can choose [`Region::UnlockAll`], from the Transmit screen. Both show a
//! warning there and in `docs/transmit.md`.
//! Frequencies are in units of 10 Hz, power in milliwatts.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Region {
    /// Not chosen yet: receive only. Also Fusion's "DISABLE ALL".
    None,
    /// Fusion's default (DEFAULT+): 137–600 MHz, the radio's own transmit range.
    Wide,
    /// FCC amateur: 144–148 and 420–450 MHz.
    UnitedStates,
    /// CEPT amateur: 144–146 and 430–440 MHz.
    Europe,
    /// UK amateur: 144–146 and 430–440 MHz.
    UnitedKingdom,
    /// Canadian amateur: 144–148 and 430–450 MHz.
    Canada,
    /// Fusion "430": 137–174 and 400–430 MHz.
    Upto430,
    /// Fusion "438": 137–174 and 400–438 MHz.
    Upto438,
    /// PMR446 licence-free: 446.00625–446.19375 MHz, 500 mW, narrow FM.
    Pmr446,
    /// FRS/GMRS and MURS with their power limits.
    FrsGmrsMurs,
    /// Fusion's UNLOCK ALL: the radio's whole range, 18–1300 MHz. The owner
    /// is responsible for every transmission.
    UnlockAll,
}

/// Order is the saved setting value: append only.
pub const REGIONS: [Region; 11] = [
    Region::None,
    Region::Wide,
    Region::UnitedStates,
    Region::Europe,
    Region::UnitedKingdom,
    Region::Canada,
    Region::Upto430,
    Region::Upto438,
    Region::Pmr446,
    Region::FrsGmrsMurs,
    Region::UnlockAll,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grant {
    /// Highest permitted output, or `None` for the radio's maximum.
    pub max_mw: Option<u16>,
    /// The service requires 12.5 kHz (narrow) FM.
    pub narrow_only: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// No region chosen yet.
    NoRegion,
    /// Outside every range of the chosen region.
    OutOfBand,
    /// Inside a licence-free range but not on one of its channels.
    NotAChannel,
}

/// An inclusive range. `spacing` > 0 restricts it to exact channels
/// `low + n × spacing`.
#[derive(Clone, Copy, Debug)]
pub struct Range {
    pub low: u32,
    pub high: u32,
    pub spacing: u32,
    pub grant: Grant,
}

const OPEN: Grant = Grant {
    max_mw: None,
    narrow_only: false,
};

const fn band(low_mhz: u32, high_mhz: u32) -> Range {
    // Upper edges are exclusive in the allocations: stop one 10 Hz unit short.
    Range {
        low: low_mhz * 100_000,
        high: high_mhz * 100_000 - 1,
        spacing: 0,
        grant: OPEN,
    }
}

const fn channels(low: u32, high: u32, spacing: u32, max_mw: u16, narrow_only: bool) -> Range {
    Range {
        low,
        high,
        spacing,
        grant: Grant {
            max_mw: Some(max_mw),
            narrow_only,
        },
    }
}

const WIDE: [Range; 1] = [band(137, 600)];
const ALL: [Range; 1] = [band(18, 1300)];
const US: [Range; 2] = [band(144, 148), band(420, 450)];
const EUROPE: [Range; 2] = [band(144, 146), band(430, 440)];
const CANADA: [Range; 2] = [band(144, 148), band(430, 450)];
const UPTO430: [Range; 2] = [band(137, 174), band(400, 430)];
const UPTO438: [Range; 2] = [band(137, 174), band(400, 438)];
const PMR446: [Range; 1] = [channels(44_600_625, 44_619_375, 0, 500, true)];
const FRS_GMRS_MURS: [Range; 7] = [
    // FRS/GMRS 1–7 and 15–22, 462.5500–462.7250 MHz: 2 W shared FRS limit.
    channels(46_255_000, 46_272_500, 0, 2_000, false),
    // FRS 8–14 and GMRS inputs, 467.5500–467.7250 MHz: 500 mW, narrow.
    channels(46_755_000, 46_772_500, 0, 500, true),
    // MURS: 2 W. Channels 1–3 narrow; 4 and 5 may be wide.
    channels(15_182_000, 15_182_000, 0, 2_000, true),
    channels(15_188_000, 15_188_000, 0, 2_000, true),
    channels(15_194_000, 15_194_000, 0, 2_000, true),
    channels(15_457_000, 15_457_000, 0, 2_000, false),
    channels(15_460_000, 15_460_000, 0, 2_000, false),
];

pub fn ranges(region: Region) -> &'static [Range] {
    match region {
        Region::None => &[],
        Region::Wide => &WIDE,
        Region::Europe | Region::UnitedKingdom => &EUROPE,
        Region::UnitedStates => &US,
        Region::Canada => &CANADA,
        Region::Upto430 => &UPTO430,
        Region::Upto438 => &UPTO438,
        Region::Pmr446 => &PMR446,
        Region::FrsGmrsMurs => &FRS_GMRS_MURS,
        Region::UnlockAll => &ALL,
    }
}

/// May the radio transmit on `frequency_10hz` in `region`, and how?
pub fn check(region: Region, frequency_10hz: u32) -> Result<Grant, Refusal> {
    if region == Region::None {
        return Err(Refusal::NoRegion);
    }
    let mut near_channels = false;
    for range in ranges(region) {
        if !(range.low..=range.high).contains(&frequency_10hz) {
            continue;
        }
        if range.spacing == 0 || (frequency_10hz - range.low).is_multiple_of(range.spacing) {
            return Ok(range.grant);
        }
        near_channels = true;
    }
    Err(if near_channels {
        Refusal::NotAChannel
    } else {
        Refusal::OutOfBand
    })
}

/// A short plain-language name for menus and refusal messages.
pub fn name(region: Region) -> &'static [u8] {
    match region {
        Region::None => b"Receive only",
        Region::Wide => b"Wide 137-600",
        Region::Upto430 => b"137-174 400-430",
        Region::Upto438 => b"137-174 400-438",
        Region::Europe => b"Europe ham",
        Region::UnitedKingdom => b"UK ham",
        Region::UnitedStates => b"USA ham",
        Region::Canada => b"Canada ham",
        Region::Pmr446 => b"PMR446",
        Region::FrsGmrsMurs => b"FRS GMRS MURS",
        Region::UnlockAll => b"Unlock all",
    }
}

#[cfg(test)]
mod tests {
    use super::{Refusal::*, Region::*, *};

    const MHZ: u32 = 100_000;

    #[test]
    fn a_new_radio_cannot_transmit_anywhere() {
        for f in [145 * MHZ, 433 * MHZ, 44_600_625] {
            assert_eq!(check(None, f), Err(NoRegion));
        }
    }

    #[test]
    fn amateur_edges_are_inclusive_low_exclusive_high() {
        assert_eq!(check(Europe, 144 * MHZ), Ok(OPEN));
        assert_eq!(check(Europe, 146 * MHZ - 1), Ok(OPEN));
        assert_eq!(check(Europe, 146 * MHZ), Err(OutOfBand));
        assert_eq!(check(UnitedKingdom, 147 * MHZ), Err(OutOfBand));
        assert_eq!(check(UnitedStates, 147 * MHZ), Ok(OPEN));
        assert_eq!(check(UnitedStates, 420 * MHZ), Ok(OPEN));
        assert_eq!(check(Canada, 420 * MHZ), Err(OutOfBand));
        assert_eq!(check(Canada, 449 * MHZ), Ok(OPEN));
        for region in [Europe, UnitedKingdom, UnitedStates, Canada] {
            for f in [27 * MHZ, 118 * MHZ, 162 * MHZ, 1_000 * MHZ] {
                assert_eq!(check(region, f), Err(OutOfBand), "{region:?} {f}");
            }
        }
        // PMR446 sits inside the North American 70 cm band but not the European one.
        assert_eq!(check(Europe, 44_600_625), Err(OutOfBand));
        assert_eq!(check(UnitedStates, 44_600_625), Ok(OPEN));
    }

    #[test]
    fn fusion_profiles_cover_the_same_ranges() {
        assert_eq!(check(Wide, 137 * MHZ), Ok(OPEN));
        assert_eq!(check(Wide, 260 * MHZ), Ok(OPEN));
        assert_eq!(check(Wide, 600 * MHZ - 1), Ok(OPEN));
        assert_eq!(check(Wide, 600 * MHZ), Err(OutOfBand));
        assert_eq!(check(Wide, 136 * MHZ), Err(OutOfBand));
        assert_eq!(check(Upto430, 429 * MHZ), Ok(OPEN));
        assert_eq!(check(Upto430, 431 * MHZ), Err(OutOfBand));
        assert_eq!(check(Upto438, 437 * MHZ), Ok(OPEN));
        assert_eq!(check(Upto438, 175 * MHZ), Err(OutOfBand));
    }

    #[test]
    fn licence_free_ranges_keep_their_power_limits() {
        let pmr = Grant { max_mw: Some(500), narrow_only: true };
        assert_eq!(check(Pmr446, 44_600_625), Ok(pmr));
        assert_eq!(check(Pmr446, 44_619_375), Ok(pmr));
        assert_eq!(check(Pmr446, 44_600_000), Err(OutOfBand));
        assert_eq!(check(Pmr446, 145 * MHZ), Err(OutOfBand));
        assert_eq!(check(FrsGmrsMurs, 46_256_250).unwrap().max_mw, Some(2_000));
        assert_eq!(check(FrsGmrsMurs, 46_771_250), Ok(pmr));
        assert!(!check(FrsGmrsMurs, 15_460_000).unwrap().narrow_only);
        assert_eq!(check(FrsGmrsMurs, 15_190_000), Err(OutOfBand));
    }

    #[test]
    fn unlock_all_covers_the_whole_radio_range() {
        assert_eq!(check(UnlockAll, 18 * MHZ), Ok(OPEN));
        assert_eq!(check(UnlockAll, 27 * MHZ), Ok(OPEN));
        assert_eq!(check(UnlockAll, 1_300 * MHZ - 1), Ok(OPEN));
        assert_eq!(check(UnlockAll, 1_300 * MHZ), Err(OutOfBand));
        assert_eq!(check(UnlockAll, 17 * MHZ), Err(OutOfBand));
    }

    #[test]
    fn every_region_has_a_name() {
        for region in REGIONS {
            assert!(!name(region).is_empty());
        }
    }
}
