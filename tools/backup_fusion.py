#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Capture the documented normal-mode Fusion 7.0.0 logical backup on Linux."""

import argparse
import binascii
from datetime import datetime, timezone
import fcntl
import hashlib
import json
import os
import re
from pathlib import Path
import secrets
import select
import stat
import struct
import termios
import time
import tty

VERSION = "0.2.2"
ROOT = Path(__file__).resolve().parents[1]
FIRMWARE = b"F4HWN v7.0.0"
# The ClearWave receive-only trial is Fusion v7.0.0 with its author string changed;
# the protocol, logical map and calibration range are identical.
# Native ClearWave serves the same logical map read-only and reports its own identity.
NATIVE = b"ClearWave n1"
ACCEPTED_FIRMWARE = (FIRMWARE, b"CWave v7.0.0", NATIVE)
FUSION_REVISION = "f6f34cbc3e10dd688f8348cc7f4300a859064621"
MASK = bytes.fromhex("16 6C 14 E6 2E 91 0D 40 21 35 D5 40 13 03 E9 80")
REGIONS = {"configuration": (0, 0xB000), "calibration": (0xB000, 0xB200),
           "boot_logo": (0xC000, 0xD000)}


def transform(data):
    return bytes(byte ^ MASK[i % len(MASK)] for i, byte in enumerate(data))


def request_frame(opcode, payload):
    allowed = ((0x0514, 4), (0x051B, 8),
               (0x0720, 2), (0x0730, 2), (0x0750, 2))
    if (opcode, len(payload)) not in allowed:
        raise ValueError("Request outside the read-only protocol")
    body = struct.pack("<HH", opcode, len(payload)) + payload
    crc = binascii.crc_hqx(body, 0)
    return b"\xab\xcd" + struct.pack("<H", len(body)) + transform(
        body + struct.pack("<H", crc)
    ) + b"\xdc\xba"


def parse_reply(frame):
    if len(frame) < 12 or frame[:2] != b"\xab\xcd" or frame[-2:] != b"\xdc\xba":
        raise ValueError("Invalid response framing")
    length, = struct.unpack_from("<H", frame, 2)
    if not 4 <= length <= 144 or len(frame) != length + 8:
        raise ValueError("Invalid response length")
    body = transform(frame[4:-2])
    opcode, size = struct.unpack_from("<HH", body)
    if opcode == 0x0518:
        raise ValueError("Radio is in factory programming mode. Use normal startup.")
    if size != length - 4:
        raise ValueError(f"Unexpected reply fields for opcode 0x{opcode:04x}")
    # As in the pinned CHIRP driver, only the transport trailer is required.
    # Responses have no integrity CRC in the normal-mode protocol.
    return opcode, body[4:-2]


def read_exact(fd, length, deadline):
    data = bytearray()
    while len(data) < length:
        remaining = deadline - time.monotonic()
        if remaining <= 0 or not select.select([fd], [], [], remaining)[0]:
            raise TimeoutError("Radio did not return a complete response")
        chunk = os.read(fd, length - len(data))
        if not chunk:
            raise OSError("Serial connection closed")
        data.extend(chunk)
    return bytes(data)


def detect_bootloader(fd):
    """Recognize repeated factory bootloader announcements without sending bytes."""
    deadline = time.monotonic() + 2
    pending = bytearray()
    last = None
    repeats = 0
    while time.monotonic() < deadline:
        if not select.select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
            break
        chunk = os.read(fd, 256)
        if not chunk:
            break
        pending.extend(chunk)
        while len(pending) >= 4:
            if pending[:2] != b"\xab\xcd":
                del pending[0]
                continue
            length, = struct.unpack_from("<H", pending, 2)
            if not 36 <= length <= 144:
                del pending[0]
                continue
            if len(pending) < length + 8:
                break
            frame = bytes(pending[:length + 8])
            del pending[:length + 8]
            if frame[-2:] != b"\xdc\xba":
                continue
            body = transform(frame[4:4 + length])
            opcode, = struct.unpack_from("<H", body)
            version = body[20:36].split(b"\0", 1)[0]
            if opcode != 0x0518 or not re.fullmatch(rb"[0-9]+\.[0-9]+\.[0-9]+", version):
                continue
            identity = (body[4:20], version)
            repeats = repeats + 1 if identity == last else 1
            last = identity
            if repeats >= 3:
                return version.decode("ascii")
    return None


