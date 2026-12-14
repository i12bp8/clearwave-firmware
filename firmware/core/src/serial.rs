// SPDX-License-Identifier: Apache-2.0
//! Fusion v7 framing for reads, guarded CHIRP uploads and viewer pings.
//! The caller owns session, physical consent and storage boundaries.

/// Fusion's fixed obfuscation mask, applied to every frame body.
pub const MASK: [u8; 16] = [
    0x16, 0x6C, 0x14, 0xE6, 0x2E, 0x91, 0x0D, 0x40, 0x21, 0x35, 0xD5, 0x40, 0x13, 0x03, 0xE9, 0x80,
];

/// The identity ClearWave reports. Sixteen bytes at most.
pub const IDENTITY: &[u8] = b"ClearWave n1";

/// Largest read one request may ask for, as in Fusion.
pub const MAX_READ: usize = 128;

/// CRC-16/XMODEM: polynomial 0x1021, initial value 0.
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in bytes {
        // Fold the high byte by x^12 + x^5 + 1 in two four-bit steps.
        let x = b ^ (crc >> 8) as u8;
        let x = u16::from(x ^ (x >> 4));
        crc = (crc << 8) ^ (x << 12) ^ (x << 5) ^ x;
    }
    crc
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Viewer,
    Lab([u8; 16]),
    /// Radio Lab offers an app: its 64-byte CWA1 header. Needs a linked Lab
    /// and the owner's approval on the radio.
    AppBegin([u8; 64]),
    /// Package bytes after the header (assets, then code) at a stream offset.
    AppData {
        offset: u16,
        len: u8,
        data: [u8; MAX_READ],
    },
    /// All bytes sent: verify and commit.
    AppEnd,
    /// CHIRP's restart after an upload (0x05DD). Acted on only right after
    /// an import that finished.
    Reset,
    /// Read-only diagnostics snapshot for the cable checker (reply 0x7c9a).
    /// Never changes radio state, storage or the transmitter.
    Status,
    ArtBegin(u32),
    ArtPage(u8, [u8; 128]),
    ArtCommit(u32),
    ArtRead(u8),
    LogPage(u8),
    /// Read up to seven installed titles starting at this index.
    AppList(u8),
    /// Read the kind and title of up to seven slots starting at this slot.
    AppSlots(u8),
    /// Free every slot that is not a ClearWave app: previous-firmware apps
    /// and unrecognised data. Both counts Lab showed must still match.
    AppFree { fusion: u8, other: u8 },
    /// Read 128 bytes of one app slot at an offset (read-only).
    AppRead { slot: u8, offset: u16 },
    /// Radio Lab asks for a faster line while it streams the screen: 0 is
    /// 38400, 1 is 115200, 2 is 230400 baud.
    LinkSpeed(u8),
    /// Ask the owner to remove the ClearWave or Fusion app in `slot`. The
    /// name must still match; nothing is erased before the owner presses M.
    AppRemove { slot: u8, name: [u8; 16] },
    /// Ask the owner to remove every app left by the previous firmware. The
    /// count Lab saw must still match.
    AppRemoveFusion(u8),
    Write {
        offset: u16,
        session: u32,
        size: u8,
        data: [u8; MAX_READ],
    },
    /// Start a session; the timestamp authorises later reads.
    Identify {
        session: u32,
    },
    /// Read `size` bytes at a logical (EEPROM-compatible) offset.
    Read {
        offset: u16,
        size: u8,
        session: u32,
    },
}

/// Collects bytes into frames: `AB CD`, little-endian length, the obfuscated
/// body and its CRC, then `DC BA`.
pub struct Decoder {
    buf: [u8; 160],
    len: usize,
    ping: u32,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub const fn new() -> Self {
        Self {
            buf: [0; 160],
            len: 0,
            ping: 0,
        }
    }

