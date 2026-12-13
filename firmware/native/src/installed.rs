// SPDX-License-Identifier: Apache-2.0
//! Installed apps on the radio: find them in the app area of the external
//! flash, install one over the cable after the owner approves it on the
//! keypad, and run one.
//!
//! An app is trusted native code. It runs from the 4 KiB RAM window at
//! `app::CODE_BASE`, on the firmware's stack, and talks to the radio through
//! the [`Api`] table. Nothing below isolates it: install only apps you trust.
//!
//! Fusion's own apps (`FAP1` slots) are never erased or written. A slot is
//! chosen in this order: the ClearWave app with the same name (an update),
//! then a blank slot. Unrecognised headers are preserved.

use clearwave_storage::{FlashRead, FlashWrite, Storage, commit_patch};
use clearwave_ui::app::{
    self, ASSET_OFFSET, Api, CODE_BASE, CODE_OFFSET, HEADER_BYTES, Header, SLOTS, STORE_BYTES,
    STORE_OFFSET, Slot, key, slot_base,
};
use clearwave_ui::{Framebuffer, MAX_INSTALLED, Modulation, slots};

use crate::board::{self, AudioTap};
use crate::flash::SpiFlash;
use crate::keypad::{self, Button, Keys};
use crate::lcd::Display;
use crate::receive::{self, Receiver};

#[path = "services.rs"]
mod services;
pub use services::observe;

type Flash = Storage<SpiFlash>;

fn read_header(flash: &mut SpiFlash, slot: u8) -> Option<[u8; HEADER_BYTES]> {
    let mut b = [0u8; HEADER_BYTES];
    flash.read(slot_base(slot), &mut b).then_some(b)
}

pub fn title(storage: &mut Flash, slot: u8) -> Option<[u8; 16]> {
    storage.with_flash(|flash| {
        let header = Header::parse(&read_header(flash, slot)?).ok()?;
        Some(header.name)
    })
}

/// The ClearWave apps in flash, in slot order.
pub fn scan(storage: &mut Flash, out: &mut [u8; MAX_INSTALLED]) -> (usize, usize) {
    storage.with_flash(|flash| {
        let mut n = 0;
        let mut free = 0;
        for slot in 0..SLOTS {
            if n == MAX_INSTALLED {
                break;
            }
            let Some(b) = read_header(flash, slot) else {
                continue;
            };
            if b.iter().all(|v| *v == 0xff) {
                free += 1;
            } else if let Slot::ClearWave(_) = Slot::classify(&b) {
                out[n] = slot;
                n += 1;
            }
        }
        (n, MAX_INSTALLED.min(n + free))
    })
}

/// CRC-32 of `len` bytes of flash, read in pieces.
fn flash_crc(flash: &mut SpiFlash, address: u32, len: u32) -> Option<u32> {
    flash_crc_parts(flash, &[(address, len)])
}

/// CRC-32 over several spans of flash, in order.
fn flash_crc_parts(flash: &mut SpiFlash, parts: &[(u32, u32)]) -> Option<u32> {
    let mut crc = !0;
    let mut buf = [0u8; 64];
    for &(address, len) in parts {
        let mut done = 0;
        while done < len {
            let n = (len - done).min(64) as usize;
            if !flash.read(address + done, &mut buf[..n]) {
                return None;
            }
            crc = app::crc32_update(crc, &buf[..n]);
            done += n as u32;
        }
    }
    Some(crc ^ !0)
}

/// Where a package's code lives in its slot, as slot offsets and lengths:
/// one span for a classic app, two around the settings store for a big one.
fn code_parts(h: &Header) -> [(u32, u32); 2] {
    if h.big() {
        h.big_code_parts()
    } else {
        [(CODE_OFFSET, h.code_len), (CODE_OFFSET + h.code_len, 0)]
    }
}

/// Program any span, split at 256-byte page boundaries.
fn program_span(flash: &mut SpiFlash, mut address: u32, mut data: &[u8]) -> bool {
    while !data.is_empty() {
        let room = (((address | 0xFF) + 1) - address) as usize;
        let n = room.min(data.len());
        if !flash.program(address, &data[..n]) {
            return false;
        }
        address += n as u32;
        data = &data[n..];
    }
    true
}

/// An install the Lab has offered. Nothing is written before `approve`.
pub struct Install {
    header: Header,
    raw: [u8; HEADER_BYTES],
    slot: Option<u8>,
    /// Stream offset of the next byte: assets first, then code.
    next: u32,
    /// The replaced app's settings, carried over on an update.
    store: Option<[u8; STORE_BYTES]>,
}

/// Replies to the Lab, message 0x7c90.
pub mod status {
    /// Shown on the radio, waiting for the owner.
    pub const WAITING: u8 = 0;
    /// The radio is locked, busy, or on a screen only its own keys may use.
    pub const REFUSED: u8 = 1;
    pub const BAD_HEADER: u8 = 2;
    /// Approved and erased: send data from offset 0.
    pub const READY: u8 = 3;
    /// The owner said no.
    pub const DECLINED: u8 = 4;
    pub const NO_SLOT: u8 = 5;
    pub const WRITE_FAILED: u8 = 6;
    pub const INSTALLED: u8 = 7;
    pub const VERIFY_FAILED: u8 = 8;
    /// Removal (0x7c95 and 0x7c97): the app's slot is blank again.
    pub const REMOVED: u8 = 9;
    /// The slot no longer holds a removable app with that name.
    pub const NOT_FOUND: u8 = 10;
}

/// The slot map: kind and title of `slot` (message 0x7c96).
pub fn describe(storage: &mut Flash, slot: u8) -> (u8, [u8; 16]) {
    storage.with_flash(|flash| match read_header(flash, slot) {
        Some(b) => (slots::kind(Slot::classify(&b)), slots::label(&b)),
        None => (slots::kind::UNREADABLE, [0; 16]),
    })
}

