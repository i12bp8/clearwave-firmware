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
            let Some(b) = read_header(flash, slot) else { continue };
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
    let mut crc = !0;
    let mut buf = [0u8; 64];
    let mut done = 0;
    while done < len {
        let n = (len - done).min(64) as usize;
        if !flash.read(address + done, &mut buf[..n]) {
            return None;
        }
        crc = app::crc32_update(crc, &buf[..n]);
        done += n as u32;
    }
    Some(crc ^ !0)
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
            .filter(|&slot| read_header(flash, slot).is_some_and(|b| Slot::classify(&b) == Slot::Fusion))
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
            if !matches!(read_header(flash, slot).map(|b| Slot::classify(&b)), Some(Slot::Fusion | Slot::Other)) {
                continue;
            }
            let base = slot_base(slot);
            if !flash.erase(base) || !flash.erase(base + CODE_OFFSET)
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
            if !flash.erase(base) || !flash.erase(base + CODE_OFFSET)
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
        Ok(Self { header, raw, slot: None, next: 0, store: None })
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
        let assets = u32::from(self.header.asset_len);
        let split = (assets.saturating_sub(offset) as usize).min(bytes.len());
        let (head, tail) = bytes.split_at(split);
        let ok = storage.with_flash(|flash| {
            program_span(flash, base + ASSET_OFFSET + offset, head)
                && program_span(flash, base + CODE_OFFSET + (offset + split as u32).saturating_sub(assets), tail)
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
            let code = flash_crc(flash, base + CODE_OFFSET, h.code_len);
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
}

static mut CONTEXT: Option<Context> = None;

fn context() -> &'static mut Context {
    // SAFETY: the app runs inside `launch` on the single main thread; the
    // context exists for exactly that call and nothing else touches it.
    unsafe { (*core::ptr::addr_of_mut!(CONTEXT)).as_mut().expect("no app running") }
}

extern "C" fn now_ms() -> u32 {
    board::millis()
}

extern "C" fn delay_ms(ms: u32) {
    board::delay_ms(ms.min(10_000));
}

extern "C" fn read_key() -> u8 {
    let c = context();
    match c.keys.update(keypad::scan(), board::millis()) {
        Some(Button::Menu) => key::MENU,
        Some(Button::Exit) => key::EXIT,
        Some(Button::Up) => key::UP,
        Some(Button::Down) => key::DOWN,
        Some(Button::Star) => key::STAR,
        Some(Button::F) => key::F,
        Some(Button::Side1) => key::SIDE1,
        Some(Button::Side2) => key::SIDE2,
        Some(Button::Digit(n)) => key::DIGIT + n,
        Some(Button::Ptt) | None => key::NONE,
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
    if raw == 0xffff { 0 } else { raw & 511 }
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
    context().tap.as_ref().and_then(|t| t.sample()).unwrap_or(2048)
}

extern "C" fn audio_close() {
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
    if buffer.is_null() {
        return false;
    }
    let c = context();
    let bytes = unsafe { core::slice::from_raw_parts(buffer, STORE_BYTES) };
    let base = c.base;
    unsafe { (*c.storage).with_flash(|f| commit_patch(f, base, STORE_OFFSET as usize, bytes)) }
}

extern "C" fn frequency() -> u32 {
    context().frequency
}

extern "C" fn broadcast(tenths: u16, audible: bool) {
    if !(875..=1080).contains(&tenths) { return; }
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
    if audible { board::set(crate::regs::GPIOA, receive::SPEAKER); }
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
};

/// Exposed for the emulator: the slot of the app last started, 0xFF for none.
#[unsafe(no_mangle)]
pub static mut CW_APP_RUNS: u8 = 0;

/// Check, copy and run the app in `slot` until it returns. The caller has
/// silenced the receiver and retunes it afterwards. False when the slot does
/// not hold an intact ClearWave app.
pub fn launch(
    storage: &mut Flash,
    slot: u8,
    frame: &mut Framebuffer,
    display: &mut Display,
    frequency: u32,
    ui: &mut clearwave_ui::Ui,
) -> bool {
    if slot >= SLOTS {
        return false;
    }
    let base = slot_base(slot);
    let header = storage.with_flash(|flash| {
        let b = read_header(flash, slot)?;
        let Slot::ClearWave(h) = Slot::classify(&b) else {
            return None;
        };
        if h.api_level > app::API_LEVEL
            || flash_crc(flash, base + ASSET_OFFSET, h.asset_len.into()) != Some(h.asset_crc)
        {
            return None;
        }
        // SAFETY: the linker keeps the firmware out of the code window, and
        // nothing else runs while it is filled.
        let window = unsafe {
            core::slice::from_raw_parts_mut(CODE_BASE as *mut u8, h.code_len as usize)
        };
        (flash.read(base + CODE_OFFSET, window) && app::crc32(window) == h.code_crc).then_some(h)
    });
    let Some(header) = header else {
        return false;
    };
    // SAFETY: single main thread; cleared again before returning.
    unsafe {
        *core::ptr::addr_of_mut!(CONTEXT) = Some(Context {
            ui,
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
        });
        CW_APP_RUNS = CW_APP_RUNS.wrapping_add(1);
    }
    // Thumb entry point inside the window.
    let entry: extern "C" fn(&'static Api) =
        unsafe { core::mem::transmute((CODE_BASE + header.entry) as usize | 1) };
    entry(&API);
    audio_close();
    board::clear(crate::regs::GPIOA, receive::SPEAKER);
    if context().broadcast { crate::bk1080::off(); }
    unsafe { *core::ptr::addr_of_mut!(CONTEXT) = None };
    true
}
