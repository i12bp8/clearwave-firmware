#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Program a ClearWave radio from the command line with CHIRP. Plug and play.

    tools/clearwave_chirp.py import channels.csv      # add/replace channels
    tools/clearwave_chirp.py export channels.csv      # radio -> CSV
    tools/clearwave_chirp.py download radio.img       # radio -> CHIRP image
    tools/clearwave_chirp.py upload radio.img         # CHIRP image -> radio

Needs CHIRP installed (it is used as a library) and the cable plugged in.
The port is found on its own; pass --port to choose. Fusion 7.0.0's CHIRP
driver (GPL, by its authors) is downloaded from the official Fusion release
on first use, checked against a pinned SHA-256 and kept in ~/.cache/clearwave.
It is never copied into this repository.

The radio needs no key press. It still refuses calibration, impossible
frequencies, clearing a channel's transmit lock and every transmit setting;
see docs/chirp.md. `import` saves the radio's previous contents as a CHIRP
image next to the CSV before it uploads, so you can always go back.
"""

import argparse
import csv
import datetime
import glob
import hashlib
import importlib.util
import os
from pathlib import Path
import sys
import time
import urllib.request

DRIVER_NAME = "f4hwn.chirp.v7.0.0.py"
DRIVER_URL = ("https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/download/v7.0.0/"
              + DRIVER_NAME)
DRIVER_SHA256 = "8eb622ec4a4eeaa26cf77ef878022e066b3d674d9fa214bf99c889571b9f4f41"
MODEL = "UV-K1 & UV-K5 V3 (F4HWN)"
AIRBAND = (108_000_000, 137_000_000)
CHIRP_IMG_MAGIC = b"\x00\xffchirp\xeeimg\x00\x01"
ROOT = Path(__file__).resolve().parents[1]


def fail(message):
    sys.exit(f"clearwave-chirp: {message}")


def chirp_modules():
    try:
        from chirp import chirp_common, memmap
        from chirp.drivers import generic_csv
    except ImportError:
        fail("CHIRP is not installed. Install CHIRP (next) first, for example "
             "`yay -S chirp-next` on Arch or `pipx install chirp` elsewhere.")
    return chirp_common, memmap, generic_csv


def driver_path(explicit):
    if explicit:
        return Path(explicit)
    local = ROOT / ".reference/recovery" / DRIVER_NAME
    if local.is_file():
        return local
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "clearwave" / DRIVER_NAME
    if not cache.is_file():
        print(f"Downloading Fusion's CHIRP driver from the official release...", file=sys.stderr)
        req = urllib.request.Request(DRIVER_URL, headers={"User-Agent": "clearwave-chirp"})
        with urllib.request.urlopen(req, timeout=30) as res:
            data = res.read(2_000_000)
        if hashlib.sha256(data).hexdigest() != DRIVER_SHA256:
            fail("the downloaded driver does not match its pinned SHA-256; nothing was used")
        cache.parent.mkdir(parents=True, exist_ok=True)
        cache.write_bytes(data)
    return cache


def load_driver(path):
    if hashlib.sha256(path.read_bytes()).hexdigest() != DRIVER_SHA256:
        fail(f"{path} is not Fusion 7.0.0's CHIRP driver (SHA-256 mismatch)")
    chirp_common, _, _ = chirp_modules()
    spec = importlib.util.spec_from_file_location("clearwave_f4hwn", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    for value in vars(module).values():
        if (isinstance(value, type) and issubclass(value, chirp_common.CloneModeRadio)
                and getattr(value, "MODEL", None) == MODEL):
            return module, value
    fail("the driver has no UV-K5 V3 (F4HWN) radio class")


def find_port(explicit):
    if explicit:
        return explicit
    ports = sorted(glob.glob("/dev/serial/by-id/*"))
    if not ports:
        ports = sorted(glob.glob("/dev/ttyUSB*") + glob.glob("/dev/ttyACM*")
                       + glob.glob("/dev/cu.usbserial*") + glob.glob("/dev/cu.wchusbserial*"))
    if not ports:
        fail("no programming cable found. Plug it in and turn the radio on.")
    if len(ports) > 1:
        fail("several serial ports found; choose one with --port:\n  " + "\n  ".join(ports))
    return ports[0]


def progress(status):
    if status.max:
        pct = 100 * status.cur // status.max
        print(f"\r{status.msg}: {pct:3d}%", end="", file=sys.stderr, flush=True)


class Radio:
    def __init__(self, args):
        import serial
        self.module, cls = load_driver(driver_path(args.driver))
        self.port = find_port(args.port)
        self.pipe = serial.Serial(self.port, 38400, timeout=6)
        self.radio = cls(self.pipe)
        self.radio.status_fn = progress
        self.radio.upload_calibration = False

    def download(self):
        self.radio.sync_in()
        print(f"\rRead {self.radio.FIRMWARE_VERSION or 'radio'} on {self.port}.        ", file=sys.stderr)
        return self.radio.get_mmap().get_packed()

    def load(self, image):
        _, memmap, _ = chirp_modules()
        self.radio._mmap = memmap.MemoryMapBytes(image)
        self.radio.process_mmap()

    def upload(self):
        """Write 0x0000-0xA178 in order with the driver's own frame functions.

        A block that gets no reply is sent again, up to SENDS times in all. On the K-plug a frame
        is occasionally lost (the radio still shows Ready for CHIRP and waits
        for that block). A block the radio refused is not accepted twice: it
        has already stopped the import, so the resend fails too and we stop.
        """
        m = self.module
        image = self.radio.get_mmap().get_packed()
        m._sayhello(self.pipe)
        total = m.PROG_SIZE
        for addr in range(0, total, m.MEM_BLOCK):
            block = image[addr:min(addr + m.MEM_BLOCK, total)]
            for attempt in range(1, SENDS + 1):
                try:
                    m._writemem(self.pipe, block, addr)
                    break
                except Exception as error:
                    if attempt == SENDS:
                        print(file=sys.stderr)
                        fail(f"upload stopped at 0x{addr:04X} ({error}). Restart the radio before "
                             f"trying again; blocks before 0x{addr:04X} may already be written.")
                    print(f"\rNo reply to block 0x{addr:04X}; sending it again ({attempt + 1}/{SENDS}).",
                          file=sys.stderr)
                    time.sleep(0.5)
                    self.pipe.reset_input_buffer()
            print(f"\rUploading to radio: {100 * (addr + len(block)) // total:3d}%", end="",
                  file=sys.stderr, flush=True)
        m._resetradio(self.pipe)
        print("\rUploaded. The radio shows Import complete and restarts.        ", file=sys.stderr)


def stamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


# Copies of one block sent before giving up; the K-plug loses some frames.
SENDS = 4
ATTRIBUTES = 0x8000
LIST_NAMES = 0x880E


def set_scan_list(radio, number, scan_list, name=None):
    """Put memory `number` in scan list 1-24 and clear the attribute's unused
    top bits, which the driver leaves set when it fills an erased slot (ClearWave
    reads bit 7 as not scannable)."""
    at = ATTRIBUTES + 2 * (number - 1)
    mmap = radio.get_mmap()
    band = mmap[at][0] & 0x1F
    mmap[at] = bytes([band, scan_list])
    if name:
        label = LIST_NAMES + 4 * (scan_list - 1)
        mmap[label] = name.encode("ascii")[:3].ljust(4, b"\0")


def apply_csv(radio, path, scan_list=None, list_name=None):
    chirp_common, _, generic_csv = chirp_modules()
    source = generic_csv.CSVRadio(str(path))
    features = radio.get_features()
    lo, hi = features.memory_bounds
    levels = features.valid_power_levels
    changed, problems = [], []
    with open(path, newline="") as f:
        locations = [int(row["Location"]) for row in csv.DictReader(f) if row.get("Location", "").strip()]
    for number in locations:
        mem = source.get_memory(number)
        if mem.empty:
            continue
        if not lo <= number <= hi:
            problems.append(f"Location {number}: outside {lo}-{hi}")
            continue
        if mem.power is not None:
            # The driver matches power by label; map a CSV value to its level.
            same = [level for level in levels if str(level) == str(mem.power)]
            mem.power = same[0] if same else min(
                levels[1:], key=lambda level: abs(float(level) - float(mem.power)))
        errors = [str(e) for e in radio.validate_memory(mem)]
        if errors:
            problems.append(f"Location {number} ({mem.name}): " + "; ".join(errors))
            continue
        radio.set_memory(mem)
        if AIRBAND[0] <= mem.freq <= AIRBAND[1]:
            # Receive-only by design: set the channel's TX lock on airband.
            mem = radio.get_memory(number)
            mem.extra["txLock"].value = 1
            radio.set_memory(mem)
        if scan_list:
            set_scan_list(radio, number, scan_list, list_name)
        changed.append(f"{number:4d} {mem.name:<10} {mem.freq / 1e6:11.5f} MHz {mem.mode}")
    return changed, problems


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--port", help="serial port (found automatically)")
    parser.add_argument("--driver", help="path to f4hwn.chirp.v7.0.0.py (downloaded automatically)")
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("import", help="add or replace channels from a CHIRP CSV and upload")
    p.add_argument("csv", type=Path)
    p.add_argument("--dry-run", action="store_true", help="show what would change; write nothing")
    p.add_argument("--scan-list", type=int, choices=range(1, 25), metavar="1-24",
                   help="put the imported channels in this scan list")
    p.add_argument("--list-name", help="up to 3 letters for that scan list, for example AIR")
    p = sub.add_parser("export", help="save the radio's channels as a CHIRP CSV")
    p.add_argument("csv", type=Path)
    p = sub.add_parser("download", help="save the radio as a CHIRP image (.img)")
    p.add_argument("image", type=Path, nargs="?")
    p = sub.add_parser("upload", help="write a CHIRP image (.img) to the radio")
    p.add_argument("image", type=Path)
    args = parser.parse_args()

    if args.command == "import" and not args.csv.is_file():
        fail(f"{args.csv} not found")
    if args.command == "upload" and not args.image.is_file():
        fail(f"{args.image} not found")
    r = Radio(args)

    if args.command == "download":
        out = args.image or Path(f"clearwave-{stamp()}.img")
        r.download()
        r.radio.save_mmap(str(out))       # with CHIRP's metadata: opens in CHIRP desktop
        print(f"Saved {out}")
    elif args.command == "export":
        r.download()
        _, _, generic_csv = chirp_modules()
        out = generic_csv.CSVRadio(None)
        lo, hi = r.radio.get_features().memory_bounds
        for number in range(lo, hi + 1):
            mem = r.radio.get_memory(number)
            if not mem.empty:
                out.set_memory(mem)
        out.save(str(args.csv))
        print(f"Saved {args.csv}")
    elif args.command == "upload":
        image = args.image.read_bytes()
        # CHIRP desktop appends metadata after the raw map in its .img files.
        image = image.split(CHIRP_IMG_MAGIC, 1)[0]
        if len(image) < r.module.PROG_SIZE:
            fail(f"{args.image} is not a UV-K5 V3 (F4HWN) image ({len(image)} bytes)")
        r.load(image)
        r.upload()
    else:
        r.download()
        saved = args.csv.with_name(f"{args.csv.stem}-radio-before-{stamp()}.img")
        if not args.dry_run:
            r.radio.save_mmap(str(saved))
        changed, problems = apply_csv(r.radio, args.csv, args.scan_list, args.list_name)
        for line in changed:
            print("  " + line)
        for line in problems:
            print("  skipped " + line, file=sys.stderr)
        if not changed:
            fail("no channels to write")
        if args.dry_run:
            print(f"Dry run: {len(changed)} channels would be written.")
            return
        print(f"Previous contents saved to {saved}")
        r.upload()


if __name__ == "__main__":
    main()