/// `Some(fusion)` when `slot` holds a ClearWave or Fusion app with this
/// title; unrecognised and blank slots are never offered for removal.
pub fn removable(storage: &mut Flash, slot: u8, name: &[u8; 16]) -> Option<bool> {
    if slot >= SLOTS {
        return None;
    }
    storage.with_flash(|flash| {
        let b = read_header(flash, slot)?;
        let kind = Slot::classify(&b);
        (slots::removable(kind) && slots::title(&b) == *name).then_some(kind == Slot::Fusion)
    })
}

/// Apps left by the previous firmware (Fusion `FAP1` headers).
pub fn fusion_count(storage: &mut Flash) -> u8 {
    storage.with_flash(|flash| {
        (0..SLOTS)
            .filter(|&slot| {
                read_header(flash, slot).is_some_and(|b| Slot::classify(&b) == Slot::Fusion)
            })
            .count() as u8
    })
}

/// Previous-firmware apps and unrecognised (but readable) slots.
pub fn slot_counts(storage: &mut Flash) -> (u8, u8) {
    storage.with_flash(|flash| {
        let (mut fusion, mut other) = (0, 0);
        for slot in 0..SLOTS {
            match read_header(flash, slot).map(|b| Slot::classify(&b)) {
                Some(Slot::Fusion) => fusion += 1,
                Some(Slot::Other) => other += 1,
                _ => {}
            }
        }
        (fusion, other)
    })
}

/// Free every slot that holds neither a ClearWave app nor nothing: erase
/// previous-firmware apps and unrecognised data after the owner confirmed it
/// in Lab. Each slot is checked again right before its erase; ClearWave apps,
/// blank and unreadable slots are left alone. The first failure stops the run
/// and is never retried. Returns the status and how many slots were freed.
pub fn free_slots(storage: &mut Flash) -> (u8, u8) {
    storage.with_flash(|flash| {
        let mut freed = 0;
        for slot in 0..SLOTS {
            if !matches!(
                read_header(flash, slot).map(|b| Slot::classify(&b)),
                Some(Slot::Fusion | Slot::Other)
            ) {
                continue;
            }
            let base = slot_base(slot);
            if !flash.erase(base)
                || !flash.erase(base + CODE_OFFSET)
                || read_header(flash, slot) != Some([0xFF; HEADER_BYTES])
            {
                return (status::WRITE_FAILED, freed);
            }
            freed += 1;
        }
        (status::REMOVED, freed)
    })
}

/// 128 bytes of an app slot, for a copy before freeing it. Read-only and
/// confined to the slot.
pub fn read_slot(storage: &mut Flash, slot: u8, offset: u16, out: &mut [u8; 128]) -> bool {
    if slot >= SLOTS || u32::from(offset) + 128 > app::SLOT_BYTES {
        return false;
    }
    storage.with_flash(|flash| flash.read(slot_base(slot) + u32::from(offset), out))
}

/// Erase every previous-firmware app after the owner approved them together.
/// Each slot is checked again right before its erase; the first failure stops
/// the run and is never retried. Returns the status and how many were removed.
pub fn remove_fusion(storage: &mut Flash) -> (u8, u8) {
    storage.with_flash(|flash| {
        let mut removed = 0;
        for slot in 0..SLOTS {
            if !read_header(flash, slot).is_some_and(|b| Slot::classify(&b) == Slot::Fusion) {
                continue;
            }
            let base = slot_base(slot);
            if !flash.erase(base)
                || !flash.erase(base + CODE_OFFSET)
                || read_header(flash, slot) != Some([0xFF; HEADER_BYTES])
            {
                return (status::WRITE_FAILED, removed);
            }
            removed += 1;
        }
        (status::REMOVED, removed)
    })
}

/// Erase an app the owner approved on the keypad. The header is checked
/// again first, then the header sector is erased before the code sector,
/// so an interrupted removal leaves a slot that never launches. Never retried.
pub fn remove(storage: &mut Flash, slot: u8, name: &[u8; 16]) -> u8 {
    if removable(storage, slot, name).is_none() {
        return status::NOT_FOUND;
    }
    let base = slot_base(slot);
    storage.with_flash(|flash| {
        if !flash.erase(base) || !flash.erase(base + CODE_OFFSET) {
            return status::WRITE_FAILED;
        }
        match read_header(flash, slot) {
            Some(b) if b == [0xFF; HEADER_BYTES] => status::REMOVED,
            _ => status::WRITE_FAILED,
        }
    })
}

