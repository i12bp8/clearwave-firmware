// SPDX-License-Identifier: Apache-2.0
//! Installable ClearWave apps: the CWA1 package format, slot rules and the
//! stable interface (`Api`) the firmware hands an app. Pure definitions,
//! shared by the firmware and by app builds.
//!
//! An app is native Cortex-M0+ code linked to run from the 4 KiB RAM window at
//! [`CODE_BASE`]. It is trusted native code: the checksums below catch
//! damage, not malice, and nothing isolates an app from the hardware. The
//! radio installs one only after its owner approves it on the keypad.
//!
//! Storage reuses the external-flash app area of the Fusion v7.0.0 map:
//! 64 slots of 8 KiB from `0x102000`, a 4 KiB header-and-assets sector then a
//! 4 KiB code sector. ClearWave never erases a slot holding a Fusion app
//! (magic `FAP1`). Only blank headers and same-name ClearWave updates qualify.

/// First slot and slot geometry, as Fusion's `app_overlay.h`.
pub const REGION: u32 = 0x10_2000;
pub const SLOT_BYTES: u32 = 0x2000;
pub const SLOTS: u8 = 64;
pub const CODE_OFFSET: u32 = 0x1000;
pub const ASSET_OFFSET: u32 = 0x40;
/// Largest code and asset sizes.
/// The window's last word is reserved for the SDK (its API pointer).
pub const CODE_MAX: u32 = 0x1000 - 4;
pub const ASSET_MAX: u32 = 0x1000 - ASSET_OFFSET - 32;
/// Apps are linked to run here: the first 4 KiB of RAM, kept free by the firmware.
pub const CODE_BASE: u32 = 0x2000_0000;
/// The interface level this firmware offers. Levels only ever add functions.
pub const API_LEVEL: u16 = 5;
#[path = "runtime.rs"]
pub mod runtime;
/// Level 4 adds no calls: it is the first level that runs big apps.
pub const API_BIG: u16 = 4;
/// Header flag: a big app, run in app mode (see [`Header::big`]).
pub const FLAG_BIG: u16 = 1;
/// A big app's code and initialised data, stored in its slot after the
/// assets (skipping the settings store) and in the code sector.
pub const BIG_STORED_MAX: u32 = SLOT_BYTES - HEADER_BYTES as u32 - STORE_BYTES as u32;
/// A big app's whole RAM image, zero-initialised data included. In app mode
/// it runs from `CODE_BASE` with the stack the radio leaves above it.
pub const BIG_RAM_MAX: u32 = 0x2400;
/// Stack that must stay free above a big app's RAM image.
pub const BIG_STACK_MIN: u32 = 0x800;
pub const HEADER_BYTES: usize = 64;
const MAGIC: &[u8; 4] = b"CWA1";
const FUSION: &[u8; 4] = b"FAP1";

pub fn slot_base(slot: u8) -> u32 {
    REGION + u32::from(slot) * SLOT_BYTES
}

/// CRC-32 (zlib), as the package tool computes it.
pub fn crc32(bytes: &[u8]) -> u32 {
    crc32_update(!0, bytes) ^ !0
}