    /// Feed one received byte. Returns a request when a valid frame ends.
    pub fn push(&mut self, byte: u8) -> Option<Request> {
        if self.len == 0 {
            self.ping = (self.ping << 8) | u32::from(byte);
            if self.ping == 0x55aa0000 || self.ping >> 8 == 0x55aa05 {
                self.ping = 0;
                return Some(Request::Viewer);
            }
        } else {
            self.ping = 0;
        }
        // Resynchronise on the start marker.
        if self.len == 0 && byte != 0xAB || self.len == 1 && byte != 0xCD {
            self.len = usize::from(byte == 0xAB);
            if self.len == 1 {
                self.buf[0] = byte;
            }
            return None;
        }
        if self.len >= self.buf.len() {
            self.len = 0;
            return None;
        }
        self.buf[self.len] = byte;
        self.len += 1;
        if self.len < 4 {
            return None;
        }
        let body = usize::from(u16::from_le_bytes([self.buf[2], self.buf[3]]));
        if !(4..=MAX_READ + 16).contains(&body) {
            self.len = 0;
            return None;
        }
        let total = 4 + body + 2 + 2;
        if self.len < total {
            return None;
        }
        self.len = 0;
        if self.buf[total - 2..total] != [0xDC, 0xBA] {
            return None;
        }
        let mut plain = [0u8; MAX_READ + 18];
        for (i, slot) in plain[..body + 2].iter_mut().enumerate() {
            *slot = self.buf[4 + i] ^ MASK[i % 16];
        }
        let crc = u16::from_le_bytes([plain[body], plain[body + 1]]);
        if crc16(&plain[..body]) != crc {
            return None;
        }
        let opcode = u16::from_le_bytes([plain[0], plain[1]]);
        let size = usize::from(u16::from_le_bytes([plain[2], plain[3]]));
        // Senders pad an odd payload to an even length with one byte.
        let p = &plain[4..body];
        if size > p.len() || p.len() - size > 1 {
            return None;
        }
        let p = &p[..size];
        let word = |at: usize| u32::from_le_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]]);
        match (opcode, size) {
            (0x7c01, 16) => Some(Request::Lab(p.try_into().ok()?)),
            (0x7c10, 64) => Some(Request::AppBegin(p.try_into().ok()?)),
            (0x7c11, 5..=132) if usize::from(p[2]) + 4 == size && p[2] > 0 => {
                let mut data = [0; MAX_READ];
                data[..size - 4].copy_from_slice(&p[4..]);
                Some(Request::AppData {
                    offset: u16::from_le_bytes([p[0], p[1]]),
                    len: p[2],
                    data,
                })
            }
            (0x7c12, 0) => Some(Request::AppEnd),
            (0x7c1b, 4) => Some(Request::ArtBegin(u32::from_le_bytes(p.try_into().ok()?))),
            (0x7c1c, 129) if p[0] < 8 => Some(Request::ArtPage(p[0], p[1..].try_into().ok()?)),
            (0x7c1d, 4) => Some(Request::ArtCommit(u32::from_le_bytes(p.try_into().ok()?))),
            (0x7c1f, 1) if p[0] < 4 => Some(Request::LogPage(p[0])),
            (0x7c1e, 1) if p[0] < 8 => Some(Request::ArtRead(p[0])),
            (0x7c1a, 0) => Some(Request::Status),
            (0x7c13, 1) => Some(Request::AppList(p[0])),
            (0x7c14, 17) => Some(Request::AppRemove { slot: p[0], name: p[1..].try_into().ok()? }),
            (0x7c15, 1) => Some(Request::AppSlots(p[0])),
            (0x7c16, 1) => Some(Request::AppRemoveFusion(p[0])),
            (0x7c17, 1) if p[0] <= 2 => Some(Request::LinkSpeed(p[0])),
            (0x7c18, 2) => Some(Request::AppFree { fusion: p[0], other: p[1] }),
            (0x7c19, 3) => Some(Request::AppRead { slot: p[0], offset: u16::from_le_bytes([p[1], p[2]]) }),
            (0x051d, 9..=136) if p[3] == 1 && usize::from(p[2]) + 8 == size => {
                let mut data = [0; MAX_READ];
                data[..size - 8].copy_from_slice(&p[8..]);
                Some(Request::Write {
                    offset: u16::from_le_bytes([p[0], p[1]]),
                    session: word(4),
                    size: p[2],
                    data,
                })
            }
            (0x0514, 4) => Some(Request::Identify { session: word(0) }),
            (0x05DD, 0) => Some(Request::Reset),
            (0x051B, 8) if usize::from(p[2]) <= MAX_READ => Some(Request::Read {
                offset: u16::from_le_bytes([p[0], p[1]]),
                size: p[2],
                session: word(4),
            }),
            _ => None,
        }
    }
}

