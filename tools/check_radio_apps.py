#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Launch actual CWA packages from a virtual flash fixture. No device I/O."""
import argparse
import math
from pathlib import Path
from emulate_native import ADC1, JOURNAL, ROOT, Radio, fixture, pixels


def ais_samples():
    # GPSD AIVDM example as raw octets. Provide an independent HDLC stream.
    s = "177KQJ5000G?tO`K>RA1wUbN0TKH"
    data = int("".join(f"{ord(c) - (56 if c >= '`' else 48):06b}" for c in s), 2).to_bytes(21, "big")
    crc = 65535
    for b in data:
        crc ^= b
        for _ in range(8):
            crc = (crc >> 1) ^ (0x8408 if crc & 1 else 0)
    bits = "".join(f"{b:08b}"[::-1] for b in data + (crc ^ 65535).to_bytes(2, "little"))
    samples = []
    level = 250
    for bit in "01"*12 + "01111110" + bits.replace("11111", "111110") + "01111110" + "0"*12:
        if bit == "0":
            level = -level
        samples.extend([2048 + level] * 4)
    return samples


def robot_samples():
    phase = 0
    samples = []
    for hz, count in [(1200,108), (1500,564), (2300,528), (1900,600)]:
        for _ in range(count):
            phase += math.tau * hz / 12000
            samples.append(2048 + int(450 * math.sin(phase)))
    return samples


def check(image, elf, package):
    flash = fixture()
    data = package.read_bytes()
    split = 64 + int.from_bytes(data[16:18], "little")
    flash[0x102000:0x102000+split] = data[:split]
    flash[0x103000:0x103000+len(data)-split] = data[split:]
    radio = Radio(image, elf, flash)
    radio.run(43_000_000)
    initial = radio.frequency
    for key in ["menu", "5", "*", "*", "*", "menu"]:
        radio.press(key)
    assert radio.cpu.mem_read(radio.cpu_symbol("CW_APP_RUNS"),1)[0] == 1
    before = radio.screen()
    if package.stem in ("ais", "sstv"):
        ais = package.stem == "ais"
        assert radio.rf[0x47] == (0x6942 if ais else 0x6142) and not radio.speaker
        radio.af_samples = ais_samples() if ais else robot_samples()
        radio.af_index = 0
        radio.run(6_000_000)
        assert radio.af_index > 2000 and before != radio.screen()
        if ais:
            assert radio.frequency == 16197500
            radio.press("*")
            assert radio.frequency == 16202500
        else:
            assert all(pixels(radio.screen())[0][8:48]) and not any(pixels(radio.screen())[0][80:120])
    else:
        radio.press("up", hold=1_000_000, after=6_000_000)
        assert radio.frequency == initial + 1250, (initial, radio.frequency, radio.trace[-8:])
    radio.press("exit", hold=4_000_000, after=6_000_000)
    assert radio.frequency == initial and radio.rf[0x43] == 0x3028 and radio.rf[0x2b] == 0
    assert int.from_bytes(radio.cpu.mem_read(ADC1+0x38,4), "little") == 8
    assert not radio.speaker and not radio.violations and set(radio.programs + radio.erases) <= set(JOURNAL), (radio.speaker, radio.violations, radio.erases, radio.programs)
    used = radio.stack_used(radio.cpu_symbol("_ebss"))
    free = 0x20004000 - radio.cpu_symbol("_ebss")
    assert used < free - 512
    print(f"{package.name}: launch, input, EXIT, restore passed. Stack {used}/{free} bytes.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("script", type=Path, help="Channel Scout package from Radio Lab")
    args = parser.parse_args()
    for package in (ROOT / "simulator/web/apps/ais.cwa", ROOT / "simulator/web/apps/sstv.cwa", args.script):
        check(args.image.read_bytes(), args.elf, package)