/// Running CRC-32 for data read in pieces: start with `!0`, end with `^ !0`.
#[inline(never)]
pub fn crc32_update(mut crc: u32, bytes: &[u8]) -> u32 {
    // Two nibbles per byte. The 64-byte table is shared by the app loader,
    // settings journal and storage recovery, including streamed pages.
    const TABLE: [u32; 16] = {
        let mut table = [0; 16];
        let mut i = 0;
        while i < 16 {
            let mut c = i as u32;
            let mut n = 0;
            while n < 4 {
                c = (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
                n += 1;
            }
            table[i] = c;
            i += 1;
        }
        table
    };
    for &byte in bytes {
        crc ^= u32::from(byte);
        crc = (crc >> 4) ^ TABLE[(crc & 15) as usize];
        crc = (crc >> 4) ^ TABLE[(crc & 15) as usize];
    }
    crc
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub api_level: u16,
    pub code_len: u32,
    pub code_crc: u32,
    pub asset_len: u16,
    pub asset_crc: u32,
    /// Entry point, an offset from [`CODE_BASE`] (Thumb bit clear).
    pub entry: u32,
    pub name: [u8; 16],
    pub version: [u8; 8],
    /// [`FLAG_BIG`] and future flags; 0 for a classic app.
    pub flags: u16,
    /// A big app's RAM image size, at least `code_len`; 0 for a classic app.
    pub ram_len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NotAnApp,
    Damaged,
    TooLarge,
    /// Built for a newer interface than this firmware offers.
    NeedsNewerFirmware,
    WrongAddress,
    BadName,
}

impl Header {
    /// Layout: magic, header version 1 (u16), API level (u16), code length,
    /// code CRC, asset length (u16), flags (u16, 0), asset CRC, entry offset,
    /// link base, name (16), version (8), reserved (4), header CRC.
    pub fn parse(b: &[u8; HEADER_BYTES]) -> Result<Header, Problem> {
        let u16_at = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]);
        if &b[..4] != MAGIC || u16_at(4) != 1 {
            return Err(Problem::NotAnApp);
        }
        if u32_at(60) != crc32(&b[..60]) {
            return Err(Problem::Damaged);
        }
        let h = Header {
            api_level: u16_at(6),
            code_len: u32_at(8),
            code_crc: u32_at(12),
            asset_len: u16_at(16),
            asset_crc: u32_at(20),
            entry: u32_at(24),
            name: b[32..48].try_into().map_err(|_| Problem::Damaged)?,
            version: b[48..56].try_into().map_err(|_| Problem::Damaged)?,
            flags: u16_at(18),
            ram_len: u32_at(56),
        };
        if h.api_level == 0 || h.api_level > API_LEVEL {
            return Err(Problem::NeedsNewerFirmware);
        }
        if h.flags & !FLAG_BIG != 0 {
            return Err(Problem::NeedsNewerFirmware);
        }
        let fits = if h.big() {
            h.api_level >= API_BIG
                && h.code_len <= BIG_STORED_MAX
                && h.code_len + u32::from(h.asset_len) + 3 <= BIG_STORED_MAX
                && (h.code_len..=BIG_RAM_MAX).contains(&h.ram_len)
        } else {
            h.code_len <= CODE_MAX && h.ram_len == 0
        };
        if h.code_len == 0 || !fits || u32::from(h.asset_len) > ASSET_MAX {
            return Err(Problem::TooLarge);
        }
        if u32_at(28) != CODE_BASE || h.entry >= h.code_len || h.entry & 1 != 0 {
            return Err(Problem::WrongAddress);
        }
        let name = h.name();
        if name.is_empty() || h.name[name.len()..].iter().any(|b| *b != 0) || !name.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
            return Err(Problem::BadName);
        }
        Ok(h)
    }

    pub fn encode(&self) -> [u8; HEADER_BYTES] {
        let mut b = [0u8; HEADER_BYTES];
        b[..4].copy_from_slice(MAGIC);
        b[4..6].copy_from_slice(&1u16.to_le_bytes());
        b[6..8].copy_from_slice(&self.api_level.to_le_bytes());
        b[8..12].copy_from_slice(&self.code_len.to_le_bytes());
        b[12..16].copy_from_slice(&self.code_crc.to_le_bytes());
        b[16..18].copy_from_slice(&self.asset_len.to_le_bytes());
        b[20..24].copy_from_slice(&self.asset_crc.to_le_bytes());
        b[18..20].copy_from_slice(&self.flags.to_le_bytes());
        b[24..28].copy_from_slice(&self.entry.to_le_bytes());
        b[28..32].copy_from_slice(&CODE_BASE.to_le_bytes());
        b[32..48].copy_from_slice(&self.name);
        b[48..56].copy_from_slice(&self.version);
        b[56..60].copy_from_slice(&self.ram_len.to_le_bytes());
        let crc = crc32(&b[..60]);
        b[60..].copy_from_slice(&crc.to_le_bytes());
        b
    }

    /// A big app runs in app mode: the radio restarts into a lean boot that
    /// gives the app most of the RAM, then restarts back when it returns.
    pub fn big(&self) -> bool {
        self.flags & FLAG_BIG != 0
    }

    /// Where a big app's stored code starts in its slot: right after the
    /// assets, word aligned. It continues up to the settings store, then
    /// from [`CODE_OFFSET`].
    pub fn big_code_start(&self) -> u32 {
        (ASSET_OFFSET + u32::from(self.asset_len) + 3) & !3
    }

    /// The two stored pieces of a big app's code: (slot offset, length).
    pub fn big_code_parts(&self) -> [(u32, u32); 2] {
        let start = self.big_code_start();
        let first = self.code_len.min(STORE_OFFSET - start);
        [(start, first), (CODE_OFFSET, self.code_len - first)]
    }

    /// The name up to its first NUL.
    pub fn name(&self) -> &[u8] {
        let end = self.name.iter().position(|&c| c == 0).unwrap_or(16);
        &self.name[..end]
    }

    pub fn version(&self) -> &[u8] {
        let end = self.version.iter().position(|&c| c == 0).unwrap_or(8);
        &self.version[..end]
    }
}