impl Install {
    pub fn offer(raw: [u8; HEADER_BYTES]) -> Result<Self, u8> {
        let header = Header::parse(&raw).map_err(|_| status::BAD_HEADER)?;
        Ok(Self {
            header,
            raw,
            slot: None,
            next: 0,
            store: None,
        })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn total(&self) -> u32 {
        u32::from(self.header.asset_len) + self.header.code_len
    }

    pub fn received(&self) -> u32 {
        self.next
    }

    /// The owner pressed M: choose a slot and erase it. Header sector first,
    /// so an interrupted install leaves a blank slot, never a half app.
    pub fn approve(&mut self, storage: &mut Flash) -> u8 {
        let name = self.header.name();
        storage.with_flash(|flash| {
            let mut same = None;
            let mut blank = None;
            let mut count = 0;
            for slot in 0..SLOTS {
                let Some(b) = read_header(flash, slot) else {
                    return status::WRITE_FAILED;
                };
                match Slot::classify(&b) {
                    Slot::ClearWave(h) => {
                        count += 1;
                        if h.name() == name {
                            same.get_or_insert(slot);
                        }
                    }
                    Slot::Blank => {
                        blank.get_or_insert(slot);
                    }
                    _ => {}
                }
            }
            if count >= MAX_INSTALLED && same.is_none() {
                return status::NO_SLOT;
            }
            let Some(slot) = same.or(blank) else {
                return status::NO_SLOT;
            };
            let base = slot_base(slot);
            if same.is_some() {
                let mut store = [0u8; STORE_BYTES];
                if flash.read(base + STORE_OFFSET, &mut store) {
                    self.store = Some(store);
                }
            }
            self.slot = Some(slot);
            if flash.erase(base) && flash.erase(base + CODE_OFFSET) {
                status::READY
            } else {
                status::WRITE_FAILED
            }
        })
    }

    /// Write one block at its stream offset. Returns false on a gap, an
    /// overrun or a failed write; the install then stops.
    pub fn data(&mut self, storage: &mut Flash, offset: u32, bytes: &[u8]) -> bool {
        let Some(slot) = self.slot else {
            return false;
        };
        // A block Lab sent again because its acknowledgement was lost: it is
        // already in flash, so accept it without writing anything.
        if offset < self.next && offset + bytes.len() as u32 == self.next {
            return true;
        }
        if offset != self.next || offset + bytes.len() as u32 > self.total() {
            return false;
        }
        let base = slot_base(slot);
        // The stream is the assets, then the code; place each part of this
        // block where its span of the stream lives in the slot.
        let [(a, n), (b, m)] = code_parts(&self.header);
        let assets = u32::from(self.header.asset_len);
        let spans = [
            (0, assets, ASSET_OFFSET),
            (assets, n, a),
            (assets + n, m, b),
        ];
        let end = offset + bytes.len() as u32;
        let ok = storage.with_flash(|flash| {
            spans.iter().all(|&(start, len, at)| {
                let (from, to) = (offset.max(start), end.min(start + len));
                from >= to
                    || program_span(
                        flash,
                        base + at + (from - start),
                        &bytes[(from - offset) as usize..(to - offset) as usize],
                    )
            })
        });
        if ok {
            self.next += bytes.len() as u32;
        }
        ok
    }

    /// Check both CRCs in flash, then write the header (and any carried-over
    /// settings) last, which makes the app appear.
    pub fn finish(&mut self, storage: &mut Flash) -> u8 {
        let Some(slot) = self.slot else {
            return status::WRITE_FAILED;
        };
        if self.next != self.total() {
            return status::VERIFY_FAILED;
        }
        let base = slot_base(slot);
        let h = self.header;
        storage.with_flash(|flash| {
            let assets = flash_crc(flash, base + ASSET_OFFSET, u32::from(h.asset_len));
            let [(a, n), (b, m)] = code_parts(&h);
            let code = flash_crc_parts(flash, &[(base + a, n), (base + b, m)]);
            if assets != Some(h.asset_crc) || code != Some(h.code_crc) {
                return status::VERIFY_FAILED;
            }
            if let Some(store) = self.store
                && store != [0xFF; STORE_BYTES]
                && !flash.program(base + STORE_OFFSET, &store)
            {
                return status::WRITE_FAILED;
            }
            if !flash.program(base, &self.raw) {
                return status::WRITE_FAILED;
            }
            match read_header(flash, slot) {
                Some(b) if b == self.raw => status::INSTALLED,
                _ => status::VERIFY_FAILED,
            }
        })
    }
}

/// What the API functions reach while an app runs. Set by [`launch`] only.
struct Context {
    ui: *mut clearwave_ui::Ui,
    #[cfg_attr(not(feature = "transmit"), allow(dead_code))]
    name: [u8; 16],
    /// What `tune` last set, to retune after a beep.
    tuned: Option<(u32, u8)>,
    /// Level 3 key events: the key down now, since when, and a queued event.
    down: Option<Button>,
    down_at: u32,
    long_sent: bool,
    queued: u16,
    seed: u32,
    battery: (u16, u8, u32),
    tx: Tx,
    /// The lowest stack address the app may reach: above the code window,
    /// or above a big app's RAM image.
    stack_floor: u32,
    broadcast: bool,
    base: u32,
    asset_len: u16,
    frequency: u32,
    storage: *mut Flash,
    frame: *mut Framebuffer,
    display: *mut Display,
    keys: Keys,
    rx: Option<Receiver>,
    tap: Option<AudioTap>,
    stream: Option<board::Stream>,
    level5: bool,
    slot: u8,
    big: bool,
    next: Option<u8>,
    mount: u32,
    mount_len: u16,
    files: u8,
    saves_failed: bool,
    monitor_at: u32,
    started: u32,
    waited: u32,
    calls: u32,
    minimum: u32,
    overruns: u32,
}

/// The app's own transmission. Every API call checks the deadline first.
#[derive(Clone, Copy)]
struct Tx {
    on_air: bool,
    until: u32,
    cut: bool,
    /// The owner's answer for this run, once asked.
    #[cfg_attr(not(feature = "transmit"), allow(dead_code))]
    allowed: Option<bool>,
}

static mut CONTEXT: Option<Context> = None;

fn context() -> &'static mut Context {
    // SAFETY: the app runs inside `launch` on the single main thread; the
    // context exists for exactly that call and nothing else touches it.
    let c = unsafe {
        (*core::ptr::addr_of_mut!(CONTEXT))
            .as_mut()
            .expect("no app running")
    };
    tx_guard(c);
    if c.level5 {
        c.calls = c.calls.wrapping_add(1);
        c.minimum = c.minimum.min(sp().saturating_sub(c.stack_floor));
    }
    c
}

/// The owner's time limit, enforced at every API call and during waits.
fn tx_guard(c: &mut Context) {
    if c.tx.on_air && board::millis().wrapping_sub(c.tx.until) < u32::MAX / 2 {
        tx_off(c);
        c.tx.cut = true;
    }
}

fn tx_off(c: &mut Context) {
    #[cfg(feature = "transmit")]
    if c.tx.on_air {
        crate::transmit::unkey();
    }
    c.tx.on_air = false;
    let _ = c;
}

