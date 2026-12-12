// SPDX-License-Identifier: Apache-2.0
#![cfg_attr(any(target_os = "none", target_family = "wasm"), no_std)]
#![deny(unsafe_op_in_unsafe_fn)]
pub mod ptt;
pub mod tones;
pub mod bandplan;
pub mod txpower;
pub mod repeater;
pub mod serial;
pub mod saver;
pub mod app;
pub mod slots;

/// NUL-terminated ASCII frequency, zero-filled after the terminator.
#[repr(C)]
pub struct FrequencyText {
    pub bytes: [u8; 12],
}

/// Format a frequency expressed in units of 10 Hz. The MHz field is at
/// least three characters wide, padded with spaces. It expands up to
/// five digits to cover every `u32` input.
#[unsafe(no_mangle)]
pub extern "C" fn cw_format_frequency_v1(frequency_10hz: u32) -> FrequencyText {
    let mut mhz = frequency_10hz / 100_000;
    let mut integer = [b' '; 5];
    for digit in integer.iter_mut().rev() {
        *digit = b'0' + (mhz % 10) as u8;
        mhz /= 10;
        if mhz == 0 {
            break;
        }
    }

    let mut fraction = frequency_10hz % 100_000;
    let mut fractional = [b'0'; 5];
    for digit in fractional.iter_mut().rev() {
        *digit += (fraction % 10) as u8;
        fraction /= 10;
    }

    let first = if integer[0] != b' ' {
        0
    } else if integer[1] != b' ' {
        1
    } else {
        2
    };
    let mut bytes = [0; 12];
    let text = integer[first..]
        .iter()
        .chain(core::iter::once(&b'.'))
        .chain(fractional.iter());
    for (out, digit) in bytes.iter_mut().zip(text) {
        *out = *digit;
    }
    FrequencyText { bytes }
}

#[cfg(all(not(test), any(target_os = "none", target_family = "wasm")))]
#[panic_handler]
fn panic(_info: &core::panic::PanicInfo<'_>) -> ! {
    loop {
        core::hint::spin_loop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_fusion_format_for_all_mhz_fields_and_fraction_edges() {
        for mhz in 0..=u32::MAX / 100_000 {
            for fraction in [0, 1, 999, 9_999, 10_000, 67_295, 99_999] {
                let Some(frequency) = (mhz * 100_000).checked_add(fraction) else {
                    continue;
                };
                let expected = format!("{mhz:3}.{fraction:05}");
                let result = cw_format_frequency_v1(frequency);
                assert_eq!(&result.bytes[..expected.len()], expected.as_bytes());
                assert!(result.bytes[expected.len()..].iter().all(|&b| b == 0));
            }
        }
    }
}
