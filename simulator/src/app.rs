// SPDX-License-Identifier: Apache-2.0
//! Runs installed apps in the browser. An app is native Cortex-M0+ code, so
//! this module interprets the ARMv6-M Thumb instruction set, serves the same
//! `Api` table as the radio and models the few peripherals apps touch: GPIO,
//! SysTick and the BK1080 broadcast FM receiver on its bit-banged bus.
//!
//! The simulated receiver hears a station on Ridge (145.525 MHz) and four
//! broadcast stations. Nothing here transmits.
#[path = "runtime.rs"]
mod runtime;
use clearwave_ui::app::{CODE_BASE, HEADER_BYTES, STORE_BYTES};

use clearwave_ui::app::Header;
use clearwave_ui::{Framebuffer, draw_text, fill_rect};

/// Apps kept in the simulated flash.
pub const MAX_APPS: usize = 8;
pub const PACKAGE_MAX: usize = 0x2000;

pub struct Library {
    pub services: clearwave_ui::app::runtime::Services,
    headers: [Option<Header>; MAX_APPS],
    packages: [[u8; PACKAGE_MAX]; MAX_APPS + 1],
    stores: [[u8; STORE_BYTES]; MAX_APPS],
    pub len: usize,
}

impl Library {
    pub const fn new() -> Self {
        Self {
            services: clearwave_ui::app::runtime::Services::new(),
            headers: [None; MAX_APPS],
            packages: [[0xFF; PACKAGE_MAX]; MAX_APPS + 1],
            stores: [[0xFF; STORE_BYTES]; MAX_APPS],
            len: 0,
        }
    }

    /// Room for the next package, for the host to copy into.
    pub fn staging(&mut self) -> *mut u8 {
        self.packages[self.len.min(MAX_APPS)].as_mut_ptr()
    }

    /// Accept the staged package when its header and checksums hold.
    pub fn add(&mut self, len: usize) -> bool {
        if self.len >= MAX_APPS || len > PACKAGE_MAX {
            return false;
        }
        let package = &self.packages[self.len][..len];
        let Some(h) = parse(package) else {
            return false;
        };
        let (assets, code) = parts(package, &h);
        if clearwave_ui::app::crc32(assets) != h.asset_crc
            || clearwave_ui::app::crc32(code) != h.code_crc
        {
            return false;
        }
        if (0..self.len).any(|i| self.header(i as u8).is_some_and(|o| o.name == h.name)) {
            return false;
        }
        self.packages[self.len][len..].fill(0xff);
        self.headers[self.len] = Some(h);
        self.len += 1;
        true
    }

    pub fn header(&self, slot: u8) -> Option<Header> {
        *self.headers.get(usize::from(slot))?
    }

    pub fn title(&self, slot: u8) -> Option<[u8; 16]> {
        self.header(slot).map(|h| h.name)
    }
}

fn parse(package: &[u8]) -> Option<Header> {
    let h = Header::parse(package.get(..HEADER_BYTES)?.try_into().ok()?).ok()?;
    let end = HEADER_BYTES + usize::from(h.asset_len) + h.code_len as usize;
    (end == package.len()).then_some(h)
}

fn parts<'a>(package: &'a [u8], h: &Header) -> (&'a [u8], &'a [u8]) {
    let assets = HEADER_BYTES + usize::from(h.asset_len);
    (
        &package[HEADER_BYTES..assets],
        &package[assets..assets + h.code_len as usize],
    )
}

const RAM_BYTES: usize = 0x4000;
/// The API table and its entry points live in an otherwise unused region.
const API_TABLE: u32 = 0x3000_0000;
/// API 5 appends one service dispatcher after the original 42 calls.
const API_CALLS: u32 = 43;
const API_LEVEL: u32 = 5;
/// The frame, mapped for the level 3 `frame` call.
const FRAME_BASE: u32 = 0x3000_2000;
const PRESS: u16 = 1 << 8;
const RELEASE: u16 = 2 << 8;
const TRAP: u32 = 0x3000_0100;
/// Returning here means `main` returned.
const EXIT: u32 = 0x3000_0F00;
const SYST_CVR: u32 = 0xE000_E018;
const HZ_PER_MS: u64 = 48_000;
/// Instructions per host tick; a stuck app cannot freeze the page.
const BUDGET: u32 = 2_000_000;
pub const FM_STATIONS: [u16; 4] = [882, 946, 1015, 1060];
const RIDGE: u32 = 14_552_500;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Running,
    /// `main` returned.
    Finished,
    /// A fault or a panic loop; EXIT leaves.
    Stopped,
}

pub struct Inputs {
    pub now: u32,
    pub signal: u8,
    pub battery: u8,
    /// The owner's band profile and time limit, for simulated transmission.
    pub tx_region: clearwave_ui::bandplan::Region,
    pub tx_timeout_ms: u32,
}

#[derive(Clone, Copy, Default)]
pub struct Tx {
    pub on_air: bool,
    until: u64,
    cut: bool,
    allowed: Option<bool>,
    asking: bool,
}

pub struct Machine {
    runtime: runtime::Runtime,
    r: [u32; 16],
    n: bool,
    z: bool,
    c: bool,
    v: bool,
    ram: [u8; RAM_BYTES],
    cycles: u64,
    /// Host milliseconds when the app started.
    origin: u32,
    keys: [u8; 8],
    queued: usize,
    events: [u16; 16],
    pending: usize,
    /// While `event` waits: the cycle count it gives up at.
    waiting: Option<u64>,
    battery: u8,
    tx_region: clearwave_ui::bandplan::Region,
    tx_timeout_ms: u32,
    pub tx: Tx,
    bk: [u16; 128],
    frame_ptr: *mut Framebuffer,
    /// The lowest address the stack may reach.
    floor: u32,
    pub slot: u8,
    pub state: State,
    pub presented: bool,
    /// Where the app stopped, for diagnostics.
    pub fault: u32,
    tuned: u32,
    start_frequency: u32,
    signal: u8,
    noise: u32,
    gpio: [Port; 3],
    fm: Bk1080,
}

