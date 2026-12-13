#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Launch signal apps on the emulated receive image. No device I/O."""
import argparse
import math
from pathlib import Path
from emulate_native import ROOT, STACK_TOP, Radio, fixture, place_app


def sender(image, elf):
    """Use only the CPU emulator. Select a band and confirm on its simulated keypad."""
    package = (ROOT / "target/app-candidates/air-note.cwa").read_bytes()
    flash = fixture()
    # Same synthetic VHF calibration as emulate_native.check_transmit.
    flash[0x100f0:0x100f9] = bytes([0x5f] * 3 + [0x69] * 3 + [0x87] * 3)
    place_app(flash, 0, package)
    radio = Radio(image, elf, flash, transmit=True)
    radio.run(43_000_000)
    for k in ("menu", "8", "1", "menu", "up", "up", "up", "menu", "exit", "menu", "5", "menu"):
        radio.press(k)
        if radio.restarted:
            break
    assert radio.restarted
    radio.warm_reset()
    radio.run(30_000_000)
    assert radio.cpu.mem_read(radio.cpu_symbol("CW_APP_RUNS"), 1)[0] == 1
    for key in ("2", "menu", "menu"):
        radio.press(key, hold=6_000_000, after=5_000_000)
        assert not radio.keyups, "keyed before the permission prompt"
    start = len(radio.trace)
    radio.press("menu", hold=5_000_000, after=6_000_000)
    for _ in range(40):
        if radio.keyups and not radio.transmitting:
            break
        radio.run(2_000_000)
    assert len(radio.keyups) == 1 and not radio.transmitting and not radio.violations
    tones = []
    regs = {}
    for reg, value in radio.trace[start:]:
        regs[reg] = value
        if reg == 0x70 and value == 0xc3c3:
            tones.append(tuple(round(regs[r] * 131072 / 1353245) for r in (0x71, 0x72)))
    assert len(tones) == 15, tones
    print("Air Note simulated sender produced", len(tones), "tone pairs", flush=True)
    return tones


def samples(name, tones=None):
    """Known generated messages, one per decoder. 12-bit ADC centered at 2048."""
    if name == "pocsag":
        def word(data):
            rem = data << 10
            for i in reversed(range(21)):
                if rem & (1024 << i):
                    rem ^= 0x769 << i
            w = (data << 10) | rem
            return (w << 1) | (w.bit_count() & 1)

        # Send "OK" to a test address, followed by idle.
        msg = int(f"{ord('O') | ord('K') << 7:020b}"[::-1], 2)
        words = [0xaaaaaaaa] * 18 + [0x7cd215d8, word(12345 << 2), word(1 << 20 | msg), 0x7a89c197]
        return [2048 + (350 if w >> i & 1 else -350)
                for w in words for i in reversed(range(32)) for _ in range(4)]
    if name == "acars":
        body = bytearray()
        crc = 0
        for b in b"2.N123AB!H10\x02CLEARWAVE\x03":
            b |= (1 ^ (b.bit_count() & 1)) << 7
            body.append(b)
            crc ^= b
            for _ in range(8):
                crc = (crc >> 1) ^ (0x8408 if crc & 1 else 0)
        data = b"\xff" * 16 + b"\x16\x16\x01" + body + crc.to_bytes(2, "little") + b"\x7f"
        phase, last, audio = 0.3, 1, []
        for b in data:
            for i in range(8):
                bit = b >> i & 1
                for _ in range(4):
                    audio.append(2048 + round(500 * math.sin(phase)))
                    phase += math.tau / (4 if bit == last else 8)
                last = bit
        return audio
    # Public note "A". Generate every 100 ms DTMF pair independently.
    body = "0101"
    crc = 0
    for b in body.encode():
        crc ^= b
        for _ in range(8):
            crc = ((crc << 1) & 255) ^ (7 if crc & 128 else 0)
    audio = []
    expected = []
    for c in "C" + "".join("D" + d for d in body + f"{crc:03d}"):
        i = "123A456B789C*0#D".index(c)
        low, high = (697, 770, 852, 941)[i // 4], (1209, 1336, 1477, 1633)[i % 4]
        expected.append((low, high))
    if tones is not None:
        assert tones == expected, tones
    for i, (low, high) in enumerate(tones or expected):
        for j in range(3840 if i == 0 else 960):
            a = math.tau * j / 9600
            audio.append(2048 + round(380 * math.sin(a * low) + 440 * math.sin(a * high)))
    return audio


def check(image, elf, name, tones=None):
    package = (ROOT / "target/app-candidates" / f"{name}.cwa").read_bytes()
    flash = fixture()
    place_app(flash, 0, package)
    radio = Radio(image, elf, flash)
    radio.run(43_000_000)
    for key in ("menu", "5", "menu"):
        radio.press(key)
        if radio.restarted:
            break
    assert radio.restarted
    radio.warm_reset()
    radio.run(30_000_000)
    assert radio.cpu.mem_read(radio.cpu_symbol("CW_APP_RUNS"), 1)[0] == 1
    assert sum(b.bit_count() for b in radio.screen()[128:896]) > 40
    waiting = radio.screen()
    radio.af_samples = samples(name, tones) + [2048] * 4096
    radio.af_index = 0
    for _ in range(100):
        radio.run(2_000_000)
        if radio.screen() != waiting:
            break
    assert radio.screen() != waiting, f"{name} did not display the test message"
    radio.af_samples = []
    radio.run(4_000_000)
    if name == "air-note":
        for key in ("2", "menu", "menu"):
            before = radio.screen()
            radio.press(key, hold=6_000_000, after=5_000_000)
            assert radio.screen() != before, key
        assert not radio.keyups
    floor = 0x20000000 + int.from_bytes(package[56:60], "little")
    used = radio.stack_used(floor)
    print(name, used, "of", STACK_TOP - floor, "stack bytes", flush=True)
    assert used + 512 < STACK_TOP - floor
    radio.press("exit", hold=8_000_000)
    assert radio.restarted


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Assertions required")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--sender", type=Path, help="transmit ELF and binary prefix for simulated loopback")
    args = parser.parse_args()
    tones = sender(args.sender.with_suffix(".bin").read_bytes(), args.sender.with_suffix(".elf")) if args.sender else None
    for name in ("air-note", "pocsag", "acars"):
        check(args.image.read_bytes(), args.elf, name, tones)