/// Encode a reply: header, obfuscated body, obfuscated padding and footer.
/// Returns the number of bytes written to `out`.
pub fn encode(opcode: u16, data: &[u8], out: &mut [u8; MAX_READ + 16]) -> usize {
    let size = 4 + data.len();
    out[..2].copy_from_slice(&[0xAB, 0xCD]);
    out[2..4].copy_from_slice(&(size as u16).to_le_bytes());
    let body = &mut out[4..4 + size];
    body[..2].copy_from_slice(&opcode.to_le_bytes());
    body[2..4].copy_from_slice(&(data.len() as u16).to_le_bytes());
    for (i, byte) in body[..4].iter_mut().enumerate() {
        *byte ^= MASK[i];
    }
    for (i, (dst, src)) in body[4..].iter_mut().zip(data).enumerate() {
        *dst = *src ^ MASK[(i + 4) % 16];
    }
    out[4 + size] = MASK[size % 16] ^ 0xFF;
    out[5 + size] = MASK[(size + 1) % 16] ^ 0xFF;
    out[6 + size..8 + size].copy_from_slice(&[0xDC, 0xBA]);
    8 + size
}

/// Key codes shared by remote keys (Lab record 6) and the status report.
pub const KEY_NONE: u8 = 0xFF;
/// The PTT key, reported only; there is no remote PTT.
pub const KEY_PTT: u8 = 18;

/// Length of the status report body (reply 0x7c9a, format 1).
pub const STATUS_LEN: usize = 48;

/// The identity reply body: version, no custom key, not locked, no challenge.
/// On stock storage the name ends `s1`: logical reads then follow stock's own
/// map, and a backup tool must read with it.
pub fn identity(stock: bool) -> [u8; 36] {
    let mut data = [0u8; 36];
    data[..IDENTITY.len()].copy_from_slice(IDENTITY);
    // Capability marker after the version's NUL, inside its 16-byte field.
    // B01 promises the cable interlock, speed negotiation and 128-byte reads.
    data[13..16].copy_from_slice(b"B01");
    if stock {
        data[10] = b's';
    }
    data
}

/// Where a logical (EEPROM-compatible) address lives in flash, as Fusion's
/// `eeprom_compat.c` maps it. `banked` addresses are inside the active
/// configuration bank; the rest are shared. `None` reads as erased (0xFF).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Physical {
    Banked(u32),
    Shared(u32),
}