/// What a slot holds, from its first header bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Blank,
    ClearWave(Header),
    /// A Fusion overlay app: never erased by ClearWave.
    Fusion,
    /// Anything else, including an interrupted ClearWave install.
    Other,
}

impl Slot {
    pub fn classify(b: &[u8; HEADER_BYTES]) -> Slot {
        if b.iter().all(|&x| x == 0xFF) {
            Slot::Blank
        } else if &b[..4] == FUSION {
            Slot::Fusion
        } else if let Ok(h) = Header::parse(b) {
            Slot::ClearWave(h)
        } else {
            Slot::Other
        }
    }

    /// ClearWave may erase and install here.
    pub fn usable(self) -> bool {
        matches!(self, Slot::Blank | Slot::ClearWave(_))
    }
}

/// Key codes an app receives from [`Api::key`].
pub mod key {
    pub const NONE: u8 = 0;
    pub const MENU: u8 = 1;
    pub const EXIT: u8 = 2;
    pub const UP: u8 = 3;
    pub const DOWN: u8 = 4;
    pub const STAR: u8 = 5;
    pub const F: u8 = 6;
    pub const SIDE1: u8 = 7;
    pub const SIDE2: u8 = 8;
    /// Digits 0–9 are `DIGIT + n`.
    pub const DIGIT: u8 = 10;
    /// The PTT key, reported by [`super::Api::event`] only (level 3).
    pub const PTT: u8 = 20;
}

