// SPDX-License-Identifier: Apache-2.0
//! The slot map Radio Lab reads, and which apps the owner may remove.
//! Kept apart from `app.rs`, the API file the SDK ships a copy of.
use crate::app::{HEADER_BYTES, Slot};

/// Slot kinds in the slot map (message 0x7c96).
pub mod kind {
    pub const BLANK: u8 = 0;
    pub const CLEARWAVE: u8 = 1;
    /// An app from the previous firmware (a Fusion `FAP1` header).
    pub const FUSION: u8 = 2;
    pub const OTHER: u8 = 3;
    pub const UNREADABLE: u8 = 4;
}

/// The code reported in the slot map.
pub fn kind(slot: Slot) -> u8 {
    match slot {
        Slot::Blank => kind::BLANK,
        Slot::ClearWave(_) => kind::CLEARWAVE,
        Slot::Fusion => kind::FUSION,
        Slot::Other => kind::OTHER,
    }
}

/// The owner may remove this app after approving it on the keypad.
/// Blank and unrecognised slots are never erased.
pub fn removable(slot: Slot) -> bool {
    matches!(slot, Slot::ClearWave(_) | Slot::Fusion)
}

/// The title of a ClearWave or Fusion app, zero-padded. Fusion keeps its
/// NUL-terminated name at bytes 20..36; bytes outside printable ASCII
/// become `?`. Other slots have no title.
pub fn title(b: &[u8; HEADER_BYTES]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let raw = match Slot::classify(b) {
        Slot::ClearWave(h) => h.name,
        Slot::Fusion => b[20..36].try_into().unwrap_or([0; 16]),
        _ => return out,
    };
    for (o, &c) in out.iter_mut().zip(raw.iter().take_while(|&&c| c != 0)) {
        *o = if c.is_ascii_graphic() || c == b' ' { c } else { b'?' };
    }
    out
}

/// What the slot map reports beside the kind: the app's title, or for an
/// unrecognised slot its first 16 raw bytes, so the owner can see what is
/// there. Unrecognised slots are never removable, so this changes nothing
/// that can be erased.
pub fn label(b: &[u8; HEADER_BYTES]) -> [u8; 16] {
    match Slot::classify(b) {
        Slot::Other => b[..16].try_into().unwrap_or([0; 16]),
        _ => title(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Header;

    #[test]
    fn only_clearwave_and_fusion_apps_are_removable_and_titled() {
        let mut fusion = [0u8; 64];
        fusion[..4].copy_from_slice(b"FAP1");
        fusion[20..28].copy_from_slice(b"Fox\x01Hunt");
        assert!(removable(Slot::classify(&fusion)));
        assert_eq!(kind(Slot::classify(&fusion)), kind::FUSION);
        assert_eq!(&title(&fusion)[..9], b"Fox?Hunt\0");
        let mut name = [0u8; 16];
        name[..5].copy_from_slice(b"Meter");
        let cw = Header {
            api_level: 1,
            code_len: 1200,
            code_crc: 0,
            asset_len: 0,
            asset_crc: 0,
            entry: 0,
            name,
            version: *b"1.0\0\0\0\0\0",
            flags: 0,
            ram_len: 0,
        }
        .encode();
        assert!(removable(Slot::classify(&cw)));
        assert_eq!(kind(Slot::classify(&cw)), kind::CLEARWAVE);
        assert_eq!(&title(&cw)[..6], b"Meter\0");
        for other in [[0xFF; 64], [0x42; 64]] {
            assert!(!removable(Slot::classify(&other)));
            assert_eq!(title(&other), [0; 16]);
        }
        assert_eq!(kind(Slot::classify(&[0x42; 64])), kind::OTHER);
        assert_eq!(label(&[0x42; 64]), [0x42; 16]);
        assert_eq!(label(&[0xFF; 64]), [0; 16]);
        assert_eq!(label(&fusion)[..3], *b"Fox");
        // A name without a terminator stops at 16 bytes.
        fusion[20..36].copy_from_slice(b"ABCDEFGHIJKLMNOP");
        assert_eq!(&title(&fusion), b"ABCDEFGHIJKLMNOP");
    }
}
