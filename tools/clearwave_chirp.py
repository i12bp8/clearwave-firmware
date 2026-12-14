#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Program a ClearWave radio from the command line with CHIRP. Plug and play.

    tools/clearwave_chirp.py import channels.csv      # add/replace channels
    tools/clearwave_chirp.py export channels.csv      # radio -> CSV
    tools/clearwave_chirp.py download radio.img       # radio -> CHIRP image
    tools/clearwave_chirp.py upload radio.img         # CHIRP image -> radio

Needs CHIRP installed (it is used as a library) and the cable plugged in.
The port is found on its own; pass --port to choose. It uses ClearWave's own
CHIRP driver, tools/chirp-driver/uvk5_clearwave.py. Run from a checkout, it
uses that file; run on its own, it downloads the pinned copy from GitHub,
checks its SHA-256 and keeps it in ~/.cache/clearwave.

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
import urllib.request

DRIVER_NAME = "uvk5_clearwave.py"
DRIVER_COMMIT = "38f10a6a010b4e0220b921db67c977e2853e2af0"
DRIVER_URL = (f"https://raw.githubusercontent.com/i12bp8/clearwave-firmware/{DRIVER_COMMIT}"
              f"/tools/chirp-driver/{DRIVER_NAME}")
DRIVER_SHA256 = "25fde98c174cc8248ec57488da89bcbf5476e56c9c2d4bbca3c6dd010073d890"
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
    local = Path(__file__).resolve().parent / "chirp-driver" / DRIVER_NAME
    if local.is_file():
        return local
    cache = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "clearwave" / DRIVER_NAME
    if not cache.is_file() or hashlib.sha256(cache.read_bytes()).hexdigest() != DRIVER_SHA256:
        print("Downloading ClearWave's CHIRP driver...", file=sys.stderr)
        req = urllib.request.Request(DRIVER_URL, headers={"User-Agent": "clearwave-chirp"})
        with urllib.request.urlopen(req, timeout=30) as res:
            data = res.read(2_000_000)
        if hashlib.sha256(data).hexdigest() != DRIVER_SHA256:
            fail("the downloaded driver does not match its pinned SHA-256; nothing was used")
        cache.parent.mkdir(parents=True, exist_ok=True)
        cache.write_bytes(data)
    return cache


def load_driver(path):
    chirp_common, _, _ = chirp_modules()
    spec = importlib.util.spec_from_file_location("clearwave_driver", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    cls = getattr(module, "ClearWaveUVK5V3Radio", None)
    if not (isinstance(cls, type) and issubclass(cls, chirp_common.CloneModeRadio)):
        fail(f"{path} is not ClearWave's CHIRP driver")
    return module, cls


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

    def download(self):
        self.radio.sync_in()
        print(f"\rRead {self.radio.FIRMWARE_VERSION or 'radio'} on {self.port}.        ", file=sys.stderr)
        return self.radio.get_mmap().get_packed()

    def load(self, image):
        _, memmap, _ = chirp_modules()
        self.radio._mmap = memmap.MemoryMapBytes(image)
        self.radio.process_mmap()

    def upload(self):
        # The driver resends a block the cable lost, up to four times.
        try:
            self.radio.sync_out()
        except Exception as error:
            print(file=sys.stderr)
            fail(f"upload stopped ({error}). Restart the radio before trying again; "
                 "blocks before the error may already be written.")
        print("\rUploaded. The radio shows Import complete and restarts.        ", file=sys.stderr)


def stamp():
    return datetime.datetime.now().strftime("%Y%m%d-%H%M%S")


LIST_NAMES = 0x880E


def name_scan_list(radio, scan_list, name):
    """Give scan list 1-24 a name of up to three letters."""
    radio.get_mmap()[LIST_NAMES + 4 * (scan_list - 1)] = name.upper().encode("ascii")[:3].ljust(4, b"\0")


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
        if mem.power is not None and str(mem.power) not in map(str, levels):
            mem.power = min(levels, key=lambda level: abs(float(level) - float(mem.power)))
        errors = [str(e) for e in radio.validate_memory(mem)]
        if errors:
            problems.append(f"Location {number} ({mem.name}): " + "; ".join(errors))
            continue
        # The driver sets the TX lock on airband channels itself.
        radio.set_memory(mem)
        if scan_list:
            # A new channel has the driver's fields only once it is stored.
            mem = radio.get_memory(number)
            mem.extra["scan_list"].value = str(scan_list)
            radio.set_memory(mem)
        changed.append(f"{number:4d} {mem.name:<10} {mem.freq / 1e6:11.5f} MHz {mem.mode}")
    if scan_list and list_name and changed:
        name_scan_list(radio, scan_list, list_name)
    return changed, problems


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--port", help="serial port (found automatically)")
    parser.add_argument("--driver", help="path to uvk5_clearwave.py (found or downloaded automatically)")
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
        if len(image) != r.module.MEM_SIZE:
            fail(f"{args.image} is not a ClearWave image ({len(image)} bytes, expected {r.module.MEM_SIZE})")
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
