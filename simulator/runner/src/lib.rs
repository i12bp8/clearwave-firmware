// SPDX-License-Identifier: Apache-2.0
//! Headless test runner for installable ClearWave apps.
//!
//! Loads a `.cwa` package into the same ARMv6-M interpreter the browser
//! simulator uses (`simulator/src/app.rs`, included unchanged), so app
//! developers can drive an app from `cargo test` on a PC: press keys, advance
//! time and assert on the 128×64 screen.
//!
//! ```no_run
//! use clearwave_app_runner::{Key, Runner};
//!
//! let package = std::fs::read("target/app-candidates/my-app.cwa").unwrap();
//! let mut app = Runner::load(&package).unwrap();
//! app.run_ms(500);
//! app.press(Key::Up);
//! app.run_ms(100);
//! assert!(app.is_running());
//! println!("{}", app.screen_ascii());
//! ```
//!
//! The model is the simulator's: GPIO, SysTick and a BK1080 broadcast FM
//! receiver that hears four stations, plus a station on 145.525 MHz. Nothing
//! here transmits, and it is not a cycle-accurate model of the radio.

#[path = "../../src/app.rs"]
#[allow(dead_code)]
mod app;

use clearwave_ui::Framebuffer;
pub use clearwave_ui::app::key as codes;
use clearwave_ui::{HEIGHT, WIDTH};

/// Screen size in pixels.
pub const SCREEN_WIDTH: usize = WIDTH;
pub const SCREEN_HEIGHT: usize = HEIGHT;

/// The frequency the browser simulator starts on (145.525 MHz, in 10 Hz).
pub const DEFAULT_FREQUENCY_10HZ: u32 = 14_552_500;
/// The browser simulator's default signal strength.
pub const DEFAULT_SIGNAL: u8 = 5;
/// Host time between interpreter slices. Short enough to stay within the
/// interpreter's per-slice instruction budget.
const SLICE_MS: u32 = 10;

/// A radio key, as an app receives it from `Api::key`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Key {
    Menu,
    Exit,
    Up,
    Down,
    Star,
    /// The F (function) key.
    F,
    /// Upper side key.
    Side1,
    /// Lower side key.
    Side2,
    /// Digit 0–9.
    Digit(u8),
}

impl Key {
    /// The code `Api::key` returns for this key.
    pub fn code(self) -> u8 {
        match self {
            Key::Menu => codes::MENU,
            Key::Exit => codes::EXIT,
            Key::Up => codes::UP,
            Key::Down => codes::DOWN,
            Key::Star => codes::STAR,
            Key::F => codes::F,
            Key::Side1 => codes::SIDE1,
            Key::Side2 => codes::SIDE2,
            Key::Digit(n) => {
                assert!(n <= 9, "Key::Digit({n}) is not a keypad digit");
                codes::DIGIT + n
            }
        }
    }
}

/// Why a package was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoadError {
    /// Larger than the simulated flash slot.
    TooLarge,
    /// The header, size or a checksum does not hold, as the radio would refuse it.
    Invalid,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            LoadError::TooLarge => "package is larger than an app slot",
            LoadError::Invalid => "package header or checksum is invalid",
        })
    }
}

impl std::error::Error for LoadError {}

/// Where the app is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Running,
    /// `main` returned; on the radio the Apps menu comes back.
    Finished,
    /// The app faulted (an unsupported instruction, a bad address or a
    /// runaway loop) and the screen shows "App stopped".
    Stopped,
}

/// One app running headless.
pub struct Runner {
    library: Box<app::Library>,
    machine: Box<app::Machine>,
    frame: Box<Framebuffer>,
    now: u32,
    signal: u8,
    frames: u32,
}

impl Runner {
    /// Add a companion module or asset package before advancing time.
    pub fn add_package(&mut self, package: &[u8]) -> Result<u8, LoadError> {
        if package.len() > app::PACKAGE_MAX {
            return Err(LoadError::TooLarge);
        }
        let slot = self.library.len;
        // SAFETY: staging always reserves PACKAGE_MAX bytes, even when full.
        unsafe {
            core::ptr::copy_nonoverlapping(package.as_ptr(), self.library.staging(), package.len())
        };
        self.library
            .add(package.len())
            .then_some(slot as u8)
            .ok_or(LoadError::Invalid)
    }

    pub fn slot(&self) -> u8 {
        self.machine.slot
    }

    /// Model cycles, calls, sampled free stack, overruns and delay cycles.
    pub fn profile(&self) -> [u32; 5] {
        self.machine.profile()
    }

    /// Load a `.cwa` package and start it at the default frequency.
    pub fn load(package: &[u8]) -> Result<Self, LoadError> {
        Self::load_tuned(package, DEFAULT_FREQUENCY_10HZ)
    }