def receive_frame(fd, deadline):
    header = read_exact(fd, 4, deadline)
    length, = struct.unpack_from("<H", header, 2)
    if header[:2] != b"\xab\xcd" or not 4 <= length <= 144:
        raise ValueError("Unexpected serial data")
    return header + read_exact(fd, length + 4, deadline)


def exchange(fd, opcode, payload, expected):
    frame = request_frame(opcode, payload)
    if os.write(fd, frame) != len(frame):
        raise OSError("Partial serial request")
    deadline = time.monotonic() + 3
    response = receive_frame(fd, deadline)
    if response == frame:
        # Some CH340 cables echo host bytes. Require a separate radio response.
        response = receive_frame(fd, deadline)
    reply, data = parse_reply(response)
    if reply != expected:
        raise ValueError(f"Unexpected reply opcode 0x{reply:04x}")
    return data


def identify(fd, session):
    data = exchange(fd, 0x0514, struct.pack("<I", session), 0x0515)
    reported = data[:16].split(b"\0", 1)[0] if len(data) == 36 else b""
    if reported not in ACCEPTED_FIRMWARE:
        if reported == b"ClearWave s1" or re.fullmatch(rb"7\.\d\d\.\d\d", reported):
            raise ValueError(f"{reported.decode()} uses Quansheng's stock memory map; "
                             "back it up with the web installer, which reads that map")
        raise ValueError(f"Expected the Fusion v7.0.0 normal-mode protocol, got {reported!r}")
    if any(data[16:18]):
        raise ValueError("Radio reports a custom key or a lock screen")
    return reported.decode("ascii")


def read_region(fd, session, region, block=128):
    start, end = REGIONS[region]
    result = bytearray()
    for offset in range(start, end, block):
        size = min(block, end - offset)
        request = struct.pack("<HBBI", offset, size, 0, session)
        data = exchange(fd, 0x051B, request, 0x051C)
        if len(data) != size + 4 or data[:4] != struct.pack("<HBB", offset, size, 0):
            raise ValueError(f"Unexpected read response at logical offset 0x{offset:04x}")
        result.extend(data[4:])
    return bytes(result)


def read_slot_metadata(fd):
    families = (
        ("firmware", 0x0720, 5, 66),
        ("assets", 0x0750, 5, 52),
        ("applications", 0x0730, 64, 66),
    )
    inventory = {}
    for family, opcode, count, size in families:
        slots = []
        for slot in range(count):
            data = exchange(fd, opcode, bytes((slot, 0)), opcode + 1)
            if len(data) != size or data[0] != slot:
                raise ValueError(f"Unexpected {family} slot information")
            entry = {"slot": slot, "status": data[1]}
            if family == "assets":
                entry["running_slot"] = data[2]
                entry["running_assets_loaded"] = bool(data[3])
                entry["running_build_id"] = data[36:].hex()
                entry["header_hex"] = data[4:36].hex()
            else:
                entry["header_hex"] = data[2:].hex()
            slots.append(entry)
        inventory[family] = slots
    return json.dumps(inventory, indent=2).encode() + b"\n"


