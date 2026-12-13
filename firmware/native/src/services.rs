// SPDX-License-Identifier: Apache-2.0
//! Single-threaded app services. No user callbacks survive an app return.
use super::*;
use app::runtime as rt;

static mut SERVICES: rt::Services = rt::Services::new();

pub fn observe(raw: u16) {
    // SAFETY: polled only from the foreground; no interrupts access this.
    unsafe { (*core::ptr::addr_of_mut!(SERVICES)).observe(raw) }
}

#[inline(never)]
fn files(c: &mut Context, op: u32, index: u32, buf: &mut [u8]) -> u32 {
    if index >= u32::from(c.files) || c.tx.on_air || c.stream.is_some() || c.saves_failed {
        return 0;
    }
    let offset = rt::offset(index as usize);
    let base = c.base;
    // SAFETY: the active app has exclusive access to storage.
    unsafe { &mut *c.storage }.with_flash(|f| {
        let mut old = [0; rt::RECORD];
        if !f.read(base + offset as u32, &mut old) {
            return 0;
        }
        if op == rt::LOAD {
            let Some(data) = rt::contents(&old) else {
                return 0;
            };
            if data.len() > buf.len() {
                return 0;
            }
            buf[..data.len()].copy_from_slice(data);
            return data.len() as u32 + 1;
        }
        // Never reclaim unknown data or save to a changed slot.
        if old != [255; rt::RECORD] && rt::contents(&old).is_none() {
            return 0;
        }
        let Some(h) = read_header(f, c.slot).and_then(|b| Header::parse(&b).ok()) else {
            return 0;
        };
        if h.api_level < 5
            || h.name != c.name
            || index as usize >= rt::slots(h.code_len, h.asset_len, h.big())
        {
            return 0;
        }
        let new = if op == rt::REMOVE {
            [255; rt::RECORD]
        } else {
            let Some(data) = rt::record(buf) else {
                return 0;
            };
            data
        };
        if new == old {
            return 1;
        }
        if !commit_patch(f, base, offset, &new) {
            c.saves_failed = true;
            return 0;
        }
        1
    })
}

#[inline(never)]
fn find(c: &mut Context, op: u32, name: &[u8]) -> u32 {
    if op == rt::MOUNT {
        c.mount_len = 0;
    }
    let Ok(target) = <&[u8; 16]>::try_from(name) else {
        return 0;
    };
    if c.tx.on_air || c.stream.is_some() {
        return 0;
    }
    if op == rt::NEXT && (!c.big || !rt::sibling(&c.name, target)) {
        return 0;
    }
    // SAFETY: only called from the running app.
    unsafe { &mut *c.storage }.with_flash(|f| {
        for i in 0..SLOTS {
            let Some(raw) = read_header(f, i) else {
                return 0;
            };
            if raw[32..48] != *target {
                continue;
            }
            let Some(h) = checked_header(f, i) else {
                continue;
            };
            if op == rt::NEXT {
                if !h.big() || h.api_level < 5 {
                    return 0;
                }
                c.next = Some(i);
                return 1;
            }
            c.mount = slot_base(i) + ASSET_OFFSET;
            c.mount_len = h.asset_len;
            return h.asset_len.into();
        }
        0
    })
}

pub extern "C" fn service(op: u32, arg: u32, ptr: *mut u8, len: u32) -> u32 {
    let c = context();
    if !c.level5 || len > 4096 || (len != 0 && ptr.is_null()) {
        return 0;
    }
    // SAFETY: the trusted caller supplies an exclusive buffer for this call.
    let buf = if len == 0 {
        &mut [][..]
    } else {
        unsafe { core::slice::from_raw_parts_mut(ptr, len as usize) }
    };
    match op {
        rt::DSP => rt::power(buf, arg as i32),
        rt::PROFILE if buf.len() == 20 => {
            let stats = [
                board::cycles().wrapping_sub(c.started),
                c.calls,
                c.minimum,
                c.stream
                    .as_ref()
                    .map_or(c.overruns, board::Stream::overruns),
                c.waited,
            ];
            for (dst, n) in buf.chunks_exact_mut(4).zip(stats) {
                dst.copy_from_slice(&n.to_le_bytes());
            }
            1
        }
        rt::START if c.rx.is_some() && !c.tx.on_air && c.tap.is_none() && !c.broadcast => {
            let tap = AudioTap::open();
            if let Some(stream) = board::Stream::start(arg) {
                c.stream = Some(stream);
                c.tap = Some(tap);
                c.overruns = 0;
                1
            } else {
                tap.close();
                0
            }
        }
        rt::READ => c.stream.as_mut().map_or(0, |s| s.take(buf)),
        rt::STOP => {
            if c.stream.is_some() {
                audio_close();
            }
            1
        }
        rt::LOAD | rt::SAVE | rt::REMOVE => files(c, op, arg, buf),
        rt::CAPACITY => c.files.into(),
        rt::NEXT | rt::MOUNT => find(c, op, buf),
        rt::ASSET if arg < u32::from(c.mount_len) && !c.tx.on_air => {
            let n = buf.len().min(c.mount_len as usize - arg as usize);
            let addr = c.mount + arg;
            if unsafe { &mut *c.storage }.with_flash(|f| f.read(addr, &mut buf[..n])) {
                n as u32
            } else {
                0
            }
        }
        rt::POST | rt::TAKE | rt::WATCH | rt::TIMER | rt::POLL => {
            let now = board::millis();
            let audio = op == rt::POLL && c.stream.as_ref().is_some_and(board::Stream::ready);
            // SAFETY: no interrupts or nested calls reference SERVICES.
            let flags = unsafe { (*core::ptr::addr_of_mut!(SERVICES)).call(op, arg, buf, now) };
            flags | u32::from(audio)
        }
        _ => 0,
    }
}

/// Cooperate with the current receiver owner. Never change its tuning or
/// read the radio in the middle of DMA capture, a sweep, broadcast FM or TX.
pub fn background(c: &mut Context, now: u32) {
    if c.rx.is_none()
        || c.broadcast
        || c.tx.on_air
        || c.tap.is_some()
        || now.wrapping_sub(c.monitor_at) < 50
    {
        return;
    }
    c.monitor_at = now;
    // SAFETY: polled by this thread only. No app callbacks here.
    if unsafe { (*core::ptr::addr_of!(SERVICES)).watching() } {
        let raw = receive::sample(0x67);
        if raw != 0xffff {
            observe(raw & 511);
        }
    }
}
