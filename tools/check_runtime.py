#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Exercise Pulse on the ARM emulator with synthetic DMA completions."""
import struct
import sys
import zlib
from pathlib import Path
from emulate_native import ROOT, STACK_TOP, Radio, fixture, place_app

DMA = 0x40020000
TIM = 0x40000400


class Capture(Radio):
    flags = blocks = 0
    active = False

    def reg32(self, addr):
        return int.from_bytes(self.cpu.mem_read(addr, 4), "little")

    def on_write(self, uc, access, address, size, value, data):
        if address == DMA + 4:
            self.flags &= ~value
        if address == TIM:
            self.active = bool(value & 1)
            if self.active:
                assert self.reg32(DMA + 12) == 64
                assert self.reg32(DMA + 16) == 0x40012450
                assert self.reg32(TIM + 44) == 5999
                self.last = self.ticks
        super().on_write(uc, access, address, size, value, data)

    def on_read(self, uc, access, address, size, value, data):
        if address == DMA:
            if self.active and self.ticks - self.last >= 80:
                self.last = self.ticks
                half = self.blocks % 2
                self.flags |= 2 if half else 4
                self.blocks += 1
                samples = [2048, 2755, 3048, 2755, 2048, 1341, 1048, 1341]
                uc.mem_write(self.reg32(DMA + 20) + half * 64, struct.pack("<32H", *(samples * 4)))
            uc.mem_write(address, struct.pack("<I", self.flags))
            return
        super().on_read(uc, access, address, size, value, data)


def check(image, elf):
    flash = fixture()
    floor = 0x20000000
    for i, name in enumerate(("pulse-scope", "pulse-log")):
        package = (ROOT / f"target/app-candidates/{name}.cwa").read_bytes()
        place_app(flash, i, package)
        floor = max(floor, 0x20000000 + struct.unpack_from("<I", package, 56)[0])
    radio = Capture(Path(image).read_bytes(), elf, flash)
    radio.run(43_000_000)
    for k in ("menu", "5", "menu"):
        radio.press(k)
    assert radio.restarted
    radio.warm_reset()
    radio.run(30_000_000)
    runs = radio.cpu_symbol("CW_APP_RUNS")
    assert radio.active and radio.blocks > 1, (radio.active, radio.blocks)
    radio.press("1")
    radio.press("menu", after=12_000_000)
    assert not radio.active and radio.cpu.mem_read(runs, 1)[0] == 2
    assert not radio.reg32(DMA + 8) & 1
    before = flash[0x102000:]
    radio.press("menu", after=15_000_000)
    at = 0x104000 + 4064 - 128
    rec = flash[at:at+128]
    assert rec[:22] == b"CF1\x16last" + bytes(12) + b"\xe8\x03" and any(rec[22:26]), rec
    assert zlib.crc32(rec[:124]) == int.from_bytes(rec[124:], "little")
    assert flash[0x102000:at] + flash[at+128:] == before[:at-0x102000] + before[at+128-0x102000:]
    writes = len(radio.erases), len(radio.programs)
    radio.press("menu")
    assert writes == (len(radio.erases), len(radio.programs)), "identical save rewrote flash"
    radio.press("1")
    radio.press("*", after=15_000_000)
    assert flash[0x102000:] == before
    radio.press("2", after=12_000_000)
    assert radio.active and radio.cpu.mem_read(runs, 1)[0] == 3
    free = STACK_TOP - floor - radio.stack_used(floor)
    assert free >= 512, free
    print("Stack watermark above largest module", free, "bytes free")
    radio.press("exit")
    assert not radio.active and not radio.violations and not radio.keyups
    print("Pulse module round trip, DMA, DSP, flash isolation and cleanup passed", radio.blocks)


if __name__ == "__main__":
    check(*sys.argv[1:])