def save_backup(device, unit, files, usb_ids, inventory, reported):
    folder = ROOT / "backups"
    folder.mkdir(mode=0o700, exist_ok=True)
    if folder.is_symlink() or folder.stat().st_mode & 0o077:
        raise ValueError("Expected a private backup directory")
    now = datetime.now(timezone.utc)
    name = now.strftime("%Y%m%dT%H%M%S.%fZ")
    staging = folder / ("." + name)
    staging.mkdir(mode=0o700)
    manifest = {
        "timestamp_utc": now.isoformat(),
        "firmware_reported": reported,
        "fusion_reference_commit": FUSION_REVISION,
        "backup_tool_version": VERSION,
        "operator_unit_label": unit,
        "serial_adapter": str(device),
        "usb_adapter_vid_pid": usb_ids,
        "hardware_identity": "board, MCU and bootloader unverified",
        "scope": "active logical configuration bank, calibration, boot-logo sector",
        "files": {},
    }
    for filename, (region, data) in files.items():
        (staging / filename).write_bytes(data)
        bounds = [0, REGIONS["calibration"][1]] if region == "chirp" else REGIONS[region]
        manifest["files"][filename] = {
            "logical_range_end_exclusive": bounds,
            "bytes": len(data),
            "sha256": hashlib.sha256(data).hexdigest(),
        }
    if inventory is not None:
        filename = "slot-headers.json"
        (staging / filename).write_bytes(inventory)
        manifest["files"][filename] = {
            "scope": "64 app slot headers, 5 firmware slot headers and 5 asset zones",
            "bytes": len(inventory),
            "sha256": hashlib.sha256(inventory).hexdigest(),
        }
    (staging / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    staging.rename(folder / name)
    return name


def cable_ids(device):
    path = Path("/sys/class/tty") / device.resolve().name / "device"
    for parent in path.resolve(strict=True).parents:
        if (parent / "idVendor").is_file() and (parent / "idProduct").is_file():
            return ":".join((parent / field).read_text().strip()
                            for field in ("idVendor", "idProduct"))
    raise ValueError("Serial adapter USB identity unavailable")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device", type=Path, help="CH340 or Fusion USB CDC /dev/serial/by-id path or tty")
    parser.add_argument("--unit", required=True, help="Private operator label for the radio")
    parser.add_argument(
        "--probe-only",
        action="store_true",
        help="Verify normal startup and stop before reading regions (no backup is written)",
    )
    args = parser.parse_args()
    os.umask(0o077)
    try:
        device_path = args.device.resolve()
        allowed_vid_pid = {"ttyUSB": "1a86:7523", "ttyACM": "36b7:ffff"}
        match = re.fullmatch(r"(ttyUSB|ttyACM)[0-9]+", device_path.name)
        if device_path.parent != Path("/dev") or not match:
            raise ValueError("Expected a USB serial tty")
        usb_ids = cable_ids(device_path)
        if usb_ids != allowed_vid_pid[match[1]]:
            raise ValueError("Expected a documented CH340 or Fusion USB CDC device")
        fd = os.open(device_path, os.O_RDWR | os.O_NOCTTY | os.O_NONBLOCK)
        try:
            if not stat.S_ISCHR(os.fstat(fd).st_mode):
                raise ValueError("Expected a character device")
            fcntl.ioctl(fd, termios.TIOCEXCL)
            original = termios.tcgetattr(fd)
            try:
                tty.setraw(fd)
                attrs = termios.tcgetattr(fd)
                attrs[2] &= ~(termios.CSTOPB | termios.CRTSCTS | termios.HUPCL)
                attrs[2] |= termios.CLOCAL | termios.CREAD
                attrs[4] = attrs[5] = termios.B38400
                termios.tcsetattr(fd, termios.TCSANOW, attrs)
                termios.tcflush(fd, termios.TCIFLUSH)
                if select.select([fd], [], [], 0.3)[0]:
                    boot_version = detect_bootloader(fd)
                    if boot_version:
                        raise ValueError(
                            f"Factory bootloader {boot_version} heard passively. "
                            "Normal startup is required for backups."
                        )
                    raise ValueError("Unsolicited serial traffic. Confirm normal radio mode.")
                session = secrets.randbits(32)
                reported = identify(fd, session)
                print(f"Verified the Fusion v7.0.0 normal-mode read protocol ({reported}).", flush=True)
                if args.probe_only:
                    print("Probe only: the radio answered in normal mode; no regions read.", flush=True)
                    return
                first = read_region(fd, session, "calibration", 16)
                session = secrets.randbits(32)
                identify(fd, session)
                second = read_region(fd, session, "calibration", 16)
                if first != second or len(set(first)) <= 1:
                    raise ValueError("Calibration reads differ or contain a uniform fill")
                config = read_region(fd, session, "configuration")
                logo = read_region(fd, session, "boot_logo")
                inventory = None
                if reported in ("CWave v7.0.0", NATIVE.decode()):
                    print("Slot inventory unavailable on ClearWave.", flush=True)
                else:
                    try:
                        inventory = read_slot_metadata(fd)
                    except (OSError, ValueError) as error:
                        print(f"Slot metadata incomplete: {error}", flush=True)
            finally:
                termios.tcsetattr(fd, termios.TCSANOW, original)
        finally:
            os.close(fd)
        files = {
            "calibration-a.bin": ("calibration", first),
            "calibration-b.bin": ("calibration", second),
            "active-config.bin": ("configuration", config),
            "active-chirp-map.bin": ("chirp", config + first),
            "boot-logo-sector.bin": ("boot_logo", logo),
        }
        backup = save_backup(args.device, args.unit, files, usb_ids, inventory, reported)
        print(f"Verified both 512-byte calibration reads. Saved private backup {backup}.")
    except (OSError, ValueError) as error:
        parser.exit(1, f"Backup stopped: {error}\n")


if __name__ == "__main__":
    main()
