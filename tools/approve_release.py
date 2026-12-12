#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Approve the ClearWave images for the web installer.

Run after the full test suite has passed on exactly these images: the
receive-only build (the default) and the transmit build, built from the same
tree. Writes simulator/web/firmware/release.json, which the installer, Radio
Lab, the site build and the browser tests all read, so an update needs no code
changes. The installer asks for extra acknowledgements before the transmit
build, and a new radio still cannot transmit until a band is chosen on it.
"""
import argparse
from datetime import date
import hashlib
import json
from pathlib import Path
import struct
import sys

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / "simulator/web/firmware/release.json"
APP_BASE = 0x0800_2800
APP_BYTES = 0x0802_0000 - APP_BASE


def describe(path, build):
    data = path.read_bytes()
    if not 0 < len(data) <= APP_BYTES:
        sys.exit(f"{path.name} is {len(data)} bytes; the application area holds {APP_BYTES}.")
    stack, reset = struct.unpack_from("<II", data)
    if not (0x2000_0000 < stack <= 0x2000_4000) or not (APP_BASE < reset < APP_BASE + len(data)):
        sys.exit(f"{path.name} is not a UV-K5 V3 application image (vector table).")
    pages = -(-len(data) // 256)
    return {
        "build": build,
        "file": path.name,
        "size": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "pages": pages,
        "padding": pages * 256 - len(data),
        "last_address": f"0x{APP_BASE + pages * 256 - 1:08X}",
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path, nargs="?", default=ROOT / "target/clearwave-native.bin")
    parser.add_argument("--transmit", type=Path, default=ROOT / "target/clearwave-native-tx.bin")
    parser.add_argument("--notes", default="", help="One-line summary shown before installing")
    parser.add_argument("--version", default=date.today().strftime("%Y.%m.%d"))
    args = parser.parse_args()
    release = {"name": "ClearWave", "version": args.version, "notes": args.notes}
    # The receive-only build stays the top-level, default entry.
    release.update(describe(args.image, "Receive only"))
    release["transmit"] = describe(args.transmit, "Transmit")
    RELEASE.write_text(json.dumps(release, indent=2) + "\n")
    for entry in (release, release["transmit"]):
        print(f"Approved {release['version']} {entry['build']}: {entry['size']} B, {entry['pages']} pages, "
              f"SHA-256 {entry['sha256']}")


if __name__ == "__main__":
    main()
