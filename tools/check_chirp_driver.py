#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Run ClearWave's own CHIRP driver against native ClearWave in the emulator.

Loads CHIRP's real library and `tools/chirp-driver/uvk5_clearwave.py` (GPL-3.0-or-
later, loaded at run time, not part of this script) and drives the radio the
way CHIRP desktop does: download, edit memories and settings through the
driver, upload with no key press, download again after the restart. It also
checks that the driver never addresses calibration, refuses other firmware,
stops before writing when the radio would refuse a channel, and reports a
failed final save. Usage:

    tools/check_chirp_driver.py target/clearwave-native.bin \
        target/thumbv6m-none-eabi/release/clearwave-native [--save-image X.img]

`--save-image` keeps the download made after the upload as a CHIRP image,
the test image CHIRP's own driver tests need. It holds only the emulator's
synthetic channels and the edits above, no calibration and nothing from a
real radio.
"""

import argparse
import importlib.util
from pathlib import Path
import struct
import subprocess
import sys
import types

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import emulate_native as emu  # noqa: E402

DRIVER = ROOT / "tools/chirp-driver/uvk5_clearwave.py"
TICK_S = 50e-6
MASK = bytes([0x16, 0x6C, 0x14, 0xE6, 0x2E, 0x91, 0x0D, 0x40,
              0x21, 0x35, 0xD5, 0x40, 0x13, 0x03, 0xE9, 0x80])
TRANSMIT_BYTES = (0xA002, 0xA150, 0xA15F)  # time-out, F_LOCK, power and PTT


def import_chirp():
    """CHIRP may live in the system Python while this runs in a test venv."""
    try:
        import chirp  # noqa: F401
    except ImportError:
        found = subprocess.run(
            ["python3", "-c", "import chirp, os; print(os.path.dirname(os.path.dirname(chirp.__file__)))"],
            capture_output=True, text=True)
        if found.returncode != 0:
            return None
        sys.path.append(found.stdout.strip())
    from chirp import chirp_common, errors, settings
    return types.SimpleNamespace(common=chirp_common, errors=errors, settings=settings)


class Pipe:
    """A pyserial-like port into the emulated radio that records requests."""
    def __init__(self, radio):
        self.radio = radio
        self.rx = bytearray()
        self.timeout = 6.0
        self.requests = []

    def write(self, data):
        n = int.from_bytes(data[2:4], "little")
        plain = bytes(b ^ MASK[i % 16] for i, b in enumerate(data[4:4 + n]))
        opcode = int.from_bytes(plain[:2], "little")
        offset = int.from_bytes(plain[4:6], "little") if opcode in (0x051B, 0x051D) else None
        self.requests.append((opcode, offset))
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


class FakeRadio:
    """Answers a hello with any identity, as the firmware encodes replies."""
    def __init__(self, name):
        data = name.ljust(16, b"\0") + bytes(20)
        body = struct.pack("<HH", 0x0515, len(data)) + data
        plain = body + b"\xff\xff"
        self.reply = (b"\xAB\xCD" + struct.pack("<H", len(body))
                      + bytes(b ^ MASK[i % 16] for i, b in enumerate(plain)) + b"\xDC\xBA")
        self.out = b""
        self.written = []

    def write(self, data):
        self.written.append(data)
        self.out += self.reply

    def read(self, n):
        out, self.out = self.out[:n], self.out[n:]
        return out


def load_driver(path):
    spec = importlib.util.spec_from_file_location("uvk5_clearwave", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def boot(image, elf, flash):
    radio = emu.Radio(image, elf, flash)
    radio.run(43_000_000)
    return radio


def connect(cls, radio):
    pipe = Pipe(radio)
    r = cls(pipe)
    r.status_fn = lambda status: None
    return r, pipe


def settings_map(r):
    out = {}
    for group in r.get_settings():
        for element in group:
            out[element.get_name()] = element
    return out


def set_setting(r, values):
    groups = r.get_settings()
    for group in groups:
        for element in group:
            if element.get_name() in values:
                element.value = values[element.get_name()]
    r.set_settings(groups)


def logical(flash, start, end):
    """The radio's logical map for bank 0, holes reading as erased."""
    out = bytearray(b"\xff" * (end - start))
    for lo, hi in ((0, 0x886E), (0x9000, 0x90E9), (0xA000, 0xA178)):
        a, b = max(lo, start), min(hi, end)
        if a < b:
            out[a - start:b - start] = flash[a:b]
    return bytes(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("image", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--driver", type=Path, default=DRIVER)
    parser.add_argument("--save-image", type=Path)
    args = parser.parse_args()
    chirp = import_chirp()
    if chirp is None:
        print("Skipped: CHIRP is not installed.")
        return 0
    driver = load_driver(args.driver)
    cls = driver.ClearWaveUVK5V3Radio
    RadioError = chirp.errors.RadioError
    image = args.image.read_bytes()
    elf = str(args.elf)

    # Other firmware and stock layout are refused before anything else.
    for name, words in ((b"F4HWN v7.0.0", "not ClearWave"), (b"ClearWave s1", "welcome setup"),
                        (b"ClearWave n2", "not ClearWave")):
        fake = FakeRadio(name)
        r = cls(fake)
        r.status_fn = lambda status: None
        for action in (r.sync_in, r.sync_out):
            try:
                action()
                raise AssertionError(f"accepted {name!r}")
            except RadioError as error:
                assert words in str(error), error
        assert all(int.from_bytes(bytes(b ^ m for b, m in zip(w[4:6], MASK[:2])), "little") == 0x0514
                   for w in fake.written), "sent more than a hello to other firmware"
    print("Refused Fusion, stock-layout and unknown map identities after the hello alone.")

    # Download.
    radio = boot(image, elf, emu.fixture())
    r, pipe = connect(cls, radio)
    r.sync_in()
    data = r.get_mmap().get_packed()
    assert r.FIRMWARE_VERSION == "ClearWave n1", r.FIRMWARE_VERSION
    assert len(data) == driver.MEM_SIZE == 0xA178
    assert data[:0xA000] == logical(radio.flash, 0, 0xA000), "channels differ from flash"
    assert not radio.edit_writes, "download wrote to flash"
    assert all(off is None or off < 0xA178 for _, off in pipe.requests), "read outside the map"
    features = r.get_features()
    used = [n for n in range(1, 1025) if not r.get_memory(n).empty]
    assert used == [13, 21, 44, 62], used
    ridge = r.get_memory(13)
    assert (ridge.name, ridge.freq, ridge.mode, ridge.tuning_step) == ("RIDGE", 145_525_000, "FM", 12.5), ridge
    names = set(settings_map(r))
    for hidden in ("flock", "f_lock", "tot", "power", "set_pwr", "ptt", "upload_calibration"):
        assert not any(hidden in name for name in names), f"transmit setting shown: {hidden}"
    print(f"Download: {len(data)} bytes from {r.FIRMWARE_VERSION}, {len(used)} channels, "
          f"{len(names)} settings, no transmit settings, no calibration read.")

    # Edit like a CHIRP user.
    before = bytes(data)
    mem = r.get_memory(13)
    mem.freq, mem.name, mem.mode = 446_006_250, "PMR TEST", "NFM"
    mem.tmode, mem.rtone = "Tone", 88.5
    mem.power = features.valid_power_levels[0]
    r.set_memory(mem)
    air = chirp.common.Memory(1)
    air.freq, air.name, air.mode, air.tuning_step = 131_100_000, "BRU W LOW", "AM", 25.0
    r.set_memory(air)
    dcs = chirp.common.Memory(2)
    dcs.freq, dcs.name, dcs.duplex, dcs.offset = 438_500_000, "REPEATER", "-", 7_600_000
    dcs.tmode, dcs.cross_mode, dcs.dtcs, dcs.rx_dtcs, dcs.dtcs_polarity = "Cross", "DTCS->DTCS", 23, 754, "NR"
    dcs.skip = "S"
    r.set_memory(dcs)
    r.set_memory(chirp.common.Memory(62, empty=True))
    # Fixture channels 21 and 44 are unlocked: a rename keeps that, a move does not.
    assert not before[20 * 16 + 12] & 0x40 and not before[43 * 16 + 12] & 0x40
    kept = r.get_memory(21)
    kept.name = "LOOKOUT 2"
    r.set_memory(kept)
    moved = r.get_memory(44)
    moved.freq = 145_550_000
    r.set_memory(moved)
    for n in (1, 2, 13):
        assert not r.validate_memory(r.get_memory(n)), n
    assert r.get_memory(1).extra["tx_lock"].value, "airband channel without TX lock"
    squelch = int(settings_map(r)["squelch"].value)
    invert = bool(settings_map(r)["invert"].value)
    set_setting(r, {"squelch": 8 if squelch != 8 else 5, "invert": not invert, "list_name_2": "AIR",
                    "backlight": "1 min", "battery_save": "Max (1:4)"})
    edited = r.get_mmap().get_packed()
    for at in TRANSMIT_BYTES:
        assert edited[at] == before[at], f"driver changed transmit byte {at:#x}"

    # Upload straight after the download. No key press.
    radio2 = radio
    r.set_pipe(Pipe(radio2))
    r.sync_out()
    writes = [off for op, off in r.pipe.requests if op == 0x051D]
    assert writes == list(range(0, 0xA178, 128)), "writes not in order up to 0xA178"
    assert all(off is None or off < 0xA178 for _, off in r.pipe.requests), "addressed calibration"
    assert r.pipe.requests[-1] == (0x05DD, None), "no reset after the upload"
    radio2.run(10_000_000)
    assert radio2.restarted, "no restart after the reset"
    assert set(radio2.edit_writes) <= {0x0000, 0x4000, 0x8000, 0xA000, 0x14000, 0x15000}, radio2.edit_writes
    assert not radio2.violations, radio2.violations
    assert radio2.flash[0x10000:0x10200] == emu.fixture()[0x10000:0x10200], "calibration changed"

    after = boot(image, elf, bytearray(radio2.flash))
    r2, _ = connect(cls, after)
    r2.sync_in()
    again = r2.get_mmap().get_packed()
    m = r2.get_memory(13)
    assert (m.freq, m.name, m.mode, m.tmode, m.rtone, str(m.power)) == (
        446_006_250, "PMR TEST", "NFM", "Tone", 88.5, "20 mW"), m
    a = r2.get_memory(1)
    assert (a.freq, a.name, a.mode, a.tuning_step) == (131_100_000, "BRU W LOW", "AM", 25.0), a
    assert again[12] & 0x40, "airband TX lock not stored"
    assert r2.get_memory(21).name == "LOOKOUT 2" and not again[20 * 16 + 12] & 0x40, "rename locked"
    assert again[43 * 16 + 12] & 0x40, "moved channel left unlocked"
    d = r2.get_memory(2)
    assert (d.duplex, d.offset, d.tmode, d.cross_mode, d.dtcs, d.rx_dtcs, d.dtcs_polarity, d.skip) == (
        "-", 7_600_000, "Cross", "DTCS->DTCS", 23, 754, "NR", "S"), d
    assert r2.get_memory(62).empty
    s = settings_map(r2)
    assert int(s["squelch"].value) == (8 if squelch != 8 else 5)
    assert bool(s["invert"].value) == (not invert)
    assert str(s["list_name_2"].value) == "AIR"
    assert str(s["backlight"].value) == "1 min" and str(s["battery_save"].value) == "Max (1:4)"
    for at in TRANSMIT_BYTES:
        assert again[at] == before[at], f"transmit byte {at:#x} changed"
    assert not after.violations
    if args.save_image:
        r2.save_mmap(str(args.save_image))
        print(f"Saved the test image {args.save_image}")
    print("Upload: no key press; channels (airband TX-locked, moved channel locked, renamed one left "
          "unlocked, cross DCS, skip, delete), squelch, "
          "inversion, backlight, saver and a list name applied after the restart; transmit bytes "
          "and calibration unchanged.")

    # An image that would clear a channel's TX lock stops before any write.
    after.edit_writes.clear()
    bad = bytearray(again)
    bad[12] &= ~0x40
    from chirp import memmap
    r2._mmap = memmap.MemoryMapBytes(bytes(bad))
    r2.process_mmap()
    r2.set_pipe(Pipe(after))
    try:
        r2.sync_out()
        raise AssertionError("uploaded an image that clears a TX lock")
    except RadioError as error:
        assert "TX lock" in str(error), error
    assert not any(op == 0x051D for op, _ in r2.pipe.requests), "wrote before refusing"
    assert not after.edit_writes and not after.restarted
    print("Preflight: an image clearing a channel's TX lock was refused before the first write.")

    # Foreign data in both journal sectors prevents a verified save: the
    # final acknowledgement never comes and CHIRP reports an error.
    flash = bytearray(after.flash)
    for sector in emu.JOURNAL:
        flash[sector + 0x800] = 0x42
    blocked = boot(image, elf, flash)
    r3, _ = connect(cls, blocked)
    r3.sync_in()
    set_setting(r3, {"squelch": 4})
    r3.set_pipe(Pipe(blocked))
    try:
        r3.sync_out()
        raise AssertionError("acknowledged an unsaved settings change")
    except RadioError:
        assert not blocked.restarted and not blocked.violations
        assert all(blocked.flash[sector + 0x800] == 0x42 for sector in emu.JOURNAL)
    print("Blocked journal: the final acknowledgement never came and the upload reported an error.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
