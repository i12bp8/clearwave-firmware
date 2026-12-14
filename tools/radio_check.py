#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Check a radio running ClearWave over the programming cable.

The tool only listens. It sends three kinds of request: the normal-mode
identity (0x0514), bounded logical reads (0x051B, the same reads CHIRP and the
backup tool use) and the read-only status report (0x7C1A). It never sends a
write, a remote key, tuning or anything that can transmit. Every action on the
radio is done by you on the keypad, and the tool watches what happens.

    tools/radio_check.py /dev/ttyUSB0            # guided checklist
    tools/radio_check.py /dev/ttyUSB0 --watch    # live status, Ctrl+C to stop

The report goes to backups/radio-check/ (Git-ignored), because it describes
your radio.
"""

import argparse
import binascii
from datetime import datetime, timezone
import fcntl
import json
import os
from pathlib import Path
import re
import secrets
import select
import stat
import struct
import sys
import termios
import time
import tty

ROOT = Path(__file__).resolve().parents[1]
MASK = bytes.fromhex("166C14E62E910D402135D5401303E980")
STATUS_LEN = 48
SCREENS = ("Radio", "Launcher", "Banks", "Power", "Transmit", "Sound", "Edit", "Install",
           "Cable", "About", "Channels", "Controls", "Settings", "Scan", "Range", "Scanning",
           "Apps", "Setup", "RF log")
KEYS = ["M", "EXIT", "Up", "Down"] + [str(d) for d in range(10)] + \
       ["*", "Upper side", "F", "Lower side", "PTT"]
MODES = ("FM", "AM", "USB")
STORAGE = ("ok", "flash I/O error", "storage corrupt", "no flash")
# The only requests this tool may send, with their payload sizes.
ALLOWED = {0x0514: 4, 0x051B: 8, 0x7C1A: 0}


def frame(opcode, payload=b""):
    if ALLOWED.get(opcode) != len(payload):
        raise ValueError(f"request 0x{opcode:04x} is outside the read-only set")
    body = struct.pack("<HH", opcode, len(payload)) + payload
    body += struct.pack("<H", binascii.crc_hqx(body, 0))
    return b"\xab\xcd" + struct.pack("<H", len(body) - 2) + \
        bytes(b ^ MASK[i % 16] for i, b in enumerate(body)) + b"\xdc\xba"


def unframe(raw):
    """Split a reply frame into (opcode, payload)."""
    if len(raw) < 8 or raw[:2] != b"\xab\xcd" or raw[-2:] != b"\xdc\xba":
        raise ValueError("bad framing")
    size, = struct.unpack_from("<H", raw, 2)
    body = bytes(b ^ MASK[i % 16] for i, b in enumerate(raw[4:4 + size]))
    opcode, length = struct.unpack_from("<HH", body)
    return opcode, body[4:4 + length]


def decode_status(d):
    """The 0x7C9A body (format 1) as a dictionary."""
    if len(d) != STATUS_LEN or d[0] != 1:
        raise ValueError("unknown status format; update tools/radio_check.py")
    u16 = lambda at: int.from_bytes(d[at:at + 2], "little")
    flags = d[1]
    key = lambda code: "none" if code == 0xFF else (KEYS[code] if code < len(KEYS) else f"#{code}")
    channel = None if d[45] == 0xFF else d[45] << 8 | d[46]
    return {
        "transmit_build": bool(flags & 1),
        "audio_open": bool(flags & 2),
        "receiver_on": bool(flags & 4),
        "storage_ok": bool(flags & 8),
        "locked": bool(flags & 16),
        "ptt_down": bool(flags & 32),
        "stock_layout": bool(flags & 64),
        "tone_heard": bool(flags & 128),
        "storage": STORAGE[d[2]] if d[2] < len(STORAGE) else f"#{d[2]}",
        "vfo": "AB"[d[3]] if d[3] < 2 else str(d[3]),
        "frequency_mhz": int.from_bytes(d[4:8], "little") / 100_000,
        "channel": None if channel is None else channel + 1,
        "mode": MODES[d[8]] if d[8] < 3 else f"#{d[8]}",
        "narrow": bool(d[9]),
        "squelch": d[10],
        "bars": d[11],
        "rssi": u16(12) & 511,
        "noise": u16(14) & 127,
        "glitch": u16(16) & 255,
        "battery_raw": u16(18),
        "battery_v": u16(20) / 100,
        "battery_percent": d[22],
        "bank": d[23] + 1,
        "uptime_s": int.from_bytes(d[24:28], "little") / 1000,
        "key_held": key(d[28]),
        "key_last": key(d[29]),
        "key_count": d[30],
        "screen": SCREENS[d[31]] if d[31] < len(SCREENS) else f"#{d[31]}",
        "registers": {f"0x{r:02x}": f"0x{u16(32 + 2 * i):04x}"
                      for i, r in enumerate((0x30, 0x33, 0x37, 0x43, 0x47, 0x3F))},
        "battery_type": d[44],
    }


class Link:
    def __init__(self, path):
        path = Path(path).resolve()
        if path.parent != Path("/dev") or not re.fullmatch(r"tty(USB|ACM)[0-9]+", path.name):
            raise ValueError("expected a USB serial tty such as /dev/ttyUSB0")
        self.fd = os.open(path, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
        if not stat.S_ISCHR(os.fstat(self.fd).st_mode):
            raise ValueError("not a character device")
        fcntl.ioctl(self.fd, termios.TIOCEXCL)
        self.original = termios.tcgetattr(self.fd)
        tty.setraw(self.fd)
        attrs = termios.tcgetattr(self.fd)
        attrs[2] &= ~(termios.CSTOPB | termios.CRTSCTS | termios.HUPCL)
        attrs[2] |= termios.CLOCAL | termios.CREAD
        attrs[4] = attrs[5] = termios.B38400
        termios.tcsetattr(self.fd, termios.TCSANOW, attrs)
        termios.tcflush(self.fd, termios.TCIFLUSH)
        self.session = secrets.randbits(32)

    def close(self):
        termios.tcsetattr(self.fd, termios.TCSANOW, self.original)
        os.close(self.fd)

    def _read(self, n, deadline):
        out = bytearray()
        while len(out) < n:
            left = deadline - time.monotonic()
            if left <= 0 or not select.select([self.fd], [], [], left)[0]:
                raise TimeoutError("the radio did not answer")
            out += os.read(self.fd, n - len(out))
        return bytes(out)

    def ask(self, opcode, payload, expect, timeout=2.0):
        request = frame(opcode, payload)
        termios.tcflush(self.fd, termios.TCIFLUSH)
        os.write(self.fd, request)
        deadline = time.monotonic() + timeout
        while True:
            # Skip screen mirror bytes and cable echo until a matching reply.
            while self._read(1, deadline) != b"\xab":
                pass
            if self._read(1, deadline) != b"\xcd":
                continue
            head = self._read(2, deadline)
            size, = struct.unpack("<H", head)
            if not 4 <= size <= 144:
                continue
            raw = b"\xab\xcd" + head + self._read(size + 4, deadline)
            if raw == request:
                continue
            try:
                opcode_seen, data = unframe(raw)
            except ValueError:
                continue
            if opcode_seen == expect:
                return data

    def identify(self):
        data = self.ask(0x0514, struct.pack("<I", self.session), 0x0515)
        return data[:16].split(b"\0", 1)[0].decode("ascii", "replace")

    def read(self, offset, size=128):
        data = self.ask(0x051B, struct.pack("<HBBI", offset, size, 0, self.session), 0x051C)
        return data[4:4 + size]

    def status(self):
        return decode_status(self.ask(0x7C1A, b"", 0x7C9A))


def line(s):
    audio = "OPEN " if s["audio_open"] else "quiet"
    return (f"{s['vfo']} {s['frequency_mhz']:10.5f} {s['mode']:<3} sq{s['squelch']} {audio} "
            f"rssi {s['rssi']:3} noise {s['noise']:3} glitch {s['glitch']:3} "
            f"bat {s['battery_v']:.2f} V {s['battery_percent']:3}%  key {s['key_held']:<10} "
            f"{s['screen']}")


class Checklist:
    def __init__(self, link, args):
        self.link, self.args = link, args
        self.results = []

    def record(self, name, ok, detail, data=None):
        mark = {True: "PASS", False: "FAIL", None: "SKIP"}[ok]
        print(f"  [{mark}] {name}: {detail}", flush=True)
        self.results.append({"check": name, "result": mark, "detail": detail, "data": data})

    def ask(self, prompt):
        if self.args.yes:
            return ""
        return input(f"\n{prompt}\n  Enter to continue, s to skip: ").strip().lower()

    def watch_until(self, seconds, done, every=0.15):
        end = time.monotonic() + seconds
        last = None
        while time.monotonic() < end:
            last = self.link.status()
            print("\r  " + line(last)[:118], end="", flush=True)
            if done(last):
                break
            time.sleep(every)
        print()
        return last

    def run(self):
        name = self.link.identify()
        s = self.link.status()
        self.record("Firmware answers", name.startswith("ClearWave"), name)
        self.record("Flash storage", s["storage_ok"], s["storage"] + (", stock map" if s["stock_layout"] else ""))
        self.build = "transmit" if s["transmit_build"] else "receive-only"
        print(f"  Build: {self.build}. Bank {s['bank']}. Screen: {s['screen']}.")
        v = s["battery_v"]
        self.record("Battery reading", 6.0 <= v <= 8.8, f"{v:.2f} V, {s['battery_percent']}%",
                    {"raw": s["battery_raw"]})
        self.check_chirp_read()
        self.check_keys()
        self.check_receive()
        self.check_settings()
        self.check_scan()
        self.check_transmit()

    def check_chirp_read(self):
        try:
            first = self.link.read(0x0000, 16)
            cal = self.link.read(0xB000, 16)
            again = self.link.read(0xB000, 16)
        except (TimeoutError, ValueError) as error:
            self.record("CHIRP-style reads", False, str(error))
            return
        ok = cal == again and len(set(cal)) > 1
        self.record("CHIRP-style reads", ok,
                    "channel 1 and calibration read consistently" if ok else "calibration reads differ or are blank")
        freq = int.from_bytes(first[:4], "little")
        if freq not in (0, 0xFFFFFFFF):
            print(f"  Channel 1 holds {freq / 100_000:.5f} MHz.")

    def check_keys(self):
        names = KEYS[:-1]
        if self.ask("KEYPAD: press every key once, in any order, from the home screen. "
                    "The tool listens for 60 seconds. Do not press PTT.") == "s":
            return self.record("Keypad", None, "skipped")
        seen = set()
        end = time.monotonic() + 60
        while time.monotonic() < end and len(seen) < len(names):
            held = self.link.status()["key_held"]
            if held in names and held not in seen:
                seen.add(held)
                print(f"    heard {held:<10} ({len(seen)}/{len(names)})", flush=True)
            time.sleep(0.05)
        missing = [k for k in names if k not in seen]
        self.record("Keypad", not missing, "all keys" if not missing else "not heard: " + ", ".join(missing))
        if self.build == "receive-only":
            if self.ask("PTT: hold PTT for one second. This build cannot transmit.") != "s":
                s = self.watch_until(8, lambda s: s["ptt_down"])
                self.record("PTT switch", s["ptt_down"], "pressed" if s["ptt_down"] else "not detected")
        else:
            self.record("PTT switch", None, "checked in the transmit step on this build")

    def check_receive(self):
        if self.ask("RECEIVE: connect the antenna, set squelch to 3 or more and tune to a "
                    "quiet frequency.") == "s":
            return self.record("Receiver", None, "skipped")
        quiet = [self.link.status() for _ in range(10)]
        closed = not any(s["audio_open"] for s in quiet)
        floor = sorted(s["rssi"] for s in quiet)[5]
        self.record("Squelch closed when quiet", closed, f"median RSSI {floor}, noise {quiet[5]['noise']}",
                    quiet[-1])
        if self.ask("Now tune to an active station: a repeater, a busy channel or a second radio "
                    "transmitting nearby. Wait for audio.") == "s":
            return self.record("Squelch opens on a signal", None, "skipped")
        s = self.watch_until(45, lambda s: s["audio_open"])
        self.record("Squelch opens on a signal", s["audio_open"],
                    f"{s['frequency_mhz']:.5f} MHz, RSSI {s['rssi']} (quiet {floor})", s)
        if s["audio_open"]:
            heard = input("  Did you hear clear audio from the speaker? [y/n] ").strip().lower() == "y" \
                if not self.args.yes else None
            self.record("Speaker audio", heard, "owner confirmed" if heard else "owner did not confirm")
            if s["tone_heard"]:
                print("  A CTCSS or DCS tone is detected on this signal.")

    def check_settings(self):
        start = self.link.status()
        target = 5 if start["squelch"] != 5 else 4
        if self.ask(f"SETTINGS: change squelch to {target} (F then {target}), wait five seconds "
                    "for the radio to save, switch the radio off and on, then come back here.") == "s":
            return self.record("Settings survive restart", None, "skipped")
        s = self.status_after_restart(start)
        if s is None:
            return
        self.record("Settings survive restart", s["squelch"] == target,
                    f"squelch {s['squelch']} after restart, expected {target}")

    def status_after_restart(self, before):
        end = time.monotonic() + 120
        while time.monotonic() < end:
            try:
                s = self.link.status()
            except TimeoutError:
                time.sleep(0.5)
                continue
            if s["uptime_s"] < before["uptime_s"]:
                return s
            time.sleep(0.5)
        self.record("Settings survive restart", False, "the radio did not restart within two minutes")
        return None

    def check_scan(self):
        if self.ask("SCAN: press M 4 and start a scan of your channels or a band.") == "s":
            return self.record("Scan", None, "skipped")
        s = self.watch_until(30, lambda s: s["screen"] == "Scanning")
        if s["screen"] != "Scanning":
            return self.record("Scan", False, "the radio never showed the scanning screen")
        freqs = {self.link.status()["frequency_mhz"] for _ in range(20)}
        self.record("Scan moves", len(freqs) > 1, f"{len(freqs)} different frequencies in 20 polls")
        if self.ask("Let it run until it stops on a signal (or press Enter to skip waiting).") != "s":
            s = self.watch_until(120, lambda s: s["audio_open"])
            self.record("Scan stops on a signal", s["audio_open"],
                        f"{s['frequency_mhz']:.5f} MHz, RSSI {s['rssi']}" if s["audio_open"] else "no stop")

    def check_transmit(self):
        if self.build != "transmit":
            return self.record("Transmit", None, "receive-only build")
        if not self.args.transmit:
            return self.record("Transmit", None, "run again with --transmit and a dummy load to check it")
        print("\nTRANSMIT: you key the radio yourself. Use a dummy load on a frequency your licence "
              "allows. The tool never transmits. It watches the PTT switch and the chip registers.")
        if input("  Type DUMMY LOAD to confirm the load is connected: ").strip() != "DUMMY LOAD":
            return self.record("Transmit", None, "not confirmed")
        # The radio refuses PTT while cable traffic is active and pauses serial
        # replies while keyed, so stay silent during the key-up.
        print("  The tool is now silent for 20 seconds. Wait 4 seconds, hold PTT for 2 seconds, release.")
        time.sleep(20)
        seen = input("  Did the screen show Transmitting and the red light come on? [y/n] ").strip().lower()
        self.record("Transmitter keys up on PTT", seen == "y", "owner confirmed" if seen == "y" else "not confirmed")
        back = self.watch_until(10, lambda s: not s["ptt_down"] and s["receiver_on"])
        ok = not back["ptt_down"] and back["receiver_on"]
        self.record("Returns to receive", ok, "receiver back on" if ok else "still keyed or PTT held", back)
        tx_bits = int(back["registers"]["0x30"], 16) & 2
        self.record("Transmitter off after release", not tx_bits, f"0x30={back['registers']['0x30']}")

    def save(self):
        out = ROOT / "backups" / "radio-check"
        out.mkdir(parents=True, exist_ok=True, mode=0o700)
        stamp = datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%SZ")
        path = out / f"{stamp}.json"
        path.write_text(json.dumps({"tool": "radio_check 1", "time": stamp, "build": self.build,
                                    "results": self.results}, indent=1))
        failed = [r["check"] for r in self.results if r["result"] == "FAIL"]
        print(f"\nReport: {path}")
        print("Everything checked passed." if not failed else "Failed: " + ", ".join(failed))
        return not failed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("device", help="the programming cable, for example /dev/ttyUSB0")
    parser.add_argument("--watch", action="store_true", help="print live status until Ctrl+C")
    parser.add_argument("--json", action="store_true", help="with --watch, print raw JSON lines")
    parser.add_argument("--transmit", action="store_true",
                        help="include the transmit step (you key up into a dummy load yourself)")
    parser.add_argument("--yes", action="store_true", help=argparse.SUPPRESS)
    args = parser.parse_args()
    os.umask(0o077)
    link = Link(args.device)
    try:
        if args.watch:
            print(f"Connected to {link.identify()}. Ctrl+C stops.")
            while True:
                s = link.status()
                print(json.dumps(s) if args.json else "\r" + line(s), end="\n" if args.json else "", flush=True)
                time.sleep(0.2)
        checklist = Checklist(link, args)
        try:
            checklist.run()
        except KeyboardInterrupt:
            print("\nStopped.")
        return 0 if checklist.save() else 1
    except KeyboardInterrupt:
        print()
        return 0
    except (TimeoutError, OSError) as error:
        print(f"\n{error}. Check the cable, that the radio is on and that it runs ClearWave "
              "with the status report enabled.", file=sys.stderr)
        return 2
    finally:
        link.close()


if __name__ == "__main__":
    sys.exit(main())
