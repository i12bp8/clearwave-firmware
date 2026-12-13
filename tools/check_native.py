#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Verify the ClearWave ARM build before emulation, without a Fusion checkout."""
from pathlib import Path
import struct
import sys
from elftools.elf.elffile import ELFFile


def verify(image, elf):
    start, end = 0x08002800, 0x08020000
    if not 192 <= len(image) <= end - start or elf["e_machine"] != "EM_ARM":
        raise ValueError("Invalid ClearWave application size or architecture")
    symbols = elf.get_section_by_name(".symtab")
    vector = elf.get_section_by_name(".vector_table")
    if vector["sh_addr"] != start or vector["sh_size"] != 192:
        raise ValueError("Unexpected PY32F071 vector layout")
    stack, reset = struct.unpack_from("<II", image)
    if stack != 0x20003880 or reset != symbols.get_symbol_by_name("cw_reset")[0]["st_value"]:
        raise ValueError("Stack or reset vector mismatch")
    if not reset & 1 or reset != elf["e_entry"] or not start + 192 <= reset - 1 < start + len(image):
        raise ValueError("Invalid ClearWave Thumb entry point")
    expected = bytearray()
    for part in elf.iter_segments():
        if part["p_type"] != "PT_LOAD" or not part["p_filesz"]:
            continue
        offset = part["p_paddr"] - start
        if offset < len(expected) or offset + part["p_filesz"] > len(image):
            raise ValueError("Overlapping or out-of-range load segment")
        expected.extend(bytes(offset - len(expected)))
        expected.extend(part.data())
    if image != expected:
        raise ValueError("Binary differs from native ELF load segments")


if __name__ == "__main__":
    with open(sys.argv[2], "rb") as source:
        verify(Path(sys.argv[1]).read_bytes(), ELFFile(source))
    print("ClearWave native ARM image matches ELF, vector table and application bounds.")