pub fn physical(logical: u16) -> Option<Physical> {
    let a = u32::from(logical);
    match a {
        0x0000..0x8000 | 0x8000..0x886E | 0x9000..0x90E9 | 0xA000..0xA178 => {
            Some(Physical::Banked(a))
        }
        0xB000..0xB200 => Some(Physical::Shared(0x01_0000 + a - 0xB000)),
        0xC000..0xD000 => Some(Physical::Shared(0x01_1000 + a - 0xC000)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A request exactly as `tools/backup_fusion.py` builds it.
    fn frame(opcode: u16, payload: &[u8]) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&opcode.to_le_bytes());
        body.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        body.extend_from_slice(payload);
        let crc = crc16(&body);
        let len = body.len() as u16;
        body.extend_from_slice(&crc.to_le_bytes());
        let mut out = vec![0xAB, 0xCD];
        out.extend_from_slice(&len.to_le_bytes());
        out.extend(body.iter().enumerate().map(|(i, b)| b ^ MASK[i % 16]));
        out.extend_from_slice(&[0xDC, 0xBA]);
        out
    }

    fn feed(d: &mut Decoder, bytes: &[u8]) -> Option<Request> {
        bytes.iter().fold(None, |found, &b| d.push(b).or(found))
    }

    #[test]
    fn crc_matches_python_crc_hqx() {
        // binascii.crc_hqx(b"123456789", 0) == 0x31C3
        assert_eq!(crc16(b"123456789"), 0x31C3);
    }

    #[test]
    fn decodes_identity_and_reads_with_resync_noise() {
        let mut d = Decoder::new();
        let mut bytes = vec![0x00, 0xAB, 0x12, 0xFF];
        bytes.extend(frame(0x0514, &0x1234_5678u32.to_le_bytes()));
        assert_eq!(
            feed(&mut d, &bytes),
            Some(Request::Identify {
                session: 0x1234_5678
            })
        );
        let mut read = Vec::new();
        read.extend_from_slice(&0xB000u16.to_le_bytes());
        read.extend_from_slice(&[128, 0]);
        read.extend_from_slice(&7u32.to_le_bytes());
        assert_eq!(
            feed(&mut d, &frame(0x051B, &read)),
            Some(Request::Read {
                offset: 0xB000,
                size: 128,
                session: 7
            })
        );
    }

    #[test]
    fn rejects_writes_bad_crc_and_oversized_reads() {
        let mut d = Decoder::new();
        // Zero-length writes are invalid.
        assert_eq!(feed(&mut d, &frame(0x051D, &[0; 8])), None);
        let mut bad = frame(0x0514, &[1, 2, 3, 4]);
        let n = bad.len();
        bad[n - 3] ^= 1;
        assert_eq!(feed(&mut d, &bad), None);
        let mut big = vec![0, 0, 129, 0];
        big.extend_from_slice(&0u32.to_le_bytes());
        assert_eq!(feed(&mut d, &frame(0x051B, &big)), None);
        // The decoder recovers for the next good frame.
        assert!(feed(&mut d, &frame(0x0514, &[1, 2, 3, 4])).is_some());
    }

    #[test]
    fn replies_round_trip_through_the_client_parser() {
        let mut out = [0u8; MAX_READ + 16];
        let n = encode(0x0515, &identity(false), &mut out);
        assert_eq!(n, 36 + 12);
        assert_eq!(&out[..2], &[0xAB, 0xCD]);
        assert_eq!(&out[n - 2..n], &[0xDC, 0xBA]);
        let plain: Vec<u8> = out[4..n - 2]
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ MASK[i % 16])
            .collect();
        assert_eq!(&plain[..4], &[0x15, 0x05, 36, 0]);
        assert_eq!(&plain[4..16], IDENTITY);
        assert_eq!(&plain[40..42], &[0xFF, 0xFF]);
    }

    #[test]
    fn stock_storage_names_its_map() {
        assert_eq!(&identity(true)[..12], b"ClearWave s1");
        assert_eq!(&identity(false)[..12], IDENTITY);
        for stock in [false, true] {
            let reply = identity(stock);
            assert_eq!(&reply[12..16], b"\0B01");
            assert_eq!(&reply[16..], &[0; 20]);
        }
    }

    #[test]
    fn logical_map_matches_fusion() {
        assert_eq!(physical(0x0000), Some(Physical::Banked(0)));
        assert_eq!(physical(0x886D), Some(Physical::Banked(0x886D)));
        assert_eq!(physical(0x886E), None);
        assert_eq!(physical(0x90E8), Some(Physical::Banked(0x90E8)));
        assert_eq!(physical(0xA178), None);
        assert_eq!(physical(0xB000), Some(Physical::Shared(0x01_0000)));
        assert_eq!(physical(0xB1FF), Some(Physical::Shared(0x01_01FF)));
        assert_eq!(physical(0xC000), Some(Physical::Shared(0x01_1000)));
        assert_eq!(physical(0xD000), None);
    }
    #[test]
    fn app_install_messages_decode_with_bounds() {
        let mut d = Decoder::new();
        let header = [7u8; 64];
        assert_eq!(feed(&mut d, &frame(0x7c10, &header)), Some(Request::AppBegin(header)));
        let mut chunk = vec![0x40, 0x01, 3, 0];
        chunk.extend_from_slice(&[1, 2, 3]);
        match feed(&mut d, &frame(0x7c11, &chunk)) {
            Some(Request::AppData { offset, len, data }) => {
                assert_eq!((offset, len, &data[..3]), (0x140, 3, &[1u8, 2, 3][..]));
            }
            other => panic!("{other:?}"),
        }
        // A length byte that disagrees with the payload is refused.
        let mut lying = vec![0, 0, 9, 0];
        lying.extend_from_slice(&[1, 2, 3]);
        assert_eq!(feed(&mut d, &frame(0x7c11, &lying)), None);
        assert_eq!(feed(&mut d, &frame(0x7c12, &[])), Some(Request::AppEnd));
        assert_eq!(feed(&mut d, &frame(0x7c1a, &[])), Some(Request::Status));
        assert_eq!(feed(&mut d, &frame(0x05dd, &[])), Some(Request::Reset));
        assert_eq!(feed(&mut d, &frame(0x7c1a, &[0, 0])), None);
        assert_eq!(feed(&mut d, &frame(0x7c13, &[7])), Some(Request::AppList(7)));
        assert_eq!(feed(&mut d, &frame(0x7c13, &[])), None);
        assert_eq!(feed(&mut d, &frame(0x7c15, &[7])), Some(Request::AppSlots(7)));
        assert_eq!(feed(&mut d, &frame(0x7c16, &[29])), Some(Request::AppRemoveFusion(29)));
        assert_eq!(feed(&mut d, &frame(0x7c17, &[2])), Some(Request::LinkSpeed(2)));
        assert_eq!(feed(&mut d, &frame(0x7c17, &[3])), None);
        assert_eq!(feed(&mut d, &frame(0x7c18, &[0, 35])), Some(Request::AppFree { fusion: 0, other: 35 }));
        assert_eq!(feed(&mut d, &frame(0x7c19, &[29, 0x80, 0x1f])), Some(Request::AppRead { slot: 29, offset: 0x1f80 }));
        let mut remove = vec![3];
        remove.extend_from_slice(b"Fox Hunt\0\0\0\0\0\0\0\0");
        assert_eq!(
            feed(&mut d, &frame(0x7c14, &remove)),
            Some(Request::AppRemove { slot: 3, name: *b"Fox Hunt\0\0\0\0\0\0\0\0" })
        );
        assert_eq!(feed(&mut d, &frame(0x7c14, &remove[..16])), None);
        // An odd chunk arrives padded by one byte, as the Lab's encoder sends it.
        let odd = [0, 0, 3, 0, 1, 2, 3];
        let mut body = vec![0x11, 0x7c];
        body.extend_from_slice(&(odd.len() as u16).to_le_bytes());
        body.extend_from_slice(&odd);
        body.push(0);
        let crc = crc16(&body);
        let mut wire = vec![0xAB, 0xCD];
        wire.extend_from_slice(&(body.len() as u16).to_le_bytes());
        body.extend_from_slice(&crc.to_le_bytes());
        wire.extend(body.iter().enumerate().map(|(i, b)| b ^ MASK[i % 16]));
        wire.extend_from_slice(&[0xDC, 0xBA]);
        assert!(matches!(feed(&mut d, &wire), Some(Request::AppData { len: 3, .. })));
    }

}