fn button_code(b: Button) -> u8 {
    match b {
        Button::Menu => key::MENU,
        Button::Exit => key::EXIT,
        Button::Up => key::UP,
        Button::Down => key::DOWN,
        Button::Star => key::STAR,
        Button::F => key::F,
        Button::Side1 => key::SIDE1,
        Button::Side2 => key::SIDE2,
        Button::Digit(n) => key::DIGIT + n,
        Button::Ptt => key::PTT,
    }
}

extern "C" fn now_ms() -> u32 {
    board::millis()
}

extern "C" fn delay_ms(ms: u32) {
    let start = board::millis();
    let ms = ms.min(10_000);
    let c = context();
    loop {
        let now = board::millis();
        tx_guard(c);
        services::background(c, now);
        if now.wrapping_sub(start) >= ms {
            break;
        }
    }
    c.waited = c.waited.wrapping_add(ms * 48_000);
}

extern "C" fn read_key() -> u8 {
    let c = context();
    services::background(c, board::millis());
    match c.keys.update(keypad::scan(), board::millis()) {
        Some(Button::Ptt) | None => key::NONE,
        Some(b) => button_code(b),
    }
}

extern "C" fn clear() {
    // SAFETY: see `context`.
    let frame = unsafe { &mut *context().frame };
    clearwave_ui::fill_rect(frame, 0, 0, 128, 64, false);
}

extern "C" fn fill(x: u8, y: u8, w: u8, h: u8, ink: bool) {
    let frame = unsafe { &mut *context().frame };
    clearwave_ui::fill_rect(frame, x.into(), y.into(), w.into(), h.into(), ink);
}

extern "C" fn text(x: u8, y: u8, font: u8, ptr: *const u8, len: u8, ink: bool) -> u8 {
    if ptr.is_null() {
        return x;
    }
    // SAFETY: the app passes its own buffer; apps are trusted code.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len.into()) };
    let frame = unsafe { &mut *context().frame };
    clearwave_ui::draw_text(frame, x.into(), y.into(), font, bytes, ink).min(255) as u8
}

extern "C" fn present() {
    let c = context();
    unsafe { (*c.display).present((*c.frame).pages()) };
}

/// Receive only: the API has no transmit call, and the band plan's receive
/// range applies.
extern "C" fn tune(frequency_10hz: u32, modulation: u8) -> bool {
    if context().broadcast || !(1_800_000..=130_000_000).contains(&frequency_10hz) {
        return false;
    }
    let mode = match modulation {
        0 | 3 | 4 => Modulation::Fm,
        1 => Modulation::Am,
        2 => Modulation::Usb,
        _ => return false,
    };
    let c = context();
    if c.tx.on_air {
        return false;
    }
    c.tuned = Some((frequency_10hz, modulation));
    c.rx = Some(Receiver::tune(
        0,
        frequency_10hz,
        mode,
        false,
        Default::default(),
        clearwave_storage::SQUELCH_OPEN,
        board::millis(),
    ));
    // Decoder profiles route audio to PA4 with the amplifier still off.
    // Receiver::tune resets all four registers on a channel change or exit.
    match modulation {
        3 => receive::send(0x47, 0x6142),
        4 => {
            // BK4829 wide discriminator path for 9600 bit/s. Register
            // meanings checked against Fusion 7's AIS receive profile.
            receive::send(0x2b, 0x0700);
            receive::send(0x73, receive::sample(0x73) | 16);
            receive::send(0x43, 0x7e2c);
            receive::send(0x47, 0x6942);
        }
        _ => {}
    }
    true
}

extern "C" fn rssi() -> u16 {
    let raw = receive::sample(0x67);
    if raw == 0xffff {
        0
    } else {
        observe(raw & 511);
        raw & 511
    }
}

extern "C" fn speaker(on: bool) {
    if context().rx.is_none() {
        return;
    }
    if on {
        receive::send(0x47, 0x6142);
        board::set(crate::regs::GPIOA, receive::SPEAKER);
    } else {
        board::clear(crate::regs::GPIOA, receive::SPEAKER);
        receive::send(0x47, 0x6042);
    }
}

extern "C" fn audio_open() {
    let c = context();
    if c.tap.is_none() {
        c.tap = Some(AudioTap::open());
    }
}

extern "C" fn audio_sample() -> u16 {
    if context().stream.is_some() {
        return 2048;
    }
    context()
        .tap
        .as_ref()
        .and_then(|t| t.sample())
        .unwrap_or(2048)
}

extern "C" fn audio_close() {
    if let Some(stream) = context().stream.take() {
        context().overruns = stream.overruns();
        stream.stop();
    }
    if let Some(tap) = context().tap.take() {
        tap.close();
    }
}

extern "C" fn asset_read(offset: u16, buffer: *mut u8, len: u16) -> u16 {
    let c = context();
    if buffer.is_null() || offset >= c.asset_len {
        return 0;
    }
    let n = len.min(c.asset_len - offset);
    let out = unsafe { core::slice::from_raw_parts_mut(buffer, n.into()) };
    let address = c.base + ASSET_OFFSET + u32::from(offset);
    let ok = unsafe { (*c.storage).with_flash(|f| f.read(address, out)) };
    if ok { n } else { 0 }
}

extern "C" fn store_load(buffer: *mut u8) {
    if buffer.is_null() {
        return;
    }
    let c = context();
    let out = unsafe { core::slice::from_raw_parts_mut(buffer, STORE_BYTES) };
    let address = c.base + STORE_OFFSET;
    if !unsafe { (*c.storage).with_flash(|f| f.read(address, out)) } {
        out.fill(0xFF);
    }
}

/// Staged like a channel edit, so a power cut cannot lose the app's header.
extern "C" fn store_save(buffer: *const u8) -> bool {
    let c = context();
    if buffer.is_null() || c.tx.on_air || c.stream.is_some() || c.saves_failed {
        return false;
    }
    let bytes = unsafe { core::slice::from_raw_parts(buffer, STORE_BYTES) };
    let base = c.base;
    let ok =
        unsafe { (*c.storage).with_flash(|f| commit_patch(f, base, STORE_OFFSET as usize, bytes)) };
    c.saves_failed = !ok;
    ok
}