    /// Load a package and start it with the radio tuned to `frequency_10hz`.
    pub fn load_tuned(package: &[u8], frequency_10hz: u32) -> Result<Self, LoadError> {
        if package.len() > app::PACKAGE_MAX {
            return Err(LoadError::TooLarge);
        }
        let mut library = Box::new(app::Library::new());
        // SAFETY: `staging` points at a PACKAGE_MAX-byte slot owned by
        // `library`, and the length was checked above.
        unsafe {
            core::ptr::copy_nonoverlapping(package.as_ptr(), library.staging(), package.len())
        };
        if !library.add(package.len()) {
            return Err(LoadError::Invalid);
        }
        let now = 1_000;
        let machine =
            app::Machine::launch(&library, 0, now, frequency_10hz).ok_or(LoadError::Invalid)?;
        Ok(Self {
            library,
            machine: Box::new(machine),
            frame: Box::new(Framebuffer::new()),
            now,
            signal: DEFAULT_SIGNAL,
            frames: 0,
        })
    }

    /// Queue a key press; the app reads it on its next `Api::key` call.
    /// Up to eight presses queue between reads; more are dropped, as on the
    /// simulator.
    pub fn press(&mut self, key: Key) {
        self.machine.press(key.code());
    }

    /// Press each key in turn, letting `gap_ms` pass after each one.
    pub fn press_all(&mut self, keys: &[Key], gap_ms: u32) {
        for &key in keys {
            self.press(key);
            self.run_ms(gap_ms);
        }
    }

    /// Set the simulated signal strength (0–8 S-meter segments).
    pub fn set_signal(&mut self, segments: u8) {
        self.signal = segments;
    }

    /// Advance host time by `ms`, running the app as the radio would.
    /// Stops early once the app finishes or faults.
    pub fn run_ms(&mut self, ms: u32) {
        let mut left = ms;
        while left > 0 && self.is_running() {
            let step = left.min(SLICE_MS);
            left -= step;
            self.now = self.now.wrapping_add(step);
            let input = app::Inputs {
                now: self.now,
                signal: self.signal,
                battery: 74,
                tx_region: clearwave_ui::bandplan::Region::None,
                tx_timeout_ms: 60_000,
            };
            self.machine.run(&mut self.library, &mut self.frame, input);
            if core::mem::take(&mut self.machine.presented) {
                self.frames += 1;
            }
        }
    }

    /// Host milliseconds since power-on, as `Api::now_ms` would report them.
    pub fn now_ms(&self) -> u32 {
        self.now
    }

    pub fn status(&self) -> Status {
        match self.machine.state {
            app::State::Running => Status::Running,
            app::State::Finished => Status::Finished,
            app::State::Stopped => Status::Stopped,
        }
    }

    pub fn is_running(&self) -> bool {
        self.status() == Status::Running
    }

    /// How many times the app has presented a frame to the display.
    pub fn frames_presented(&self) -> u32 {
        self.frames
    }

    /// Whether the pixel at (x, y) is lit. Out-of-range pixels are unlit.
    pub fn pixel(&self, x: usize, y: usize) -> bool {
        self.frame.pixel(x, y)
    }

    /// Lit pixels in the rectangle, clipped to the screen.
    pub fn ink(&self, x: usize, y: usize, w: usize, h: usize) -> usize {
        let (right, bottom) = ((x + w).min(WIDTH), (y + h).min(HEIGHT));
        (y..bottom)
            .flat_map(|py| (x..right).map(move |px| (px, py)))
            .filter(|&(px, py)| self.pixel(px, py))
            .count()
    }

    /// Lit pixels on the whole screen.
    pub fn ink_total(&self) -> usize {
        self.frame
            .pages()
            .iter()
            .map(|b| b.count_ones() as usize)
            .sum()
    }

    /// The screen in ST7565 page layout, as `Api::present` sends it.
    pub fn framebuffer(&self) -> &[u8] {
        self.frame.pages()
    }