/// K5Viewer v2 display stream. Bound each turn to four half-lines (~11ms
/// wire time) and never interpret remote key injection. Shadow the exact
/// vertical pages so an unchanged screen costs no UART bandwidth.
/// Line speeds Radio Lab may choose, and the screen packet interval that
/// keeps the blocking sender below about half of the main loop.
pub const LINK_BAUD: [u32; 3] = [38_400, 115_200, 230_400];
pub const LINK_INTERVAL_MS: [u32; 3] = [16, 8, 4];

pub struct Mirror {
    interval: u32,
    previous: [u8; 1024],
    cursor: usize,
    forced: usize,
    ping: Option<u32>,
    sent: u32,
    flags: u8,
}
impl Mirror {
    pub const fn new() -> Self {
        Self {
            interval: 16,
            previous: [0; 1024],
            cursor: 0,
            forced: 0,
            ping: None,
            sent: 0,
            flags: 255,
        }
    }
    pub fn stop(&mut self) {
        self.ping = None;
    }
    /// Send every tile again, for example after the line speed changed.
    pub fn refresh(&mut self) {
        self.forced = 128;
        self.cursor = 0;
    }
    /// Milliseconds between screen packets: shorter on a faster line.
    pub fn set_interval(&mut self, ms: u32) {
        self.interval = ms.max(1);
    }
    pub fn ping(&mut self, now: u32) {
        if self.ping.is_none_or(|t| now.wrapping_sub(t) > 2500) {
            self.forced = 128;
            self.cursor = 0;
        }
        self.ping = Some(now);
    }
    pub fn due(&self, now: u32) -> bool {
        self.ping.is_some_and(|t| now.wrapping_sub(t) <= 2500)
            && now.wrapping_sub(self.sent) >= self.interval
    }
    pub fn next(&mut self, now: u32, screen: &[u8; 1024], flags: u8, out: &mut [u8; 43]) -> usize {
        if !self.due(now) {
            return 0;
        }
        self.sent = now;
        let mut n = 6;
        for _ in 0..128 {
            let i = self.cursor;
            self.cursor = (i + 1) % 128;
            let at = i / 16 * 128 + (i % 2) * 64;
            let mask = 1 << ((i / 2) % 8);
            let pixels = &screen[at..at + 64];
            let old = &mut self.previous[at..at + 64];
            if self.forced == 0
                && pixels
                    .iter()
                    .zip(old.iter())
                    .all(|(&x, &y)| (x ^ y) & mask == 0)
            {
                continue;
            }
            self.forced = self.forced.saturating_sub(1);
            out[n] = i as u8;
            for x in 0..64 {
                if x % 8 == 0 {
                    out[n + 1 + x / 8] = 0;
                }
                if pixels[x] & mask != 0 {
                    out[n + 1 + x / 8] |= 1 << (x % 8);
                }
                old[x] = (old[x] & !mask) | (pixels[x] & mask);
            }
            n += 9;
            if n == 42 {
                break;
            }
        }
        if n == 6 && flags == self.flags {
            return 0;
        }
        self.flags = flags;
        out[..6].copy_from_slice(&[0xf0 | flags, 0xaa, 0x55, 2, 0, (n - 6) as u8]);
        out[n] = 10;
        n + 1
    }
}

