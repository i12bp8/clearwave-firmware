// SPDX-License-Identifier: Apache-2.0
//! API 5 host model. Same wire format, DSP, directory and service state.
use super::{Library, Machine, PACKAGE_MAX, parts};
use clearwave_ui::app::runtime as rt;

#[derive(Default)]
pub(super) struct Runtime {
    pub next: Option<u8>,
    pub mount: Option<u8>,
    pub rate: u32,
    pub since: u64,
    pub calls: u32,
    pub waited: u32,
    pub over: u32,
    pub minimum: u32,
    pub tuned: bool,
    pub tap: bool,
}
impl Machine {
    pub fn profile(&self) -> [u32; 5] {
        [
            self.cycles as u32,
            self.runtime.calls,
            self.runtime.minimum,
            self.runtime.over,
            self.runtime.waited,
        ]
    }
    pub(super) fn service(&mut self, lib: &mut Library) -> Result<u32, ()> {
        let (op, arg, n) = (self.r[0], self.r[1], self.r[3] as usize);
        let h = lib.header(self.slot).ok_or(())?;
        if h.api_level < 5 || n > 4096 {
            return Ok(0);
        }
        let range = self.slice(self.r[2], n).ok_or(())?;
        let now = self.now_ms();
        let hear = self.hears();
        let buf = &mut self.ram[range];
        let r = &mut self.runtime;
        let files = rt::slots(h.code_len, h.asset_len, h.ram_len != 0);
        let interval = if r.rate == 0 {
            u64::MAX
        } else {
            48_000_000 / u64::from(r.rate) * rt::BLOCK as u64
        };
        let ready = self.cycles - r.since >= interval;
        Ok(match op {
            rt::POST | rt::TAKE | rt::TIMER | rt::WATCH | rt::POLL => {
                let flags = lib.services.call(op, arg, buf, now);
                flags | u32::from(op == rt::POLL && ready)
            }
            rt::DSP => rt::power(buf, arg as i32),
            rt::PROFILE if n == 20 => {
                let values = [self.cycles as u32, r.calls, r.minimum, r.over, r.waited];
                for (b, v) in buf.chunks_exact_mut(4).zip(values) {
                    b.copy_from_slice(&v.to_le_bytes());
                }
                1
            }
            rt::START
                if r.tuned
                    && !self.tx.on_air
                    && !r.tap
                    && r.rate == 0
                    && matches!(arg, 8000 | 9600 | 12000 | 16000 | 19200 | 24000 | 38400) =>
            {
                r.rate = arg;
                r.since = self.cycles;
                r.over = 0;
                1
            }
            rt::READ if ready && n >= rt::BLOCK * 2 => {
                if self.cycles - r.since >= interval * 2 {
                    r.over = r.over.saturating_add(1);
                    r.since = self.cycles;
                    return Ok(0);
                }
                for (i, dst) in buf.chunks_exact_mut(2).take(rt::BLOCK).enumerate() {
                    let at = r.since + i as u64 * interval / rt::BLOCK as u64;
                    let polarity = if at % 48000 < 24000 { 1 } else { -1 };
                    let value = if hear {
                        polarity * 40 * i16::from(self.signal)
                    } else {
                        0
                    };
                    dst.copy_from_slice(&value.to_le_bytes());
                }
                r.since += interval;
                rt::BLOCK as u32
            }
            rt::STOP => {
                r.rate = 0;
                1
            }
            rt::CAPACITY => files as u32,
            rt::LOAD | rt::SAVE | rt::REMOVE
                if (arg as usize) < files && !self.tx.on_air && r.rate == 0 =>
            {
                // Simulator packages are contiguous; put records in the unused
                // tail, with the same capacity as the device's split layout.
                let at = PACKAGE_MAX - (arg as usize + 1) * rt::RECORD;
                let data: &mut [u8; rt::RECORD] = (&mut lib.packages[self.slot as usize]
                    [at..at + rt::RECORD])
                    .try_into()
                    .unwrap();
                if op == rt::LOAD {
                    let Some(content) = rt::contents(data) else {
                        return Ok(0);
                    };
                    if content.len() > n {
                        return Ok(0);
                    }
                    buf[..content.len()].copy_from_slice(content);
                    content.len() as u32 + 1
                } else if op == rt::REMOVE {
                    data.fill(255);
                    1
                } else if let Some(record) = rt::record(buf) {
                    *data = record;
                    1
                } else {
                    0
                }
            }
            rt::NEXT | rt::MOUNT if n == 16 && !self.tx.on_air && r.rate == 0 => {
                if op == rt::MOUNT {
                    r.mount = None;
                }
                let Some(slot) =
                    (0..lib.len as u8).find(|&i| lib.title(i).is_some_and(|t| t == buf))
                else {
                    return Ok(0);
                };
                let target = lib.header(slot).ok_or(())?;
                if op == rt::NEXT {
                    if h.ram_len == 0
                        || target.ram_len == 0
                        || target.api_level < 5
                        || !rt::sibling(&h.name, &target.name)
                    {
                        return Ok(0);
                    }
                    r.next = Some(slot);
                    1
                } else {
                    r.mount = Some(slot);
                    u32::from(target.asset_len)
                }
            }
            rt::ASSET if !self.tx.on_air => {
                let Some(i) = r.mount else { return Ok(0) };
                let header = lib.header(i).ok_or(())?;
                let (assets, _) = parts(&lib.packages[i as usize], &header);
                let bytes = assets.get(arg as usize..).unwrap_or(&[]);
                let size = bytes.len().min(n);
                buf[..size].copy_from_slice(&bytes[..size]);
                size as u32
            }
            _ => 0,
        })
    }
    pub(super) fn next_module(&mut self, lib: &Library, slot: u8) -> Result<(), ()> {
        let input = (
            self.battery,
            self.signal,
            self.tx_region,
            self.tx_timeout_ms,
            self.frame_ptr,
        );
        let mut next = Self::launch(lib, slot, self.now_ms(), self.start_frequency).ok_or(())?;
        (
            next.battery,
            next.signal,
            next.tx_region,
            next.tx_timeout_ms,
            next.frame_ptr,
        ) = input;
        *self = next;
        Ok(())
    }
}