    /// The screen as 64 lines of 128 characters: `#` lit, `.` unlit.
    pub fn screen_ascii(&self) -> String {
        let mut out = String::with_capacity((WIDTH + 1) * HEIGHT);
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                out.push(if self.pixel(x, y) { '#' } else { '.' });
            }
            out.push('\n');
        }
        out
    }

    /// The screen as a binary PBM (P4) image, the format of `preview.pbm`.
    pub fn screen_pbm(&self) -> Vec<u8> {
        let mut out = b"P4\n128 64\n".to_vec();
        for y in 0..HEIGHT {
            for byte in 0..WIDTH / 8 {
                let mut bits = 0u8;
                for bit in 0..8 {
                    if self.pixel(byte * 8 + bit, y) {
                        bits |= 0x80 >> bit;
                    }
                }
                out.push(bits);
            }
        }
        out
    }

    /// Compare the screen with a PBM snapshot file. When the file is missing,
    /// or `CLEARWAVE_BLESS=1` is set, write the current screen there instead.
    /// Panics with both screens as ASCII art when they differ.
    pub fn assert_snapshot(&self, path: impl AsRef<std::path::Path>) {
        let path = path.as_ref();
        let actual = self.screen_pbm();
        let bless = std::env::var_os("CLEARWAVE_BLESS").is_some_and(|v| v == "1");
        let expected = match std::fs::read(path) {
            Ok(bytes) if !bless => bytes,
            _ => {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).expect("create snapshot folder");
                }
                std::fs::write(path, &actual).expect("write snapshot");
                return;
            }
        };
        if expected != actual {
            panic!(
                "screen differs from {}\n--- expected\n{}--- actual\n{}\
                 Set CLEARWAVE_BLESS=1 to accept the new screen.",
                path.display(),
                pbm_ascii(&expected),
                self.screen_ascii()
            );
        }
    }

    /// The tuned broadcast FM station in 100 kHz units (e.g. 946 = 94.6 MHz),
    /// or 0 when the app has not tuned the BK1080.
    #[cfg(test)]
    fn fm_station(&self) -> u16 {
        self.machine.fm_station()
    }
}

/// Render a 128×64 P4 PBM as ASCII art, for snapshot diffs.
pub fn pbm_ascii(pbm: &[u8]) -> String {
    let Some(bits) = pbm.strip_prefix(b"P4\n128 64\n") else {
        return "(not a 128x64 P4 PBM)\n".into();
    };
    let mut out = String::new();
    for row in bits.chunks(WIDTH / 8).take(HEIGHT) {
        for byte in row {
            for bit in 0..8 {
                out.push(if byte & (0x80 >> bit) != 0 { '#' } else { '.' });
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The FM Radio package, when a site build has staged it.
    fn fm_radio() -> Option<Vec<u8>> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/clearwave-simulator/apps/fm-radio.cwa"
        );
        let package = std::fs::read(path).ok();
        if package.is_none() {
            eprintln!("skipped: {path} not built");
        }
        package
    }

    #[test]
    fn fm_radio_scans_to_a_station_and_exits() {
        let Some(package) = fm_radio() else { return };
        let mut app = Runner::load(&package).expect("package refused");
        app.run_ms(1_000);
        assert!(app.is_running());
        assert!(app.ink_total() > 50, "the app drew nothing");
        assert!(app.frames_presented() > 0);
        // Side 2 scans the band and plays the strongest station.
        app.press(Key::Side2);
        app.run_ms(90_000);
        assert_eq!(app.status(), Status::Running, "the app stopped");
        assert!(
            app::FM_STATIONS.contains(&app.fm_station()),
            "scan landed on {}",
            app.fm_station()
        );
        app.press(Key::Exit);
        app.run_ms(2_000);
        assert_eq!(app.status(), Status::Finished, "EXIT did not leave the app");
    }

    #[test]
    fn rejects_damaged_packages() {
        assert_eq!(Runner::load(&[]).err(), Some(LoadError::Invalid));
        assert_eq!(
            Runner::load(&vec![0; app::PACKAGE_MAX + 1]).err(),
            Some(LoadError::TooLarge)
        );
        let Some(mut package) = fm_radio() else {
            return;
        };
        let last = package.len() - 1;
        package[last] ^= 0xFF;
        assert_eq!(Runner::load(&package).err(), Some(LoadError::Invalid));
    }

    #[test]
    fn pbm_and_ascii_agree() {
        let Some(package) = fm_radio() else { return };
        let mut app = Runner::load(&package).unwrap();
        app.run_ms(500);
        let pbm = app.screen_pbm();
        assert_eq!(pbm.len(), 10 + 128 * 64 / 8);
        assert_eq!(pbm_ascii(&pbm), app.screen_ascii());
        let lit = app.screen_ascii().matches('#').count();
        assert_eq!(lit, app.ink_total());
        assert_eq!(app.ink(0, 0, SCREEN_WIDTH, SCREEN_HEIGHT), lit);
        assert!(!app.pixel(SCREEN_WIDTH, 0));
    }

    #[test]
    fn key_codes_match_the_api() {
        assert_eq!(Key::Menu.code(), 1);
        assert_eq!(Key::Side2.code(), 8);
        assert_eq!(Key::Digit(0).code(), 10);
        assert_eq!(Key::Digit(9).code(), 19);
    }
}