extern "C" fn frequency() -> u32 {
    context().frequency
}

extern "C" fn broadcast(tenths: u16, audible: bool) {
    if !(875..=1080).contains(&tenths) {
        return;
    }
    board::clear(crate::regs::GPIOA, receive::SPEAKER);
    let c = context();
    if c.broadcast {
        crate::bk1080::tune(tenths);
    } else {
        c.rx = None;
        receive::sleep();
        crate::bk1080::on(tenths);
        c.broadcast = true;
    }
    if audible {
        board::set(crate::regs::GPIOA, receive::SPEAKER);
    }
}

extern "C" fn broadcast_locked() -> bool {
    context().broadcast && crate::bk1080::locked()
}

extern "C" fn activity(index: u8) -> u32 {
    // SAFETY: the foreground app has exclusive access until it returns.
    unsafe { (*context().ui).activity(index.into()).unwrap_or(0) }
}

extern "C" fn review_import() {
    // The host handles consent after the foreground app returns.
    unsafe { (*context().ui).review_import() }
}

// ---- API level 3 ------------------------------------------------------------

/// Press, release and long press from the raw matrix, debounced by reading
/// the same state twice 5 ms apart.
extern "C" fn event(timeout_ms: u32) -> u16 {
    use app::event::{LONG, PRESS, RELEASE};
    let start = board::millis();
    loop {
        let c = context();
        if c.queued != 0 {
            return core::mem::take(&mut c.queued);
        }
        let now = board::millis();
        services::background(c, now);
        let first = keypad::scan();
        if first != c.down {
            board::delay_ms(5);
            let second = keypad::scan();
            if second == first {
                let previous = core::mem::replace(&mut c.down, first);
                c.down_at = now;
                c.long_sent = false;
                let press = first.map(|b| PRESS | u16::from(button_code(b)));
                if let Some(old) = previous {
                    c.queued = press.unwrap_or(0);
                    return RELEASE | u16::from(button_code(old));
                }
                if let Some(e) = press {
                    return e;
                }
            }
        } else if let Some(b) = c.down
            && !c.long_sent
            && now.wrapping_sub(c.down_at) >= 600
        {
            c.long_sent = true;
            return LONG | u16::from(button_code(b));
        }
        if now.wrapping_sub(start) >= timeout_ms {
            return 0;
        }
    }
}

fn frame_mut() -> &'static mut Framebuffer {
    // SAFETY: see `context`; the frame outlives the app run.
    unsafe { &mut *context().frame }
}

fn plot(frame: &mut Framebuffer, x: i32, y: i32, ink: u8) {
    if !(0..128).contains(&x) || !(0..64).contains(&y) {
        return;
    }
    let pages = frame_bytes(frame);
    let (i, bit) = ((y as usize / 8) * 128 + x as usize, 1u8 << (y % 8));
    match ink {
        0 => pages[i] &= !bit,
        1 => pages[i] |= bit,
        _ => pages[i] ^= bit,
    }
}

fn frame_bytes(frame: &mut Framebuffer) -> &mut [u8; clearwave_ui::FRAME_BYTES] {
    // SAFETY: Framebuffer is a transparent wrapper around its page bytes.
    unsafe { &mut *(frame as *mut Framebuffer).cast() }
}

extern "C" fn pixel(x: u8, y: u8, ink: u8) {
    plot(frame_mut(), x.into(), y.into(), ink);
}

extern "C" fn line(x0: u8, y0: u8, x1: u8, y1: u8, ink: u8) {
    let frame = frame_mut();
    let (mut x, mut y) = (i32::from(x0), i32::from(y0));
    let (x1, y1) = (i32::from(x1), i32::from(y1));
    let (dx, dy) = ((x1 - x).abs(), -(y1 - y).abs());
    let (sx, sy) = (if x < x1 { 1 } else { -1 }, if y < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    loop {
        plot(frame, x, y, ink);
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
}

extern "C" fn invert(x: u8, y: u8, w: u8, h: u8) {
    let frame = frame_mut();
    for row in i32::from(y)..i32::from(y) + i32::from(h) {
        for col in i32::from(x)..i32::from(x) + i32::from(w) {
            plot(frame, col, row, 2);
        }
    }
}

extern "C" fn blit(x: u8, y: u8, w: u8, h: u8, bits: *const u8, ink: u8) {
    if bits.is_null() {
        return;
    }
    let stride = usize::from(w).div_ceil(8);
    // SAFETY: the app passes an image of h rows of `stride` bytes.
    let image = unsafe { core::slice::from_raw_parts(bits, stride * usize::from(h)) };
    let frame = frame_mut();
    for row in 0..usize::from(h) {
        for col in 0..usize::from(w) {
            if image[row * stride + col / 8] & (0x80 >> (col % 8)) != 0 {
                plot(
                    frame,
                    i32::from(x) + col as i32,
                    i32::from(y) + row as i32,
                    ink,
                );
            }
        }
    }
}

extern "C" fn text_width(font: u8, ptr: *const u8, len: u8) -> u8 {
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: the app passes its own buffer.
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len.into()) };
    clearwave_ui::text_width(font, bytes).min(255) as u8
}

extern "C" fn frame() -> *mut u8 {
    frame_bytes(frame_mut()).as_mut_ptr()
}

extern "C" fn bk_read(register: u8) -> u16 {
    context();
    receive::sample(register)
}

/// PA bias, PA enable and, while on air, the frequency stay with the
/// firmware: those writes could key the transmitter past its checks.
extern "C" fn bk_write(register: u8, value: u16) -> bool {
    let c = context();
    let refused = match register {
        0x36 => value != 0,
        0x33 => value & 0x20 != 0,
        0x38 | 0x39 | 0x30 => c.tx.on_air,
        _ => false,
    };
    if !refused {
        receive::send(register, value);
    }
    !refused
}

