// SPDX-License-Identifier: Apache-2.0
//! Level 5 services shared by the ARM image, app SDK and simulator.
pub const NEXT: u32 = 1;
pub const POST: u32 = 2;
pub const TAKE: u32 = 3;
pub const TIMER: u32 = 4;
pub const WATCH: u32 = 5;
pub const POLL: u32 = 6;
pub const PROFILE: u32 = 7;
pub const DSP: u32 = 8;
pub const START: u32 = 9;
pub const READ: u32 = 10;
pub const STOP: u32 = 11;
pub const CAPACITY: u32 = 12;
pub const LOAD: u32 = 13;
pub const SAVE: u32 = 14;
pub const REMOVE: u32 = 15;
pub const MOUNT: u32 = 16;
pub const ASSET: u32 = 17;
pub const AUDIO_READY: u32 = 1;
pub const TIMER_READY: u32 = 2;
pub const SIGNAL_READY: u32 = 4;
pub const MESSAGE_READY: u32 = 8;
pub const BLOCK: usize = 32;
pub const MAIL: usize = 24;
pub const RECORD: usize = 128;
pub const DATA: usize = 120;
pub const MAX_FILES: usize = 31;

/// The last whole record ends immediately before the settings store.
pub fn slots(code: u32, assets: u16, big: bool) -> usize {
    let end = if big {
        (64 + u32::from(assets))
            .next_multiple_of(4)
            .saturating_add(code)
    } else {
        64 + u32::from(assets)
    };
    (super::STORE_OFFSET.saturating_sub(end) as usize / RECORD).min(MAX_FILES)
}
pub fn offset(index: usize) -> usize {
    super::STORE_OFFSET as usize - (index + 1) * RECORD
}

pub fn record(bytes: &[u8]) -> Option<[u8; RECORD]> {
    if bytes.len() > DATA {
        return None;
    }
    let mut r = [0xff; RECORD];
    r[..3].copy_from_slice(b"CF1");
    r[3] = bytes.len() as u8;
    r[4..4 + bytes.len()].copy_from_slice(bytes);
    let sum = super::crc32(&r[..124]);
    r[124..].copy_from_slice(&sum.to_le_bytes());
    Some(r)
}
pub fn contents(r: &[u8; RECORD]) -> Option<&[u8]> {
    let n = usize::from(r[3]);
    if &r[..3] != b"CF1" || n > DATA || super::crc32(&r[..124]).to_le_bytes() != r[124..] {
        return None;
    }
    Some(&r[4..4 + n])
}

/// A suite's modules use the same nonempty prefix before a dot.
pub fn sibling(a: &[u8; 16], b: &[u8; 16]) -> bool {
    a.iter().position(|&x| x == b'.').is_some_and(|i| {
        i > 0 && i < 15 && a[..=i] == b[..=i] && a[i + 1] != 0 && b[i + 1] != 0 && a != b
    })
}

/// Single-threaded, level-triggered events. Missed timer ticks coalesce.
pub struct Services {
    timer: u32,
    since: u32,
    threshold: u16,
    peak: u16,
    channel: u32,
    len: u8,
    mail: [u8; MAIL],
}
impl Services {
    pub const fn new() -> Self {
        Self {
            timer: 0,
            since: 0,
            threshold: 0,
            peak: 0,
            channel: 0,
            len: 0,
            mail: [0; MAIL],
        }
    }
    pub fn observe(&mut self, raw: u16) {
        if self.threshold != 0 && raw >= self.threshold && raw <= 511 {
            self.peak = self.peak.max(raw);
        }
    }
    pub fn ready(&self, now: u32, channel: u32) -> u32 {
        let mut flags = 0;
        if self.timer != 0 && now.wrapping_sub(self.since) >= self.timer {
            flags |= TIMER_READY;
        }
        if self.peak != 0 {
            flags |= SIGNAL_READY;
        }
        if self.len != 0 && self.channel == channel {
            flags |= MESSAGE_READY;
        }
        flags
    }
    pub fn call(&mut self, op: u32, arg: u32, buf: &mut [u8], now: u32) -> u32 {
        match op {
            POST if self.len == 0 && !buf.is_empty() && buf.len() <= MAIL => {
                self.mail[..buf.len()].copy_from_slice(buf);
                self.len = buf.len() as u8;
                self.channel = arg;
                1
            }
            TAKE if self.channel == arg && self.len != 0 && buf.len() >= usize::from(self.len) => {
                let n = usize::from(self.len);
                buf[..n].copy_from_slice(&self.mail[..n]);
                self.len = 0;
                self.mail.fill(0);
                n as u32
            }
            TIMER if arg <= 86_400_000 => {
                self.timer = arg;
                self.since = now;
                1
            }
            WATCH if arg <= 511 => {
                self.threshold = arg as u16;
                self.peak = 0;
                1
            }
            POLL => {
                let flags = self.ready(now, arg);
                if flags & TIMER_READY != 0 {
                    self.since = now.wrapping_sub(now.wrapping_sub(self.since) % self.timer);
                }
                let peak = core::mem::take(&mut self.peak);
                flags | (u32::from(peak) << 16)
            }
            _ => 0,
        }
    }
}