#[derive(Clone, Copy, Default)]
struct Port {
    moder: u32,
    odr: u32,
}

impl Machine {
    pub fn launch(library: &Library, slot: u8, now: u32, frequency: u32) -> Option<Self> {
        let package = library.packages.get(usize::from(slot))?;
        let h = library.header(slot)?;
        let (_, code) = parts(package, &h);
        let mut m = Self {
            runtime: runtime::Runtime {
                minimum: u32::MAX,
                ..Default::default()
            },
            r: [0; 16],
            n: false,
            z: false,
            c: false,
            v: false,
            ram: [0; RAM_BYTES],
            cycles: 0,
            origin: now,
            keys: [0; 8],
            queued: 0,
            events: [0; 16],
            pending: 0,
            waiting: None,
            battery: 74,
            tx_region: clearwave_ui::bandplan::Region::None,
            tx_timeout_ms: 60_000,
            tx: Tx::default(),
            bk: [0; 128],
            frame_ptr: core::ptr::null_mut(),
            floor: CODE_BASE + 0x1000,
            slot,
            state: State::Running,
            presented: false,
            fault: 0,
            tuned: frequency,
            start_frequency: frequency,
            signal: 0,
            noise: 0x2545_F491,
            gpio: [Port::default(); 3],
            fm: Bk1080::new(),
        };
        m.gpio[2] = Port {
            moder: 0b0101 << 10,
            odr: 0x60,
        };
        m.ram[..code.len()].copy_from_slice(code);
        m.r[0] = API_TABLE;
        // As on the radio: a big app's stack starts below the firmware's
        // statics, a classic app's at the top of the simulated RAM.
        m.r[13] = if h.ram_len > 0 {
            0x2000_3880
        } else {
            CODE_BASE + RAM_BYTES as u32
        };
        m.floor = CODE_BASE + if h.ram_len > 0 { h.ram_len } else { 0x1000 };
        m.r[14] = EXIT | 1;
        m.r[15] = CODE_BASE + h.entry;
        Some(m)
    }

    pub fn press(&mut self, code: u8) {
        if self.queued < self.keys.len() {
            self.keys[self.queued] = code;
            self.queued += 1;
        }
        // A click is a press and a release for level 3 events.
        for e in [PRESS | u16::from(code), RELEASE | u16::from(code)] {
            if self.pending < self.events.len() {
                self.events[self.pending] = e;
                self.pending += 1;
            }
        }
    }

    fn now_ms(&self) -> u32 {
        self.origin.wrapping_add((self.cycles / HZ_PER_MS) as u32)
    }

    /// Run until the app's clock reaches the host clock.
    pub fn run(&mut self, library: &mut Library, frame: &mut Framebuffer, input: Inputs) {
        self.signal = input.signal;
        if self.runtime.tuned
            && library.services.watching()
            && !self.tx.on_air
            && self.runtime.rate == 0
            && !self.runtime.tap
        {
            library.services.observe(self.rssi());
        }
        self.battery = input.battery;
        self.tx_region = input.tx_region;
        self.tx_timeout_ms = input.tx_timeout_ms;
        self.frame_ptr = frame;
        let behind = input.now.wrapping_sub(self.now_ms());
        if behind > 250 && behind < u32::MAX / 2 {
            // Too slow to keep up: let the app's time run behind, not stall.
            self.origin = self.origin.wrapping_add(behind - 250);
        }
        let mut budget = BUDGET;
        while self.state == State::Running && budget > 0 {
            let t = self.now_ms().wrapping_sub(input.now);
            if t < u32::MAX / 2 {
                break;
            }
            budget -= 1;
            let pc = self.r[15];
            if let Err(()) = self.step(library, frame) {
                self.fault = pc;
                self.stop(frame);
            }
        }
    }

    fn stop(&mut self, frame: &mut Framebuffer) {
        self.state = State::Stopped;
        fill_rect(frame, 0, 0, 128, 64, false);
        draw_text(frame, 4, 16, 1, b"App stopped", true);
        draw_text(frame, 4, 32, 0, b"EXIT  BACK TO APPS", true);
        self.presented = true;
    }

    fn noise(&mut self) -> u32 {
        let mut x = self.noise;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.noise = x;
        x
    }

    // Memory ---------------------------------------------------------------

    fn ram_index(&self, addr: u32, size: u32) -> Option<usize> {
        let offset = addr.wrapping_sub(CODE_BASE);
        (offset < RAM_BYTES as u32 && offset + size <= RAM_BYTES as u32 && addr % size == 0)
            .then_some(offset as usize)
    }