extern "C" fn sweep(start: u32, step: u32, out: *mut u16, count: u16, settle_us: u16) -> u16 {
    let c = context();
    if out.is_null() || c.rx.is_none() || c.tx.on_air {
        return 0;
    }
    // SAFETY: the app passes room for `count` readings.
    let out = unsafe { core::slice::from_raw_parts_mut(out, count.into()) };
    let down = keypad::scan();
    let mut lna = 0;
    for (i, slot) in out.iter_mut().enumerate() {
        let f = start.wrapping_add(step.wrapping_mul(i as u32));
        if !(1_800_000..=130_000_000).contains(&f) || (i % 8 == 7 && keypad::scan() != down) {
            return i as u16;
        }
        let want = if f < 28_000_000 { 0x04 } else { 0x08 };
        if want != lna {
            lna = want;
            receive::send(0x33, 0x9040 | want);
        }
        receive::send(0x38, f as u16);
        receive::send(0x39, (f >> 16) as u16);
        // The receiver's own restart sequence, as `Receiver::tune` ends.
        receive::send(0x37, 0x9f1f);
        receive::send(0x30, 0);
        receive::send(0x30, 0xbff1);
        board::delay_us(settle_us.into());
        let raw = receive::sample(0x67);
        *slot = if raw == 0xffff { 0 } else { raw & 511 };
    }
    // Leave the receiver where the app last tuned it.
    if let Some((f, m)) = c.tuned {
        tune(f, m);
    }
    count
}

/// A local tone (Fusion `BK4819_PlayTone`): tone generator, audio DAC and
/// transmit DSP only. The PLL and power amplifier stay off, so nothing radiates.
extern "C" fn beep(hz: u16, ms: u16) {
    let c = context();
    if c.tx.on_air {
        return;
    }
    let restore = c.tuned;
    receive::send(0x50, 0xbb20);
    receive::send(0x47, 0x6340);
    receive::send(0x70, 1 << 15 | 60 << 8);
    receive::send(0x30, 0);
    receive::send(0x30, 0x0302);
    receive::send(0x71, ((u32::from(hz) * 1_353_245 + (1 << 16)) >> 17) as u16);
    board::set(crate::regs::GPIOA, receive::SPEAKER);
    delay_ms(ms.into());
    board::clear(crate::regs::GPIOA, receive::SPEAKER);
    receive::send(0x70, 0);
    receive::send(0x47, 0x6042);
    receive::send(0x50, 0x3b20);
    match restore {
        Some((f, m)) => {
            tune(f, m);
        }
        None => receive::sleep(),
    }
}

extern "C" fn battery() -> u32 {
    let c = context();
    if c.tap.is_none() && !c.broadcast {
        let raw = board::battery_raw();
        if raw != 0 {
            c.battery.2 = board::battery_10mv(raw, c.battery.0);
        }
    }
    let percent = clearwave_ui::battery_percent(c.battery.2, c.battery.1);
    u32::from(percent) << 16 | c.battery.2.min(0xFFFF)
}

extern "C" fn backlight(level: u8) {
    let c = context();
    // SAFETY: see `context`.
    let owner = unsafe { (*c.ui).brightness() };
    board::set_brightness(if level == 0xFF { owner } else { level.min(10) });
}

extern "C" fn random() -> u32 {
    let c = context();
    let mut x = c.seed ^ u32::from(receive::sample(0x67)) ^ cycles();
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    c.seed = if x == 0 { 0x2545_F491 } else { x };
    c.seed
}

extern "C" fn cycles() -> u32 {
    board::cycles()
}

fn sp() -> u32 {
    let value: u32;
    // SAFETY: reading the current stack pointer does not change it.
    unsafe {
        core::arch::asm!("mov {}, sp", out(reg) value, options(nomem, nostack, preserves_flags))
    }
    value
}

extern "C" fn stack_free() -> u32 {
    sp().saturating_sub(context().stack_floor)
}

/// Ask the owner once per run, on the keypad, before an app's first transmission.
#[cfg(feature = "transmit")]
fn owner_allows(c: &mut Context) -> bool {
    if let Some(answer) = c.tx.allowed {
        return answer;
    }
    // The prompt replaces the app's frame; the app redraws after tx_begin.
    let frame = unsafe { &mut *c.frame };
    clearwave_ui::fill_rect(frame, 0, 0, 128, 64, false);
    let name = &c.name[..c.name.iter().position(|&b| b == 0).unwrap_or(16)];
    clearwave_ui::draw_text(frame, 2, 4, 1, name, true);
    clearwave_ui::draw_text(frame, 2, 20, 1, b"wants to transmit", true);
    clearwave_ui::draw_text(frame, 2, 34, 0, b"ON YOUR BAND, POWER AND TIME LIMIT", true);
    clearwave_ui::fill_rect(frame, 0, 55, 128, 9, true);
    clearwave_ui::draw_text(frame, 2, 57, 0, b"M ALLOW    EXIT DENY", false);
    unsafe { (*c.display).present(frame.pages()) };
    let mut keys = Keys::after_launch(keypad::scan());
    let answer = loop {
        match keys.update(keypad::scan(), board::millis()) {
            Some(Button::Menu) => break true,
            Some(Button::Exit) => break false,
            _ => {}
        }
    };
    c.tx.allowed = Some(answer);
    answer
}