/// Goertzel power for signed, centered 12-bit PCM. Q13 coefficient is
/// 2*cos(2*pi*f/fs)*8192. Shift and clamp to bound all intermediate products.
pub fn power(pcm: &[u8], coeff: i32) -> u32 {
    if pcm.is_empty() || pcm.len() > 384 || pcm.len() % 2 != 0 || !(-16000..=16000).contains(&coeff)
    {
        return 0;
    }
    let (mut a, mut b) = (0i32, 0i32);
    for bytes in pcm.chunks_exact(2) {
        let s = i16::from_le_bytes([bytes[0], bytes[1]]).clamp(-2048, 2047);
        let v = (i32::from(s) >> 5) + ((a * coeff) >> 13) - b;
        b = a;
        a = v;
    }
    a >>= 4;
    b >>= 4;
    (a * a + b * b - ((a * coeff) >> 13) * b).max(0) as u32
}

impl Services {
    pub fn watching(&self) -> bool {
        self.threshold != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_integrity() {
        for assets in 0..=4000u16 {
            for big in [false, true] {
                let code = 1777;
                let end = if big {
                    (64 + u32::from(assets)).next_multiple_of(4) + code
                } else {
                    64 + u32::from(assets)
                };
                let count = slots(code, assets, big);
                if count > 0 {
                    assert!(offset(count - 1) >= end as usize);
                }
                assert!(count == MAX_FILES || offset(count) < end as usize);
            }
        }
        assert_eq!(slots(u32::MAX, 0, true), 0);
        assert!(record(&[0; DATA + 1]).is_none());
        for len in 0..=DATA {
            let b = &[7; DATA][..len];
            let mut r = record(b).unwrap();
            assert_eq!(contents(&r), Some(b));
            r[123] ^= 1;
            assert!(contents(&r).is_none());
        }
    }

    #[test]
    fn wrapped_deadlines_peak_and_mailbox() {
        let mut s = Services::new();
        s.call(TIMER, 10, &mut [], u32::MAX - 4);
        s.call(WATCH, 100, &mut [], 0);
        for n in [99, 101, 500, 401, 512] {
            s.observe(n);
        }
        assert_eq!(s.call(POST, 2, &mut [4; MAIL + 1], 0), 0);
        assert_eq!(s.call(POST, 2, &mut [4; MAIL], 0), 1);
        assert_eq!(s.call(POST, 2, &mut [8], 0), 0);
        assert_eq!(s.ready(4, 1), SIGNAL_READY);
        assert_eq!(
            s.call(POLL, 2, &mut [], 26),
            (500 << 16) | SIGNAL_READY | TIMER_READY | MESSAGE_READY
        );
        assert_eq!(s.ready(34, 1), 0);
        assert_eq!(s.ready(35, 1), TIMER_READY);
        let mut buf = [0; MAIL];
        assert_eq!(s.call(TAKE, 1, &mut buf, 0), 0);
        assert_eq!(s.call(TAKE, 2, &mut buf[..5], 0), 0);
        assert_eq!(s.call(TAKE, 2, &mut buf, 0), MAIL as u32);
        assert_eq!(buf, [4; MAIL]);
        assert_eq!(s.call(TAKE, 2, &mut buf, 0), 0);
    }

    #[test]
    fn tone_selectivity_and_module_names() {
        let mut b = [0; 384];
        for (i, p) in b.chunks_exact_mut(2).enumerate() {
            p.copy_from_slice(&[0i16, 2047, 0, -2048][i % 4].to_le_bytes());
        }
        assert!(power(&b, 0) > power(&b, 11585));
        assert_eq!(power(&b, 16001), 0);
        assert_eq!(power(&b[..3], 0), 0);
        assert!(sibling(b"Pulse.Scope     ", b"Pulse.Log       "));
        assert!(!sibling(b"Pulse.Scope     ", b"Other.Log       "));
        assert!(!sibling(b"Pulse.Scope     ", b"Pulse.Scope     "));
    }
}
