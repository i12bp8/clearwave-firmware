#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Run Fusion's own CHIRP driver against native ClearWave in the ARM emulator.

The driver (`f4hwn.chirp.v7.0.0.py` from the Fusion 7.0.0 release, GPL) is
loaded from the local reference directory, not copied into this repository.
Its serial functions run unmodified: hello, the full download, the upload with
its final reset. Only CHIRP's GUI and data-model libraries are stubbed, which
the wire protocol does not use. Uploads need no key press on the radio. Usage:

    tools/check_chirp.py target/clearwave-native.bin target/thumbv6m-none-eabi/release/clearwave-native
"""

import argparse
import importlib.util
from pathlib import Path
import struct
import sys
import types

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import emulate_native as emu  # noqa: E402

DRIVER = ROOT / ".reference/recovery/f4hwn.chirp.v7.0.0.py"
TICK_S = 50e-6


class Anything:
    """Stands in for CHIRP's GUI and settings objects at import time."""
    def __init__(self, *args, **kwargs):
        pass

    def __call__(self, *args, **kwargs):
        return Anything()

    def __getattr__(self, name):
        return Anything()


def stub_chirp():
    class RadioError(Exception):
        pass

    class Status:
        cur = max = 0
        msg = ""

    def module(name, **attrs):
        m = types.ModuleType(name)
        m.__getattr__ = lambda attr: Anything
        m.__dict__.update(attrs)
        sys.modules[name] = m
        return m

    chirp = module("chirp")
    parts = dict(
        chirp_common=module("chirp.chirp_common", CloneModeRadio=type("CloneModeRadio", (), {}),
                            Status=Status, PowerLevel=Anything),
        directory=module("chirp.directory", register=lambda cls: cls),
        bitwise=module("chirp.bitwise"),
        memmap=module("chirp.memmap", MemoryMapBytes=bytes),
        errors=module("chirp.errors", RadioError=RadioError),
        util=module("chirp.util", hexprint=lambda data: data.hex()),
        settings=module("chirp.settings"),
    )
    chirp.__dict__.update(parts)
    module("wx")
    return RadioError


class Pipe:
    """A pyserial-like port into the emulated radio."""
    def __init__(self, radio):
        self.radio = radio
        self.rx = bytearray()
        self.timeout = 6.0

    def write(self, data):
        self.radio.serial_send(data)
        return len(data)

    def read(self, n):
        start = self.radio.ticks
        while len(self.rx) < n and (self.radio.ticks - start) * TICK_S < self.timeout:
            self.radio.run(200_000)
            self.rx += self.radio.uart_tx
            self.radio.uart_tx.clear()
        out, self.rx = bytes(self.rx[:n]), self.rx[n:]
        return out


def load_driver(path):
    stub_chirp()
    spec = importlib.util.spec_from_file_location("f4hwn_driver", path)
    driver = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(driver)
    return driver


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("image", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--driver", type=Path, default=DRIVER)
    args = parser.parse_args()
    if not args.driver.exists():
        print(f"Skipped: Fusion's CHIRP driver is not at {args.driver}.")
        return 0
    driver = load_driver(args.driver)
    RadioError = driver.errors.RadioError
    image = args.image.read_bytes()

    radio = emu.Radio(image, str(args.elf), emu.fixture())
    radio.run(43_000_000)
    state = types.SimpleNamespace(status_fn=lambda status: None, FIRMWARE_VERSION="",
                                  upload_calibration=False)

    # Download: no prompt, the whole 0xB190-byte map, as CHIRP reads it.
    state.pipe = Pipe(radio)
    eeprom = bytearray(driver.do_download(state))
    # The driver reads whole 128-byte blocks past MEM_SIZE.
    assert len(eeprom) >= driver.MEM_SIZE, len(eeprom)
    assert state.FIRMWARE_VERSION.startswith("ClearWave"), state.FIRMWARE_VERSION
    assert eeprom[:0xA000] == radio.flash[:0xA000], "channels differ from flash"
    assert eeprom[0xB000:0xB190] == radio.flash[0x10000:0x10190], "calibration"
    assert not radio.edit_writes, "download wrote to flash"
    squelch = eeprom[0xA001]
    print(f"Download: {len(eeprom)} bytes, firmware {state.FIRMWARE_VERSION!r}, squelch {squelch}.")

    # Edit like a CHIRP user: rename channel 3, move it to 446.00625 MHz,
    # add an AM airband channel in an empty slot, change squelch and screen
    # inversion, and try to unlock all bands.
    struct.pack_into("<I", eeprom, 2 * 16, 44_600_625)
    eeprom[0x4000 + 2 * 16:0x4000 + 2 * 16 + 16] = b"PMR TEST".ljust(16, b"\0")
    empty = next(i for i in range(200) if eeprom[i * 16:i * 16 + 16] == b"\xff" * 16)
    airband = struct.pack("<I", 13_110_000) + bytes(6) + b"\x10\x00\x86\xf0\x06\xff"
    eeprom[empty * 16:empty * 16 + 16] = airband
    eeprom[0x4000 + empty * 16:0x4000 + empty * 16 + 16] = b"BRU W LOW".ljust(16, b"\0")
    eeprom[0xA001] = 8 if squelch != 8 else 5
    eeprom[0xA15D] ^= 0x10
    eeprom[0xA150] = 10
    state.get_mmap = lambda: bytes(eeprom)

    # Upload straight after the download, as CHIRP users do. No key press.
    state.pipe = Pipe(radio)
    assert driver.do_upload(state) is True
    radio.run(10_000_000)
    assert radio.restarted, "no restart after CHIRP's reset"
    assert set(radio.edit_writes) <= {0x0000, 0x4000, 0xA000, 0x14000, 0x15000}, radio.edit_writes
    assert not radio.violations, radio.violations

    after = emu.Radio(image, str(args.elf), bytearray(radio.flash))
    after.run(43_000_000)
    state.pipe = Pipe(after)
    again = bytearray(driver.do_download(state))
    assert again[2 * 16:2 * 16 + 4] == struct.pack("<I", 44_600_625)
    assert again[0x4000 + 2 * 16:0x4000 + 2 * 16 + 8] == b"PMR TEST"
    assert again[empty * 16:empty * 16 + 16] == airband, "airband channel in an empty slot"
    assert again[0xA001] == eeprom[0xA001], (again[0xA001], eeprom[0xA001])
    assert again[0xA15D] & 0x10 == eeprom[0xA15D] & 0x10, "screen inversion"
    assert again[0xA150] == 10, "Fusion byte kept as written"
    assert not after.violations
    print("Upload: channel, name, squelch and inversion applied after the restart; the F_LOCK byte is "
          "stored for Fusion but ClearWave's transmit settings stay as set on the radio.")
    # Foreign data in both journal sectors prevents a verified save.
    # A partial import must not look successful to CHIRP.
    flash = bytearray(after.flash)
    for sector in emu.JOURNAL:
        flash[sector + 0x800] = 0x42
    blocked = emu.Radio(image, str(args.elf), flash)
    blocked.run(43_000_000)
    eeprom[0xA001] = 4
    state.pipe = Pipe(blocked)
    try:
        driver.do_upload(state)
        raise AssertionError("acknowledged an unsaved settings change")
    except RadioError:
        assert blocked.flash[0xA001] == 4, "failed before settings upload"
        assert not blocked.restarted and not blocked.violations
        assert all(blocked.flash[sector + 0x800] == 0x42 for sector in emu.JOURNAL)
    print("Blocked journal prevented the final acknowledgement and restart.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