extern "C" fn tx_begin(frequency_10hz: u32, power: u8) -> u8 {
    let c = context();
    #[cfg(not(feature = "transmit"))]
    {
        let _ = (c, frequency_10hz, power);
        app::tx::UNAVAILABLE
    }
    #[cfg(feature = "transmit")]
    {
        use clearwave_ui::txpower::{Band, bias};
        if c.tx.on_air {
            return app::tx::ON_AIR;
        }
        battery();
        let percent = clearwave_ui::battery_percent(c.battery.2, c.battery.1);
        // SAFETY: see `context`.
        let ui = unsafe { &*c.ui };
        let Ok(ok) = ui.app_tx_check(frequency_10hz, power, percent) else {
            return app::tx::REFUSED;
        };
        let storage = unsafe { &*c.storage };
        let Some(pa) = Band::of(ok.frequency_10hz)
            .and_then(|band| storage.tx_calibration(band))
            .and_then(|cal| bias(ok.level, &cal, ok.frequency_10hz))
        else {
            return app::tx::REFUSED;
        };
        if !owner_allows(c) {
            return app::tx::DENIED;
        }
        audio_close();
        board::clear(crate::regs::GPIOA, receive::SPEAKER);
        c.rx = None;
        c.tuned = None;
        crate::transmit::key_up(
            ok.frequency_10hz,
            ok.narrow,
            pa,
            clearwave_ui::repeater::Code::Off,
        );
        c.tx = Tx {
            on_air: true,
            until: board::millis().wrapping_add(ui.tx_plan().timeout_ms),
            cut: false,
            ..c.tx
        };
        app::tx::OK
    }
}

extern "C" fn tx_tone(hz: u16) {
    let c = context();
    #[cfg(feature = "transmit")]
    if c.tx.on_air {
        if hz == 0 {
            crate::transmit::voice_on();
        } else {
            crate::transmit::tone_on(hz.into());
        }
    }
    let _ = (c, hz);
}

extern "C" fn tx_dtmf(symbol: u8) {
    let c = context();
    #[cfg(feature = "transmit")]
    if c.tx.on_air {
        // 0-9, A-D, *, # onto the keypad matrix order the driver uses.
        const INDEX: [usize; 16] = [13, 0, 1, 2, 4, 5, 6, 8, 9, 10, 3, 7, 11, 15, 12, 14];
        match INDEX.get(usize::from(symbol)) {
            Some(&i) => crate::transmit::dtmf(i),
            None => crate::transmit::voice_on(),
        }
    }
    let _ = (c, symbol);
}

extern "C" fn tx_end() -> u8 {
    let c = context();
    tx_off(c);
    if core::mem::take(&mut c.tx.cut) {
        app::tx::CUT
    } else {
        app::tx::OK
    }
}

extern "C" fn tx_state() -> u8 {
    let c = context();
    if c.tx.on_air {
        app::tx::ON_AIR
    } else if c.tx.cut {
        app::tx::CUT
    } else {
        app::tx::OK
    }
}

static API: Api = Api {
    level: app::API_LEVEL,
    reserved: 0,
    now_ms,
    delay_ms,
    key: read_key,
    clear,
    fill,
    text,
    present,
    tune,
    rssi,
    speaker,
    audio_open,
    audio_sample,
    audio_close,
    asset_read,
    store_load,
    store_save,
    frequency,
    broadcast,
    broadcast_locked,
    activity,
    review_import,
    event,
    pixel,
    line,
    invert,
    blit,
    text_width,
    frame,
    bk_read,
    bk_write,
    sweep,
    beep,
    battery,
    backlight,
    random,
    cycles,
    stack_free,
    tx_begin,
    tx_tone,
    tx_dtmf,
    tx_end,
    tx_state,
    service: services::service,
};

/// Exposed for the emulator: the slot of the app last started, 0xFF for none.
#[unsafe(no_mangle)]
pub static mut CW_APP_RUNS: u8 = 0;

/// Check, copy and run the classic app in `slot` until it returns. The
/// caller has silenced the receiver and retunes it afterwards. False when the
/// slot does not hold an intact classic ClearWave app. Big apps go through
/// [`enter_app_mode`] instead.
pub fn launch(
    storage: &mut Flash,
    slot: u8,
    frame: &mut Framebuffer,
    display: &mut Display,
    frequency: u32,
    ui: &mut clearwave_ui::Ui,
    battery: (u16, u8, u32),
) -> bool {
    if slot >= SLOTS {
        return false;
    }
    let base = slot_base(slot);
    let header = storage.with_flash(|flash| {
        let h = checked_header(flash, slot)?;
        if h.big() {
            return None;
        }
        // SAFETY: the linker keeps the firmware out of the code window, and
        // nothing else runs while it is filled.
        let window =
            unsafe { core::slice::from_raw_parts_mut(CODE_BASE as *mut u8, h.code_len as usize) };
        (flash.read(base + CODE_OFFSET, window) && app::crc32(window) == h.code_crc).then_some(h)
    });
    let Some(header) = header else {
        return false;
    };
    run(
        storage,
        slot,
        header,
        frame,
        display,
        frequency,
        ui,
        battery,
        CODE_BASE + 0x1000,
    );
    true
}

/// A valid ClearWave header for this firmware with intact assets.
fn checked_header(flash: &mut SpiFlash, slot: u8) -> Option<Header> {
    let b = read_header(flash, slot)?;
    let Slot::ClearWave(h) = Slot::classify(&b) else {
        return None;
    };
    (h.api_level <= app::API_LEVEL
        && flash_crc(flash, slot_base(slot) + ASSET_OFFSET, h.asset_len.into())
            == Some(h.asset_crc))
    .then_some(h)
}

/// True when `slot` holds a big app, which runs in app mode.
pub fn is_big(storage: &mut Flash, slot: u8) -> bool {
    slot < SLOTS
        && storage
            .with_flash(|f| read_header(f, slot))
            .and_then(|b| Header::parse(&b).ok())
            .is_some_and(|h| h.big())
}

// ---- app mode -------------------------------------------------------------------
//
// A big app needs more RAM than the running radio can spare: the home
// screen's state alone holds about 6.7 KiB of stack. So the radio writes a
// note at the top of RAM and restarts. Early boot restores settings, finds
// the note and runs the app at the shallowest stack, with its RAM image from
// `CODE_BASE` up into the stack area. When it returns, another note brings
// the radio back to its home screen. The note is checksummed, so power-on
// RAM content cannot start an app.