#[cfg(test)]
mod viewer_tests {
    use super::*;
    #[test]
    fn viewer_deadlines_survive_clock_wrap() {
        let mut m = Mirror::new();
        let mut out = [0; 43];
        let now = u32::MAX - 7;
        assert!(!m.due(now));
        m.ping(now);
        assert!(m.due(now));
        m.next(now, &[0; 1024], 0, &mut out);
        assert!(!m.due(7));
        assert!(m.due(8));
        assert!(m.due(2492));
        assert!(!m.due(2493));
    }

    #[test]
    fn unchanged_frames_are_silent_and_disconnect_requires_full_sync() {
        let mut m = Mirror::new();
        let mut out = [0; 43];
        let mut pixels = [0; 1024];
        m.ping(0);
        for n in 1..=32 {
            assert_eq!(m.next(n * 16, &pixels, 0, &mut out), 43);
        }
        assert_eq!(m.next(600, &pixels, 0, &mut out), 0);
        pixels[1023] = 128;
        assert_eq!(m.next(620, &pixels, 0, &mut out), 16);
        assert_eq!((out[6], out[14]), (127, 128));
        assert_eq!(m.next(640, &pixels, 4, &mut out), 7);
        assert_eq!(out[0], 0xf4);
        assert_eq!(m.next(3000, &pixels, 0, &mut out), 0);
        m.ping(3001);
        assert_eq!(m.next(3001, &pixels, 0, &mut out), 43);
        m.stop();
        assert_eq!(m.next(3020, &pixels, 0, &mut out), 0);
    }

}

#[cfg(test)]
mod wire_equivalence {
    use super::*;

    #[test]
    fn every_two_byte_crc_matches_bitwise_xmodem() {
        for input in 0..=u16::MAX {
            let mut reference = input;
            for _ in 0..16 {
                reference = (reference << 1) ^ if reference & 0x8000 != 0 { 0x1021 } else { 0 };
            }
            assert_eq!(crc16(&input.to_be_bytes()), reference);
        }
    }

    #[test]
    fn in_place_reply_preserves_every_length_and_tail() {
        let data: [u8; MAX_READ + 4] = core::array::from_fn(|i| i as u8);
        for n in 0..=data.len() {
            let mut out = [0x55; MAX_READ + 16];
            let len = encode(0x051c, &data[..n], &mut out);
            assert_eq!(len, n + 12);
            assert_eq!(&out[..4], &[0xab, 0xcd, (n + 4) as u8, 0]);
            let mut body = [0x1c, 5, n as u8, 0].to_vec();
            body.extend_from_slice(&data[..n]);
            body.extend_from_slice(&[0xff, 0xff]);
            for (i, b) in body.iter().enumerate() {
                assert_eq!(out[i + 4] ^ MASK[i % 16], *b);
            }
            assert_eq!(&out[len - 2..len], &[0xdc, 0xba]);
            assert!(out[len..].iter().all(|&b| b == 0x55));
        }
    }
}
