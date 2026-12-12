#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Check an offline Fusion v7 image package against the pinned source layout."""

import argparse
import hashlib
from pathlib import Path
import struct
import zlib

FLASH_START = 0x08002800
FLASH_END = 0x08020000
RAM_START = 0x20000000
RAM_END = 0x20004000
ASSET_LIMIT = 0x4000
ASSET_HEADER_BYTES = 32
TRAILER_BYTES = 16


def verify_raw(image):
    image_bytes = len(image)
    if not 8 <= image_bytes <= FLASH_END - FLASH_START:
        raise ValueError("Raw image size is outside the Fusion application region")
    if image_bytes >= TRAILER_BYTES and image[-TRAILER_BYTES:-TRAILER_BYTES + 4] == b"FWAT":
        raise ValueError("Expected a raw application image without an FWAT trailer")
    stack, reset = struct.unpack_from("<II", image)
    if not RAM_START < stack <= RAM_END or stack % 8:
        raise ValueError("Initial stack pointer is outside the aligned SRAM range")
    reset_address = reset & ~1
    if not (reset & 1 and FLASH_START + 8 <= reset_address < FLASH_START + image_bytes):
        raise ValueError("Reset vector is outside the Thumb application image")


def verify(package):
    if not TRAILER_BYTES + ASSET_HEADER_BYTES + 9 <= len(package) <= (
        FLASH_END - FLASH_START + ASSET_LIMIT + TRAILER_BYTES
    ):
        raise ValueError("Package size is outside the Fusion layout")
    magic, image_bytes, asset_bytes, crc = struct.unpack_from(
        "<4sIII", package, len(package) - TRAILER_BYTES
    )
    if (magic != b"FWAT" or
            not 8 <= image_bytes <= FLASH_END - FLASH_START or
            not ASSET_HEADER_BYTES < asset_bytes <= ASSET_LIMIT or
            image_bytes + asset_bytes != len(package) - TRAILER_BYTES):
        raise ValueError("Invalid Fusion package trailer or region sizes")
    if zlib.crc32(package[:-TRAILER_BYTES]) != crc:
        raise ValueError("Fusion package CRC mismatch")
    verify_raw(package[:image_bytes])
    magic, version, header_size, payload_size, asset_crc, build_id = struct.unpack_from(
        "<4sHHII16s", package, image_bytes
    )
    if (magic, version, header_size, payload_size) != (
        b"FWA1", 1, ASSET_HEADER_BYTES, asset_bytes - ASSET_HEADER_BYTES
    ):
        raise ValueError("Invalid firmware assets header")
    payload = package[image_bytes + ASSET_HEADER_BYTES:-TRAILER_BYTES]
    if zlib.crc32(payload) != asset_crc:
        raise ValueError("Firmware assets CRC mismatch")
    return image_bytes, asset_bytes, build_id


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("package", type=Path)
    parser.add_argument("--sha256")
    parser.add_argument("--raw", action="store_true")
    args = parser.parse_args()
    max_bytes = FLASH_END - FLASH_START + ASSET_LIMIT + TRAILER_BYTES
    try:
        with args.package.open("rb") as source:
            data = source.read(max_bytes + 1)
        digest = hashlib.sha256(data).hexdigest()
        if args.sha256 and digest != args.sha256:
            raise ValueError("Package SHA-256 mismatch")
        if args.raw:
            verify_raw(data)
            print(f"Raw Fusion application image {len(data)} B, resident assets")
        else:
            image, assets, build_id = verify(data)
            print(f"Fusion image {image} B, assets {assets} B, build ID {build_id.hex()}")
    except (OSError, ValueError) as error:
        parser.exit(1, f"Validation stopped: {error}\n")


if __name__ == "__main__":
    main()