const NOTE_LAUNCH: u32 = 0x4d41_5743; // "CWAM"
const NOTE_RETURN: u32 = 0x5254_5743; // "CWTR"

unsafe extern "C" {
    static mut _app_note: [u32; 4];
}

pub enum Mode {
    /// Run the big app in this slot, starting on this frequency.
    Launch { slot: u8, frequency: u32 },
    /// An app just returned: skip the logo and the splash.
    Return,
}

fn write_note(magic: u32, slot: u32, frequency: u32) {
    let note = [
        magic,
        slot,
        frequency,
        magic ^ slot ^ frequency ^ 0xa5a5_5a5a,
    ];
    // SAFETY: the linker reserves this word block for the note alone.
    unsafe { core::ptr::write_volatile(core::ptr::addr_of_mut!(_app_note), note) };
}

/// Read and clear the note left before the last restart.
pub fn take_mode() -> Option<Mode> {
    // SAFETY: as above; read once at boot before anything else runs.
    let [magic, slot, frequency, check] =
        unsafe { core::ptr::read_volatile(core::ptr::addr_of!(_app_note)) };
    write_note(0, 0, 0);
    if check != magic ^ slot ^ frequency ^ 0xa5a5_5a5a {
        return None;
    }
    match magic {
        NOTE_LAUNCH if slot < u32::from(SLOTS) => Some(Mode::Launch {
            slot: slot as u8,
            frequency,
        }),
        NOTE_RETURN => Some(Mode::Return),
        _ => None,
    }
}

/// Restart into app mode to run the big app in `slot`. The caller has saved settings.
pub fn enter_app_mode(slot: u8, frequency: u32) -> ! {
    write_note(NOTE_LAUNCH, slot.into(), frequency);
    board::restart()
}

/// Restart back to the radio after an app-mode run.
pub fn leave_app_mode() -> ! {
    write_note(NOTE_RETURN, 0, 0);
    board::restart()
}

/// In app mode: load the big app in `slot` from `CODE_BASE` and run it. False
/// when the slot does not hold an intact big app or its RAM image would leave
/// less than `BIG_STACK_MIN` of stack.
pub fn run_big(
    storage: &mut Flash,
    slot: u8,
    frame: &mut Framebuffer,
    display: &mut Display,
    frequency: u32,
    ui: &mut clearwave_ui::Ui,
    battery: (u16, u8, u32),
) -> bool {
    // Tail-load only after the previous entry returned and its peripherals
    // were released. No frames or app pointers survive a module change.
    let mut slot = slot;
    loop {
        let sp = sp();
        let base = slot_base(slot);
        let header = storage.with_flash(|flash| {
            let h = checked_header(flash, slot).filter(|h| h.big())?;
            if CODE_BASE + h.ram_len + app::BIG_STACK_MIN > sp {
                return None;
            }
            // SAFETY: in app mode nothing lives below the stack pointer's
            // reserve, and the check above keeps the image under it.
            let image = unsafe {
                core::slice::from_raw_parts_mut(CODE_BASE as *mut u8, h.ram_len as usize)
            };
            let mut at = 0;
            for (offset, len) in h.big_code_parts() {
                let len = len as usize;
                if !flash.read(base + offset, &mut image[at..at + len]) {
                    return None;
                }
                at += len;
            }
            if app::crc32(&image[..at]) != h.code_crc {
                return None;
            }
            image[at..].fill(0);
            Some(h)
        });
        let Some(header) = header else {
            return false;
        };
        let Some(next) = run(
            storage,
            slot,
            header,
            frame,
            display,
            frequency,
            ui,
            battery,
            CODE_BASE + header.ram_len,
        ) else {
            return true;
        };
        slot = next;
    }
}

/// Run a loaded app until it returns, then leave the radio as found.
#[allow(clippy::too_many_arguments)]
fn run(
    storage: &mut Flash,
    slot: u8,
    header: Header,
    frame: &mut Framebuffer,
    display: &mut Display,
    frequency: u32,
    ui: &mut clearwave_ui::Ui,
    battery: (u16, u8, u32),
    stack_floor: u32,
) -> Option<u8> {
    let base = slot_base(slot);
    // SAFETY: single main thread; cleared again before returning.
    unsafe {
        *core::ptr::addr_of_mut!(CONTEXT) = Some(Context {
            ui,
            name: header.name,
            tuned: None,
            down: keypad::scan(),
            down_at: board::millis(),
            long_sent: true,
            queued: 0,
            seed: board::cycles() | 1,
            battery,
            tx: Tx {
                on_air: false,
                until: 0,
                cut: false,
                allowed: None,
            },
            stack_floor,
            broadcast: false,
            base,
            asset_len: header.asset_len,
            frequency,
            storage,
            frame,
            display,
            keys: Keys::after_launch(keypad::scan()),
            rx: None,
            tap: None,
            stream: None,
            level5: header.api_level >= 5,
            slot,
            big: header.big(),
            next: None,
            files: app::runtime::slots(header.code_len, header.asset_len, header.big()) as u8,
            mount: 0,
            mount_len: 0,
            saves_failed: false,
            monitor_at: 0,
            started: if header.api_level >= 5 {
                board::cycles()
            } else {
                0
            },
            calls: 0,
            minimum: u32::MAX,
            waited: 0,
            overruns: 0,
        });
        CW_APP_RUNS = CW_APP_RUNS.wrapping_add(1);
    }
    // Thumb entry point inside the image.
    let entry: extern "C" fn(&'static Api) =
        unsafe { core::mem::transmute((CODE_BASE + header.entry) as usize | 1) };
    entry(&API);
    tx_off(context());
    audio_close();
    board::clear(crate::regs::GPIOA, receive::SPEAKER);
    if context().broadcast {
        crate::bk1080::off();
    }
    let next = context().next;
    unsafe { *core::ptr::addr_of_mut!(CONTEXT) = None };
    next
}