/// The interface table the firmware passes to an app's entry point:
/// `extern "C" fn(api: &Api)`. Level 1. Later levels only append.
/// The app runs until it returns; the radio's own screen comes back then.
#[repr(C)]
pub struct Api {
    pub level: u16,
    pub reserved: u16,
    /// Milliseconds since power-on; wraps.
    pub now_ms: extern "C" fn() -> u32,
    pub delay_ms: extern "C" fn(ms: u32),
    /// Next key press, or [`key::NONE`].
    pub key: extern "C" fn() -> u8,
    /// Clear the 128×64 frame (white).
    pub clear: extern "C" fn(),
    /// Fill a rectangle, ink true for black.
    pub fill: extern "C" fn(x: u8, y: u8, w: u8, h: u8, ink: bool),
    /// Draw text in font 0 (tiny), 1 (normal) or 2 (big digits). Returns the x after it.
    pub text: extern "C" fn(x: u8, y: u8, font: u8, text: *const u8, len: u8, ink: bool) -> u8,
    /// Send changed parts of the frame to the display.
    pub present: extern "C" fn(),
    /// Tune the receiver: 10 Hz units, modulation 0 FM, 1 AM, 2 USB.
    /// Optional silent ADC routes 3 FM audio and 4 wide discriminator.
    /// Unsupported modes return false without retuning.
    pub tune: extern "C" fn(frequency_10hz: u32, modulation: u8) -> bool,
    /// Received signal strength, raw 0–511.
    pub rssi: extern "C" fn() -> u16,
    /// Turn the speaker on or off while the receiver is tuned.
    pub speaker: extern "C" fn(on: bool),
    /// Open, sample (12-bit, ~5 µs) and close capture of the received audio.
    pub audio_open: extern "C" fn(),
    pub audio_sample: extern "C" fn() -> u16,
    pub audio_close: extern "C" fn(),
    /// Read this app's packaged assets. Returns bytes read.
    pub asset_read: extern "C" fn(offset: u16, buffer: *mut u8, len: u16) -> u16,
    /// This app's 32-byte settings store, kept across restarts.
    pub store_load: extern "C" fn(buffer: *mut u8),
    pub store_save: extern "C" fn(buffer: *const u8) -> bool,
    /// The frequency the radio was on when the app started, 10 Hz units.
    pub frequency: extern "C" fn() -> u32,
    // Level 2. Level 1 packages use only the prefix above.
    pub broadcast: extern "C" fn(tenths: u16, audible: bool),
    pub broadcast_locked: extern "C" fn() -> bool,
    pub activity: extern "C" fn(index: u8) -> u32,
    pub review_import: extern "C" fn(),

    // Level 3. Level 2 packages use only the prefix above.
    // ---- input ----
    /// The next key event within `timeout_ms` (0: just poll): the key code
    /// from [`key`] in the low byte and an [`event`] kind in bits 8-9.
    /// Zero when nothing happened. Press, release and long press are separate
    /// events, so games and keyers can track held keys.
    pub event: extern "C" fn(timeout_ms: u32) -> u16,
    // ---- display ----
    /// One pixel: ink 0 clears, 1 sets, 2 inverts ([`ink`]).
    pub pixel: extern "C" fn(x: u8, y: u8, ink: u8),
    /// A line between two points, clipped to the screen.
    pub line: extern "C" fn(x0: u8, y0: u8, x1: u8, y1: u8, ink: u8),
    /// Invert a rectangle, for highlights and cursors.
    pub invert: extern "C" fn(x: u8, y: u8, w: u8, h: u8),
    /// Draw a 1-bit image: rows top to bottom, most significant bit first,
    /// each row padded to whole bytes. Set bits are drawn with `ink`.
    pub blit: extern "C" fn(x: u8, y: u8, w: u8, h: u8, bits: *const u8, ink: u8),
    /// The width `text` would take in `font`, for centring and alignment.
    pub text_width: extern "C" fn(font: u8, text: *const u8, len: u8) -> u8,
    /// The 1024-byte frame in ST7565 page layout (8 pixels per byte, lowest
    /// bit at the top), for apps that render faster than per-call drawing.
    pub frame: extern "C" fn() -> *mut u8,
    // ---- radio ----
    /// Raw BK4819 register access. Writes that would key the transmitter or
    /// retune it while on air are refused (false); use the tx calls instead.
    pub bk_read: extern "C" fn(register: u8) -> u16,
    pub bk_write: extern "C" fn(register: u8, value: u16) -> bool,
    /// Measure `count` channels from `start_10hz` in `step_10hz` steps on the
    /// receiver [`Api::tune`] set up, waiting `settle_us` on each, into `out`
    /// (raw RSSI 0-511). Runs in firmware between key presses: it returns the
    /// number measured, fewer when a key was pressed.
    pub sweep: extern "C" fn(start_10hz: u32, step_10hz: u32, out: *mut u16, count: u16, settle_us: u16) -> u16,
    /// A local tone from the speaker, never transmitted. Blocks for `ms`.
    pub beep: extern "C" fn(hz: u16, ms: u16),
    // ---- system ----
    /// Battery charge in percent (bits 16-23) and voltage in 10 mV (low 16).
    pub battery: extern "C" fn() -> u32,
    /// Backlight: 0 off, 1-10 brightness, 0xFF back to the owner's setting.
    pub backlight: extern "C" fn(level: u8),
    /// A random number, never zero, mixed with receiver noise.
    pub random: extern "C" fn() -> u32,
    /// A free-running count of 48 MHz CPU cycles, for precise timing. Wraps.
    pub cycles: extern "C" fn() -> u32,
    /// Stack bytes still free below the caller.
    pub stack_free: extern "C" fn() -> u32,
    // ---- transmit (transmit image only) ----
    /// Key up FM on `frequency_10hz`. `power` 0 uses the owner's Power
    /// setting; 1-7 picks a level, never above that setting or the band's
    /// limit. The first call in a run asks the owner on the keypad. Returns a
    /// [`tx`] status. The owner's time limit ends a transmission on its own.
    pub tx_begin: extern "C" fn(frequency_10hz: u32, power: u8) -> u8,
    /// Replace the microphone with a tone in hertz; 0 returns to the microphone.
    pub tx_tone: extern "C" fn(hz: u16),
    /// Send a DTMF symbol (0-9, then A B C D * #) while keyed; 0xFF stops it.
    pub tx_dtmf: extern "C" fn(symbol: u8),
    /// Unkey. Returns [`tx::CUT`] when the time limit already ended it.
    pub tx_end: extern "C" fn() -> u8,
    /// [`tx::ON_AIR`], [`tx::CUT`] or [`tx::OK`] (idle).
    pub tx_state: extern "C" fn() -> u8,
    /// Level 5. Buffer length is in bytes. Zero denotes refusal or no data.
    pub service: extern "C" fn(op: u32, arg: u32, buffer: *mut u8, len: u32) -> u32,
}