    fn read(&mut self, addr: u32, size: u32) -> Result<u32, ()> {
        self.cycles += 1;
        if let Some(i) = self.ram_index(addr, size) {
            let b = &self.ram[i..i + size as usize];
            return Ok(match size {
                1 => b[0].into(),
                2 => u16::from_le_bytes([b[0], b[1]]).into(),
                _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
            });
        }
        if addr >= API_TABLE && addr + size <= API_TABLE + 4 + 4 * API_CALLS && addr % size == 0 {
            let offset = addr - API_TABLE;
            let word = if offset < 4 {
                API_LEVEL
            } else {
                TRAP + (offset / 4 - 1) * 2 + 1
            };
            let shifted = word >> ((offset % 4) * 8);
            return Ok(match size {
                1 => shifted & 0xFF,
                2 => shifted & 0xFFFF,
                _ => shifted,
            });
        }
        if let Some(i) = self.frame_index(addr, size) {
            let b = self.frame_bytes();
            return Ok(match size {
                1 => b[i].into(),
                2 => u16::from_le_bytes([b[i], b[i + 1]]).into(),
                _ => u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]),
            });
        }
        if addr == SYST_CVR {
            return Ok(0x00FF_FFFF - (self.cycles as u32 & 0x00FF_FFFF));
        }
        if let Some((port, reg)) = gpio(addr) {
            let p = self.gpio[port];
            return Ok(match reg {
                0x00 => p.moder,
                0x10 if port == 2 => {
                    let bus = self.fm.line(p);
                    (p.odr & !0x60) | (p.odr & 0x20) | if bus { 0x40 } else { 0 }
                }
                0x10 | 0x14 => p.odr,
                _ => 0,
            });
        }
        // Other peripherals read as zero; apps run against a model.
        if (0x4000_0000..0x6000_0000).contains(&addr) || (0xE000_0000..0xE010_0000).contains(&addr)
        {
            return Ok(0);
        }
        Err(())
    }

    fn write(&mut self, addr: u32, size: u32, value: u32) -> Result<(), ()> {
        self.cycles += 1;
        if let Some(i) = self.frame_index(addr, size) {
            let bytes = value.to_le_bytes();
            self.frame_bytes()[i..i + size as usize].copy_from_slice(&bytes[..size as usize]);
            self.presented = true;
            return Ok(());
        }
        if let Some(i) = self.ram_index(addr, size) {
            let bytes = value.to_le_bytes();
            self.ram[i..i + size as usize].copy_from_slice(&bytes[..size as usize]);
            return Ok(());
        }
        if let Some((port, reg)) = gpio(addr) {
            let p = &mut self.gpio[port];
            match reg {
                0x00 => p.moder = value,
                0x14 => p.odr = value & 0xFFFF,
                0x18 => p.odr = (p.odr | (value & 0xFFFF)) & !(value >> 16),
                0x28 => p.odr &= !(value & 0xFFFF),
                _ => {}
            }
            if port == 2 {
                let p = self.gpio[2];
                self.fm.update(p);
            }
            return Ok(());
        }
        if (0x4000_0000..0x6000_0000).contains(&addr) || (0xE000_0000..0xE010_0000).contains(&addr)
        {
            return Ok(());
        }
        Err(())
    }

    fn slice(&self, addr: u32, len: usize) -> Option<core::ops::Range<usize>> {
        // Rust passes empty slices with a placeholder pointer.
        if len == 0 {
            return Some(0..0);
        }
        let start = addr.wrapping_sub(CODE_BASE) as usize;
        (start <= RAM_BYTES && len <= RAM_BYTES - start).then_some(start..start + len)
    }

    // API ------------------------------------------------------------------

    fn arg(&mut self, i: u32) -> Result<u32, ()> {
        if i < 4 {
            Ok(self.r[i as usize])
        } else {
            self.read(self.r[13].wrapping_add((i - 4) * 4), 4)
        }
    }

    fn call(
        &mut self,
        index: u32,
        library: &mut Library,
        frame: &mut Framebuffer,
    ) -> Result<(), ()> {
        self.tx_guard();
        self.runtime.calls = self.runtime.calls.wrapping_add(1);
        self.runtime.minimum = self
            .runtime
            .minimum
            .min(self.r[13].saturating_sub(self.floor));
        let a0 = self.r[0];
        let mut result = 0;
        match index {
            0 => result = self.now_ms(),
            1 => {
                let elapsed = u64::from(a0.min(10_000)) * HZ_PER_MS;
                self.cycles += elapsed;
                self.runtime.waited = self.runtime.waited.wrapping_add(elapsed as u32);
            }
            2 => {
                if self.queued > 0 {
                    result = self.keys[0].into();
                    self.keys.copy_within(1.., 0);
                    self.queued -= 1;
                }
            }
            3 => fill_rect(frame, 0, 0, 128, 64, false),
            4 => {
                let ink = self.arg(4)? & 0xFF != 0;
                fill_rect(
                    frame,
                    (a0 & 0xFF) as usize,
                    (self.r[1] & 0xFF) as usize,
                    (self.r[2] & 0xFF) as usize,
                    (self.r[3] & 0xFF) as usize,
                    ink,
                );
            }
            5 => {
                let len = (self.arg(4)? & 0xFF) as usize;
                let ink = self.arg(5)? & 0xFF != 0;
                let range = self.slice(self.r[3], len).ok_or(())?;
                result = draw_text(
                    frame,
                    (a0 & 0xFF) as usize,
                    (self.r[1] & 0xFF) as usize,
                    self.r[2] as u8,
                    &self.ram[range],
                    ink,
                )
                .min(255) as u32;
            }
            6 => {
                self.presented = true;
                // Give the page a chance to draw this frame.
                self.cycles += HZ_PER_MS;
            }
            7 => {
                let ok = (1_800_000..=130_000_000).contains(&a0) && self.r[1] & 0xFF <= 4;
                if ok {
                    self.runtime.tuned = true;
                    self.tuned = a0;
                }
                result = ok.into();
            }
            8 => {
                let raw = self.rssi();
                library.services.observe(raw);
                result = raw.into();
            }
            9 | 20 => {}
            10 => self.runtime.tap = true,
            12 => {
                self.runtime.tap = false;
                self.runtime.rate = 0;
            }
            11 if self.runtime.rate != 0 => result = 2048,
            15 if self.runtime.rate != 0 || self.tx.on_air => result = 0,
            11 => {
                let tone = if self.hears() {
                    let phase = (self.cycles / 48) % 1000;
                    let wave = if phase < 500 { 300 } else { -300i32 };
                    wave * i32::from(self.signal) / 8
                } else {
                    0
                };
                result = (2048 + tone + (self.noise() % 64) as i32 - 32) as u32;
            }
            13 => {
                let (offset, buffer, len) = (a0 & 0xFFFF, self.r[1], (self.r[2] & 0xFFFF) as usize);
                let h = library.header(self.slot).ok_or(())?;
                let (assets, _) = parts(&library.packages[usize::from(self.slot)], &h);
                let available = assets.get(offset as usize..).unwrap_or(&[]);
                let n = available.len().min(len);
                let range = self.slice(buffer, n).ok_or(())?;
                self.ram[range].copy_from_slice(&available[..n]);
                result = n as u32;
            }
            14 => {
                let range = self.slice(a0, STORE_BYTES).ok_or(())?;
                self.ram[range].copy_from_slice(&library.stores[usize::from(self.slot)]);
            }
            15 => {
                let range = self.slice(a0, STORE_BYTES).ok_or(())?;
                library.stores[usize::from(self.slot)].copy_from_slice(&self.ram[range]);
                result = 1;
            }
            16 => result = self.start_frequency,
            17 => self.fm.tenths = (a0 & 0xFFFF) as u16,
            18 => result = FM_STATIONS.contains(&self.fm.tenths).into(),
            19 => {
                result = if a0 & 0xFF == 0 && self.signal > 0 {
                    RIDGE
                } else {
                    0
                }
            }
            42 => result = self.service(library)?,
            21..=41 => match self.level3(index, frame)? {
                Some(r) => result = r,
                // Still waiting: run this call again on the next step.
                None => return Ok(()),
            },
            _ => return Err(()),
        }
        self.r[0] = result;
        self.r[15] = self.r[14] & !1;
        Ok(())
    }

    fn frame_index(&self, addr: u32, size: u32) -> Option<usize> {
        let offset = addr.wrapping_sub(FRAME_BASE);
        (!self.frame_ptr.is_null() && offset < 1024 && offset + size <= 1024)
            .then_some(offset as usize)
    }

    fn frame_bytes(&mut self) -> &mut [u8; 1024] {
        // SAFETY: set by `run` to the frame it was given for this slice; the
        // Framebuffer is a transparent wrapper around its page bytes.
        unsafe { &mut *self.frame_ptr.cast::<[u8; 1024]>() }
    }

    fn plot(frame: &mut Framebuffer, x: i32, y: i32, ink: u32) {
        if !(0..128).contains(&x) || !(0..64).contains(&y) {
            return;
        }
        let (x, y) = (x as usize, y as usize);
        let on = match ink {
            0 => false,
            1 => true,
            _ => !frame.pixel(x, y),
        };
        fill_rect(frame, x, y, 1, 1, on);
    }

    fn tx_guard(&mut self) {
        if self.tx.on_air && self.cycles >= self.tx.until {
            self.tx.on_air = false;
            self.tx.cut = true;
        }
    }

    fn next_event(&mut self) -> Option<u16> {
        (self.pending > 0).then(|| {
            let e = self.events[0];
            self.events.copy_within(1.., 0);
            self.pending -= 1;
            e
        })
    }

    /// Level 3 calls. `None` means the call is waiting and must run again.
    fn level3(&mut self, index: u32, frame: &mut Framebuffer) -> Result<Option<u32>, ()> {
        self.tx_guard();
        let (a0, a1, a2, a3) = (self.r[0], self.r[1], self.r[2], self.r[3]);
        let byte = |v: u32| (v & 0xFF) as i32;
        Ok(Some(match index {
            21 => {
                if let Some(e) = self.next_event() {
                    self.waiting = None;
                    return Ok(Some(e.into()));
                }
                let deadline = *self
                    .waiting
                    .get_or_insert(self.cycles + u64::from(a0) * HZ_PER_MS);
                if self.cycles >= deadline {
                    self.waiting = None;
                    return Ok(Some(0));
                }
                self.cycles += HZ_PER_MS;
                return Ok(None);
            }
            22 => {
                Self::plot(frame, byte(a0), byte(a1), a2 & 0xFF);
                0
            }
            23 => {
                let ink = self.arg(4)? & 0xFF;
                let (mut x, mut y, x1, y1) = (byte(a0), byte(a1), byte(a2), byte(a3));
                let (dx, dy) = ((x1 - x).abs(), -(y1 - y).abs());
                let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
                let mut err = dx + dy;
                loop {
                    Self::plot(frame, x, y, ink);
                    if x == x1 && y == y1 {
                        break;
                    }
                    let e2 = 2 * err;
                    if e2 >= dy {
                        err += dy;
                        x += sx;
                    }
                    if e2 <= dx {
                        err += dx;
                        y += sy;
                    }
                }
                0
            }
            24 => {
                for y in byte(a1)..byte(a1) + byte(a3) {
                    for x in byte(a0)..byte(a0) + byte(a2) {
                        Self::plot(frame, x, y, 2);
                    }
                }
                0
            }
            25 => {
                let (bits, ink) = (self.arg(4)?, self.arg(5)? & 0xFF);
                let (w, h) = (byte(a2) as usize, byte(a3) as usize);
                let stride = w.div_ceil(8);
                let range = self.slice(bits, stride * h).ok_or(())?;
                for row in 0..h {
                    for col in 0..w {
                        if self.ram[range.start + row * stride + col / 8] & (0x80 >> (col % 8)) != 0
                        {
                            Self::plot(frame, byte(a0) + col as i32, byte(a1) + row as i32, ink);
                        }
                    }
                }
                0
            }
            26 => {
                // Measure by drawing into a scratch frame: exact for every font.
                let range = self.slice(a1, (a2 & 0xFF) as usize).ok_or(())?;
                let mut scratch = Framebuffer::new();
                draw_text(&mut scratch, 0, 0, a0 as u8, &self.ram[range], true);
                (0..128usize)
                    .rev()
                    .find(|&x| (0..64).any(|y| scratch.pixel(x, y)))
                    .map_or(0, |x| x as u32 + 1)
            }
            27 => FRAME_BASE,
            28 => match a0 & 0x7F {
                0x67 => self.rssi().into(),
                r => self.bk[r as usize].into(),
            },
            29 => {
                let (reg, value) = (a0 & 0x7F, (a1 & 0xFFFF) as u16);
                let refused = match reg {
                    0x36 => value != 0,
                    0x33 => value & 0x20 != 0,
                    0x38 | 0x39 | 0x30 => self.tx.on_air,
                    _ => false,
                };
                if !refused {
                    self.bk[reg as usize] = value;
                }
                (!refused).into()
            }
            30 => {
                let (start, step, out, count, settle) =
                    (a0, a1, a2, a3 & 0xFFFF, self.arg(4)? & 0xFFFF);
                if self.tx.on_air {
                    return Ok(Some(0));
                }
                let range = self.slice(out, count as usize * 2).ok_or(())?;
                for i in 0..count {
                    let f = start.wrapping_add(step.wrapping_mul(i));
                    if !(1_800_000..=130_000_000).contains(&f) {
                        return Ok(Some(i));
                    }
                    let near = f.abs_diff(RIDGE) <= 625 && self.signal > 0;
                    let raw = 70
                        + (self.noise() % 10) as u16
                        + if near { u16::from(self.signal) * 24 } else { 0 };
                    let at = range.start + i as usize * 2;
                    self.ram[at..at + 2].copy_from_slice(&raw.to_le_bytes());
                    self.cycles += u64::from(settle) * 48 + 400;
                }
                count
            }
            31 => {
                self.cycles += u64::from(a1 & 0xFFFF) * HZ_PER_MS;
                0
            }
            32 => u32::from(self.battery) << 16 | (650 + u32::from(self.battery) * 190 / 100),
            33 => 0,
            34 => match self.noise() ^ self.cycles as u32 {
                0 => 1,
                x => x,
            },
            35 => self.cycles as u32,
            36 => self.r[13].saturating_sub(self.floor),
            37 => return Ok(self.tx_begin(a0, frame)),
            38 | 39 => 0,
            40 => {
                self.tx.on_air = false;
                if core::mem::take(&mut self.tx.cut) {
                    2
                } else {
                    0
                }
            }
            41 => {
                if self.tx.on_air {
                    1
                } else if self.tx.cut {
                    2
                } else {
                    0
                }
            }
            _ => return Err(()),
        }))
    }

    /// Simulated transmission: the owner's prompt, band profile, battery and
    /// time limit apply as on the radio. Nothing is sent.
    fn tx_begin(&mut self, frequency: u32, frame: &mut Framebuffer) -> Option<u32> {
        if self.tx.on_air {
            return Some(1);
        }
        if self.tx.allowed.is_none() {
            if !self.tx.asking {
                self.tx.asking = true;
                self.pending = 0;
                fill_rect(frame, 0, 0, 128, 64, false);
                draw_text(frame, 2, 4, 1, b"This app", true);
                draw_text(frame, 2, 20, 1, b"wants to transmit", true);
                draw_text(frame, 2, 34, 0, b"SIMULATED: NOTHING IS SENT", true);
                fill_rect(frame, 0, 55, 128, 9, true);
                draw_text(frame, 2, 57, 0, b"M ALLOW    EXIT DENY", false);
                self.presented = true;
            }
            while let Some(e) = self.next_event() {
                match e {
                    0x101 => self.tx.allowed = Some(true),
                    0x102 => self.tx.allowed = Some(false),
                    _ => continue,
                }
                break;
            }
            if self.tx.allowed.is_none() {
                self.cycles += HZ_PER_MS;
                return None;
            }
            self.tx.asking = false;
            self.queued = 0;
            self.pending = 0;
        }
        if self.tx.allowed != Some(true) {
            return Some(4);
        }
        if clearwave_ui::bandplan::check(self.tx_region, frequency).is_err() || self.battery == 0 {
            return Some(5);
        }
        self.runtime.rate = 0;
        self.runtime.tap = false;
        self.runtime.tuned = false;
        self.tx.on_air = true;
        self.tx.cut = false;
        self.tx.until = self.cycles + u64::from(self.tx_timeout_ms) * HZ_PER_MS;
        Some(0)
    }

    fn hears(&self) -> bool {
        self.tuned.abs_diff(RIDGE) <= 625 && self.signal > 0
    }

    fn rssi(&mut self) -> u16 {
        let floor = 70 + (self.noise() % 10) as u16;
        if self.hears() {
            floor + u16::from(self.signal) * 24
        } else {
            floor
        }
    }

    // Interpreter ----------------------------------------------------------

    fn flags_nz(&mut self, x: u32) {
        self.n = x >> 31 != 0;
        self.z = x == 0;
    }

    fn adc(&mut self, a: u32, b: u32, carry: bool) -> u32 {
        let wide = u64::from(a) + u64::from(b) + u64::from(carry);
        let r = wide as u32;
        self.flags_nz(r);
        self.c = wide >> 32 != 0;
        self.v = ((a ^ r) & (b ^ r)) >> 31 != 0;
        r
    }

    fn branch(&mut self, target: u32) {
        self.r[15] = target & !1;
        self.cycles += 2;
    }

    fn shift(&mut self, kind: u32, x: u32, amount: u32, flags: bool) -> u32 {
        let (r, carry) = match (kind, amount) {
            (_, 0) => (x, self.c),
            (0, 1..=31) => (x << amount, (x >> (32 - amount)) & 1 != 0),
            (0, 32) => (0, x & 1 != 0),
            (0, _) => (0, false),
            (1, 1..=31) => (x >> amount, (x >> (amount - 1)) & 1 != 0),
            (1, 32) => (0, x >> 31 != 0),
            (1, _) => (0, false),
            (2, 1..=31) => (((x as i32) >> amount) as u32, (x >> (amount - 1)) & 1 != 0),
            (2, _) => (((x as i32) >> 31) as u32, x >> 31 != 0),
            _ => {
                let a = amount % 32;
                let r = x.rotate_right(a);
                (r, r >> 31 != 0)
            }
        };
        if flags {
            self.c = carry;
            self.flags_nz(r);
        }
        r
    }

    fn condition(&self, cond: u32) -> bool {
        let r = match cond >> 1 {
            0 => self.z,
            1 => self.c,
            2 => self.n,
            3 => self.v,
            4 => self.c && !self.z,
            5 => self.n == self.v,
            6 => !self.z && self.n == self.v,
            _ => true,
        };
        if cond & 1 != 0 && cond != 15 { !r } else { r }
    }

    fn step(&mut self, library: &mut Library, frame: &mut Framebuffer) -> Result<(), ()> {
        let pc = self.r[15];
        if pc & !0xFF == TRAP & !0xFF && pc < TRAP + API_CALLS * 2 {
            return self.call((pc - TRAP) / 2, library, frame);
        }
        if pc == EXIT {
            if let Some(next) = self.runtime.next.take() {
                return self.next_module(library, next);
            }
            self.state = State::Finished;
            return Ok(());
        }
        let op = self.read(pc, 2)?;
        self.r[15] = pc + 2;
        let p = pc + 4; // the architectural PC value
        let rd = (op & 7) as usize;
        let rn = ((op >> 3) & 7) as usize;
        match op >> 11 {
            0b00000..=0b00010 => {
                let imm = (op >> 6) & 31;
                let kind = op >> 11;
                let amount = if kind != 0 && imm == 0 { 32 } else { imm };
                let r = self.shift(kind, self.r[rn], amount, true);
                self.r[rd] = r;
            }
            0b00011 => {
                let b = if op & 0x400 != 0 {
                    (op >> 6) & 7
                } else {
                    self.r[((op >> 6) & 7) as usize]
                };
                self.r[rd] = if op & 0x200 != 0 {
                    self.adc(self.r[rn], !b, true)
                } else {
                    self.adc(self.r[rn], b, false)
                };
            }
            0b00100..=0b00111 => {
                let d = ((op >> 8) & 7) as usize;
                let imm = op & 0xFF;
                match (op >> 11) & 3 {
                    0 => {
                        self.r[d] = imm;
                        self.flags_nz(imm);
                    }
                    1 => {
                        self.adc(self.r[d], !imm, true);
                    }
                    2 => self.r[d] = self.adc(self.r[d], imm, false),
                    _ => self.r[d] = self.adc(self.r[d], !imm, true),
                }
            }
            0b01000 => {
                if op & 0x400 == 0 {
                    let (a, b) = (self.r[rd], self.r[rn]);
                    let op4 = (op >> 6) & 15;
                    let r = match op4 {
                        0 | 8 => a & b,
                        1 => a ^ b,
                        2 => self.shift(0, a, b & 0xFF, true),
                        3 => self.shift(1, a, b & 0xFF, true),
                        4 => self.shift(2, a, b & 0xFF, true),
                        5 => self.adc(a, b, self.c),
                        6 => self.adc(a, !b, self.c),
                        7 => self.shift(3, a, b & 0xFF, true),
                        9 => self.adc(0, !b, true),
                        10 => self.adc(a, !b, true),
                        11 => self.adc(a, b, false),
                        12 => a | b,
                        13 => a.wrapping_mul(b),
                        14 => a & !b,
                        _ => !b,
                    };
                    if matches!(op4, 0 | 1 | 8 | 12 | 13 | 14 | 15) {
                        self.flags_nz(r);
                    }
                    if !matches!(op4, 8 | 10 | 11) {
                        self.r[rd] = r;
                    }
                } else {
                    let d = (rd | ((op as usize >> 4) & 8)) as usize;
                    let m = ((op >> 3) & 15) as usize;
                    let read = |s: &Self, i: usize| if i == 15 { p } else { s.r[i] };
                    match (op >> 8) & 3 {
                        0 => {
                            let r = read(self, d).wrapping_add(read(self, m));
                            if d == 15 {
                                self.branch(r);
                            } else {
                                self.r[d] = r;
                            }
                        }
                        1 => {
                            self.adc(read(self, d), !read(self, m), true);
                        }
                        2 => {
                            let r = read(self, m);
                            if d == 15 {
                                self.branch(r);
                            } else {
                                self.r[d] = r;
                            }
                        }
                        _ => {
                            let target = read(self, m);
                            if op & 0x80 != 0 {
                                self.r[14] = (pc + 2) | 1;
                            }
                            self.branch(target);
                        }
                    }
                }
            }
            0b01001 => {
                let d = ((op >> 8) & 7) as usize;
                self.r[d] = self.read((p & !3) + (op & 0xFF) * 4, 4)?;
            }
            0b01010 | 0b01011 => {
                let addr = self.r[rn].wrapping_add(self.r[((op >> 6) & 7) as usize]);
                match (op >> 9) & 7 {
                    0 => self.write(addr, 4, self.r[rd])?,
                    1 => self.write(addr, 2, self.r[rd])?,
                    2 => self.write(addr, 1, self.r[rd])?,
                    3 => self.r[rd] = self.read(addr, 1)? as u8 as i8 as u32,
                    4 => self.r[rd] = self.read(addr, 4)?,
                    5 => self.r[rd] = self.read(addr, 2)?,
                    6 => self.r[rd] = self.read(addr, 1)?,
                    _ => self.r[rd] = self.read(addr, 2)? as u16 as i16 as u32,
                }
            }
            0b01100..=0b10001 => {
                let imm = (op >> 6) & 31;
                let (size, load) = match op >> 11 {
                    0b01100 => (4, false),
                    0b01101 => (4, true),
                    0b01110 => (1, false),
                    0b01111 => (1, true),
                    0b10000 => (2, false),
                    _ => (2, true),
                };
                let addr = self.r[rn].wrapping_add(imm * size);
                if load {
                    self.r[rd] = self.read(addr, size)?;
                } else {
                    self.write(addr, size, self.r[rd])?;
                }
            }
            0b10010 | 0b10011 => {
                let d = ((op >> 8) & 7) as usize;
                let addr = self.r[13].wrapping_add((op & 0xFF) * 4);
                if op & 0x800 != 0 {
                    self.r[d] = self.read(addr, 4)?;
                } else {
                    self.write(addr, 4, self.r[d])?;
                }
            }
            0b10100 => self.r[((op >> 8) & 7) as usize] = (p & !3) + (op & 0xFF) * 4,
            0b10101 => self.r[((op >> 8) & 7) as usize] = self.r[13].wrapping_add((op & 0xFF) * 4),
            0b10110 | 0b10111 => self.misc(op)?,
            0b11000 | 0b11001 => {
                let n = ((op >> 8) & 7) as usize;
                let list = op & 0xFF;
                let mut addr = self.r[n];
                for i in 0..8 {
                    if list & (1 << i) != 0 {
                        if op & 0x800 != 0 {
                            self.r[i] = self.read(addr, 4)?;
                        } else {
                            self.write(addr, 4, self.r[i])?;
                        }
                        addr = addr.wrapping_add(4);
                    }
                }
                if op & 0x800 == 0 || list & (1 << n) == 0 {
                    self.r[n] = addr;
                }
            }
            0b11010 | 0b11011 => {
                let cond = (op >> 8) & 15;
                if cond >= 14 {
                    return Err(());
                }
                if self.condition(cond) {
                    self.branch(p.wrapping_add(((op & 0xFF) as u8 as i8 as u32).wrapping_mul(2)));
                }
            }
            0b11100 => {
                let offset = (((op & 0x7FF) << 21) as i32 >> 20) as u32;
                let target = p.wrapping_add(offset);
                if target == pc {
                    // `b .`: a panic or a deliberate halt.
                    return Err(());
                }
                self.branch(target);
            }
            0b11110 => {
                let op2 = self.read(pc + 2, 2)?;
                self.r[15] = pc + 4;
                if op2 & 0xD000 == 0xD000 {
                    let s = (op >> 10) & 1;
                    let i1 = !((op2 >> 13) & 1 ^ s) & 1;
                    let i2 = !((op2 >> 11) & 1 ^ s) & 1;
                    let imm = (s << 24)
                        | (i1 << 23)
                        | (i2 << 22)
                        | ((op & 0x3FF) << 12)
                        | ((op2 & 0x7FF) << 1);
                    let offset = ((imm << 7) as i32 >> 7) as u32;
                    self.r[14] = (pc + 4) | 1;
                    self.branch((pc + 4).wrapping_add(offset));
                } else if op & 0xFFF0 == 0xF3E0 {
                    self.r[((op2 >> 8) & 15) as usize] = 0; // MRS
                } else if op & 0xFFE0 != 0xF380 && op != 0xF3BF {
                    return Err(());
                }
            }
            _ => return Err(()),
        }
        self.cycles += 1;
        Ok(())
    }

    fn misc(&mut self, op: u32) -> Result<(), ()> {
        let rd = (op & 7) as usize;
        let rm = ((op >> 3) & 7) as usize;
        match (op >> 8) & 15 {
            0b0000 => {
                let imm = (op & 0x7F) * 4;
                self.r[13] = if op & 0x80 != 0 {
                    self.r[13].wrapping_sub(imm)
                } else {
                    self.r[13].wrapping_add(imm)
                };
            }
            0b0010 => {
                let x = self.r[rm];
                self.r[rd] = match (op >> 6) & 3 {
                    0 => x as u16 as i16 as u32,
                    1 => x as u8 as i8 as u32,
                    2 => x & 0xFFFF,
                    _ => x & 0xFF,
                };
            }
            0b0100 | 0b0101 => {
                let list = (op & 0xFF) | if op & 0x100 != 0 { 1 << 14 } else { 0 };
                let mut addr = self.r[13].wrapping_sub(list.count_ones() * 4);
                self.r[13] = addr;
                for i in 0..15 {
                    if list & (1 << i) != 0 {
                        self.write(addr, 4, self.r[i])?;
                        addr = addr.wrapping_add(4);
                    }
                }
            }
            0b0110 => {} // CPS
            0b1010 => {
                let x = self.r[rm];
                self.r[rd] = match (op >> 6) & 3 {
                    0 => x.swap_bytes(),
                    1 => ((x & 0x00FF_00FF) << 8) | ((x >> 8) & 0x00FF_00FF),
                    3 => (x as u16).swap_bytes() as i16 as u32,
                    _ => return Err(()),
                };
            }
            0b1100 | 0b1101 => {
                let mut addr = self.r[13];
                for i in 0..8 {
                    if op & (1 << i) != 0 {
                        self.r[i] = self.read(addr, 4)?;
                        addr = addr.wrapping_add(4);
                    }
                }
                if op & 0x100 != 0 {
                    let target = self.read(addr, 4)?;
                    addr += 4;
                    self.r[13] = addr;
                    self.branch(target);
                } else {
                    self.r[13] = addr;
                }
            }
            0b1110 => return Err(()), // BKPT
            0b1111 => {}              // NOP, WFI and other hints
            _ => return Err(()),
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn fm_station(&self) -> u16 {
        self.fm.station()
    }
}

/// (port index, register offset) for GPIOA, GPIOB and GPIOF.
fn gpio(addr: u32) -> Option<(usize, u32)> {
    let port = match addr & !0x3FF {
        0x5000_0000 => 0,
        0x5000_0400 => 1,
        0x5000_1400 => 2,
        _ => return None,
    };
    Some((port, addr & 0x3FF))
}

/// The BK1080 broadcast receiver on PF5 (clock) and PF6 (data). Its register
/// file is addressed in the second byte, with the direction in bit 0.
struct Bk1080 {
    regs: [u16; 32],
    scl: bool,
    sda: bool,
    /// The chip pulls the data line low.
    low: bool,
    phase: Phase,
    bits: u8,
    value: u8,
    index: u8,
    register: u8,
    reading: bool,
    acked: bool,
    sent: u8,
    pending: u8,
    tenths: u16,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Receive,
    Ack,
    Send,
    MasterAck,
}

impl Bk1080 {
    const fn new() -> Self {
        Self {
            regs: [0; 32],
            scl: true,
            sda: true,
            low: false,
            phase: Phase::Idle,
            bits: 0,
            value: 0,
            index: 0,
            register: 0,
            reading: false,
            acked: false,
            sent: 0,
            pending: 0,
            tenths: 875,
        }
    }

    fn line(&self, port: Port) -> bool {
        let driven = (port.moder >> 12) & 3 == 1;
        (!driven || port.odr & 0x40 != 0) && !self.low
    }

    fn station(&self) -> u16 {
        let band = (self.regs[5] >> 6) & 3;
        let base = match band {
            0 => 875,
            1 => 760,
            _ => 640,
        };
        base + (self.regs[3] & 0x3FF)
    }

    fn read_register(&self, register: u8) -> u16 {
        let station = self.station();
        let distance = FM_STATIONS
            .iter()
            .map(|s| s.abs_diff(station))
            .min()
            .unwrap_or(99);
        match register {
            // Tune complete, strength in the low byte.
            10 => {
                0x4000
                    | match distance {
                        0 => 48,
                        1 => 20,
                        _ => 6 + station % 5,
                    }
            }
            // Frequency offset in the upper bits, SNR in the low nibble.
            7 => {
                if distance == 0 {
                    0x0008
                } else {
                    0x0F01
                }
            }
            r => self.regs.get(usize::from(r)).copied().unwrap_or(0),
        }
    }

    fn next_byte(&mut self) -> u8 {
        let word = self.read_register(self.register);
        let b = if self.sent % 2 == 0 {
            (word >> 8) as u8
        } else {
            word as u8
        };
        if self.sent % 2 == 1 {
            self.register = self.register.wrapping_add(1) & 31;
        }
        self.sent = self.sent.wrapping_add(1);
        b
    }

    fn update(&mut self, port: Port) {
        let scl = port.odr & 0x20 != 0;
        let sda = self.line(port);
        let (was_scl, was_sda) = (self.scl, self.sda);
        self.scl = scl;
        self.sda = sda;
        if scl && was_scl && sda != was_sda {
            // START while the clock is high and data falls; STOP when it rises.
            self.phase = if sda { Phase::Idle } else { Phase::Receive };
            self.bits = 0;
            self.value = 0;
            self.index = 0;
            self.sent = 0;
            self.reading = false;
            self.low = false;
            return;
        }
        if scl && !was_scl {
            match self.phase {
                Phase::Receive => {
                    self.value = (self.value << 1) | u8::from(sda);
                    self.bits += 1;
                }
                Phase::Send => self.bits += 1,
                Phase::MasterAck => self.acked = !sda,
                _ => {}
            }
        } else if !scl && was_scl {
            match self.phase {
                Phase::Receive if self.bits == 8 => {
                    let byte = self.value;
                    match self.index {
                        0 if byte & 0xFE != 0x80 => {
                            self.phase = Phase::Idle;
                            return;
                        }
                        0 => {}
                        1 => {
                            self.register = (byte >> 1) & 31;
                            self.reading = byte & 1 != 0;
                        }
                        i if i % 2 == 0 => self.pending = byte,
                        _ => {
                            let r = usize::from(self.register);
                            self.regs[r] = u16::from(self.pending) << 8 | u16::from(byte);
                            self.register = (self.register + 1) & 31;
                        }
                    }
                    self.index = self.index.saturating_add(1);
                    self.phase = Phase::Ack;
                    self.low = true;
                }
                Phase::Ack => {
                    self.low = false;
                    if self.reading {
                        self.start_send();
                    } else {
                        self.phase = Phase::Receive;
                        self.bits = 0;
                        self.value = 0;
                    }
                }
                Phase::Send if self.bits < 8 => self.low = self.value & (0x80 >> self.bits) == 0,
                Phase::Send => {
                    self.low = false;
                    self.acked = false;
                    self.phase = Phase::MasterAck;
                }
                Phase::MasterAck => {
                    if self.acked {
                        self.start_send();
                    } else {
                        self.phase = Phase::Idle;
                    }
                }
                _ => {}
            }
        }
        self.sda = self.line(port);
    }

    fn start_send(&mut self) {
        self.value = self.next_byte();
        self.bits = 0;
        self.phase = Phase::Send;
        self.low = self.value & 0x80 == 0;
    }
}