/// Event kinds from [`Api::event`], in bits 8-9.
pub mod event {
    pub const PRESS: u16 = 1 << 8;
    pub const RELEASE: u16 = 2 << 8;
    pub const LONG: u16 = 3 << 8;
    pub const KIND: u16 = 3 << 8;
}

/// Drawing modes for pixels, lines and images.
pub mod ink {
    pub const CLEAR: u8 = 0;
    pub const SET: u8 = 1;
    pub const INVERT: u8 = 2;
}

/// Transmit statuses.
pub mod tx {
    /// Idle, or keyed as asked.
    pub const OK: u8 = 0;
    pub const ON_AIR: u8 = 1;
    /// The owner's time limit ended the transmission.
    pub const CUT: u8 = 2;
    /// A receive-only image: no transmitter.
    pub const UNAVAILABLE: u8 = 3;
    /// The owner said no on the keypad.
    pub const DENIED: u8 = 4;
    /// The band, power, battery or settings do not allow it.
    pub const REFUSED: u8 = 5;
}

/// Size of an app's settings store, in bytes.
pub const STORE_BYTES: usize = 32;
/// The store lives at the end of the slot's header sector.
pub const STORE_OFFSET: u32 = 0x1000 - STORE_BYTES as u32;

#[cfg(test)]
mod tests {
    use super::*;

    fn header() -> Header {
        let mut name = [0u8; 16];
        name[..5].copy_from_slice(b"Meter");
        Header {
            api_level: 1,
            code_len: 1200,
            code_crc: 0x1234_5678,
            asset_len: 10,
            asset_crc: 7,
            entry: 0,
            name,
            version: *b"1.0\0\0\0\0\0",
            flags: 0,
            ram_len: 0,
        }
    }

    #[test]
    fn crc_matches_zlib() {
        // zlib.crc32(b"123456789") == 0xCBF43926
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32_update(crc32_update(!0, b"1234"), b"56789") ^ !0, 0xCBF4_3926);
    }

    #[test]
    fn header_round_trips_and_rejects_damage() {
        let h = header();
        let b = h.encode();
        assert_eq!(Header::parse(&b), Ok(h));
        assert_eq!(h.name(), b"Meter");
        assert_eq!(h.version(), b"1.0");
        let mut bad = b;
        bad[40] ^= 1;
        assert_eq!(Header::parse(&bad), Err(Problem::Damaged));
        let newer = Header { api_level: API_LEVEL + 1, ..h };
        assert_eq!(Header::parse(&newer.encode()), Err(Problem::NeedsNewerFirmware));
        let big = Header { code_len: CODE_MAX + 1, ..h };
        assert_eq!(Header::parse(&big.encode()), Err(Problem::TooLarge));
        let odd = Header { entry: 1, ..h };
        assert_eq!(Header::parse(&odd.encode()), Err(Problem::WrongAddress));
        let assets = Header { asset_len: 4001, ..h };
        assert_eq!(Header::parse(&assets.encode()), Err(Problem::TooLarge));
        let full = Header { code_len: 4092, asset_len: 4000, ..h };
        assert_eq!(Header::parse(&full.encode()), Ok(full));
        let outside = Header { entry: 5000, ..h };
        assert_eq!(Header::parse(&outside.encode()), Err(Problem::WrongAddress));
    }

    #[test]
    fn big_apps_declare_their_ram_and_split_around_the_store() {
        let big = Header { api_level: API_BIG, flags: FLAG_BIG, code_len: 7000, ram_len: 9000, asset_len: 500, ..header() };
        assert_eq!(Header::parse(&big.encode()), Ok(big));
        assert!(big.big());
        // Code starts after the assets, stops before the store, then fills the code sector.
        let [(a, n), (b, m)] = big.big_code_parts();
        assert_eq!((a, b), (0x40 + 500, CODE_OFFSET));
        assert_eq!(a + n, STORE_OFFSET);
        assert_eq!(n + m, 7000);
        // Older levels, a RAM image smaller than the code or past the limit, or
        // more stored bytes than the slot holds, are refused.
        assert_eq!(Header::parse(&Header { api_level: 3, ..big }.encode()), Err(Problem::TooLarge));
        assert_eq!(Header::parse(&Header { ram_len: 6999, ..big }.encode()), Err(Problem::TooLarge));
        assert_eq!(Header::parse(&Header { ram_len: BIG_RAM_MAX + 1, ..big }.encode()), Err(Problem::TooLarge));
        assert_eq!(Header::parse(&Header { code_len: 7700, ram_len: 7700, ..big }.encode()), Err(Problem::TooLarge));
        // A classic app may not claim RAM, and unknown flags need newer firmware.
        assert_eq!(Header::parse(&Header { ram_len: 2000, ..header() }.encode()), Err(Problem::TooLarge));
        assert_eq!(Header::parse(&Header { flags: 2, ..header() }.encode()), Err(Problem::NeedsNewerFirmware));
    }

    #[test]
    fn fusion_apps_are_never_usable_slots() {
        let mut fusion = [0u8; 64];
        fusion[..4].copy_from_slice(b"FAP1");
        assert_eq!(Slot::classify(&fusion), Slot::Fusion);
        assert!(!Slot::classify(&fusion).usable());
        assert_eq!(Slot::classify(&[0xFF; 64]), Slot::Blank);
        assert!(matches!(Slot::classify(&header().encode()), Slot::ClearWave(_)));
        assert_eq!(Slot::classify(&[0x42; 64]), Slot::Other);
        assert!(!Slot::classify(&[0x42; 64]).usable());
        assert_eq!(slot_base(1), 0x10_4000);
        assert_eq!(slot_base(63), 0x18_0000);
    }
}

#[cfg(test)]
#[test]
fn streamed_crc_matches_bitwise_at_every_split() {
    let bytes: [u8; 256] = core::array::from_fn(|i| i as u8);
    let mut expected = !0u32;
    for &byte in &bytes {
        expected ^= u32::from(byte);
        for _ in 0..8 {
            expected = (expected >> 1) ^ if expected & 1 != 0 { 0xedb8_8320 } else { 0 };
        }
    }
    for i in 0..=bytes.len() {
        let state = crc32_update(!0, &bytes[..i]);
        assert_eq!(crc32_update(state, &bytes[i..]), expected);
    }
}
