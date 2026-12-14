#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Boot the native ClearWave image on an emulated PY32F071 UV-K5 V3.

Models the parts the firmware touches: GPIO (with the keypad matrix and PTT),
SPI2 storage, SPI1 feeding an ST7565 controller, SysTick, the battery ADC and RCC. Runs the
exact binary that would be flashed, presses keys, and checks the LCD.

Decode the receive bus at GPIO edges, reject unexpected register writes,
and check audio gating and flash access.
"""

import argparse
from pathlib import Path
import struct
import zlib
import sys
import subprocess

from elftools.elf.elffile import ELFFile
from unicorn import UC_ARCH_ARM, UC_HOOK_MEM_READ, UC_HOOK_MEM_WRITE, UC_MODE_MCLASS, UC_MODE_THUMB, Uc
from unicorn.arm_const import UC_ARM_REG_PC, UC_ARM_REG_SP, UC_CPU_ARM_CORTEX_M0

ROOT = Path(__file__).resolve().parents[1]
APP = 0x08002800
GPIO = {0x50000000: "A", 0x50000400: "B", 0x50000800: "C", 0x50001400: "F"}
SPI2 = 0x40003800
JOURNAL = (0x16000, 0x17000)
STAGING = (0x14000, 0x15000)  # channel-edit staging data and intent
STOCK_NAMES = 0xE000  # Quansheng stock 7.x: logical 0x0F50
SETUP = 0x13000  # ClearWave's setup record
# First-start setup: the only ranges it may erase (never calibration at 0x10000).
WIPE = ((0x0, 0x10000), (0x11000, SETUP), (0x14000, 0x20000), (0xC0000, 0x1CA000))
SCB_AIRCR = 0xE000ED0C
STOCK_FACTORY = ROOT / ".reference/armel-site/uvstudio/assets/factory/K5V3_External_Flash_Factory_Reconstructed.bin"
APP_AREA = (0x102000, 0x102000 + 64 * 0x2000)  # installed-app slots
USART1 = 0x40013800
DMA_CH2 = 0x4002001C  # the only sectors native ClearWave may erase or program
SPI1 = 0x40013000
ADC1 = 0x40012400
FLASH_CTRL = 0x40022000
SYST_CVR = 0xE000E018
STACK_BOTTOM, STACK_TOP = 0x20001000, 0x20003880  # firmware/native/link.x
APP_NOTE = 0x20003FF0
# (column, row) of each key in the matrix; column 0 is the side keys.
KEYS = {"side1": (0, 0), "side2": (0, 1), "menu": (1, 0), "1": (1, 1), "4": (1, 2), "7": (1, 3),
        "up": (2, 0), "2": (2, 1), "5": (2, 2), "8": (2, 3), "down": (3, 0), "3": (3, 1),
        "6": (3, 2), "9": (3, 3), "exit": (4, 0), "*": (4, 1), "0": (4, 2), "f": (4, 3)}


def fixture():
    flash = bytearray(b"\xff" * 0x200000)
    for channel, name, frequency in [
        (12, b"RIDGE", 14552500), (20, b"LOOKOUT", 43392000),
        (43, b"RIVER", 14625000), (61, b"NORTH", 43750000),
    ]:
        struct.pack_into("<I10xBx", flash, channel * 16, frequency, 4)
        start = 0x4000 + channel * 16
        flash[start:start + len(name)] = name
        struct.pack_into("<H", flash, 0x8000 + channel * 2, 0x106)
    struct.pack_into("<I10xBx", flash, 0xC0000 + 12 * 16, 14572500, 4)
    flash[0xC4000 + 12 * 16:0xC4000 + 12 * 16 + 4] = b"HILL"
    struct.pack_into("<H", flash, 0xC8000 + 12 * 2, 0x206)
    flash[0xA157] = 0
    flash[0xA001] = 3
    flash[0xA00D] = 2
    flash[0xA0AD:0xA0AF] = bytes([4, 0])
    flash[0xA00C] = 0
    struct.pack_into("<6H", flash, 0xA010, 12, 12, 1030, 20, 20, 1030)
    # Synthetic factory rows with distinct thresholds for the two bands.
    for base, offset in ((0x10000, 0), (0x10060, 4)):
        for level in range(1, 10):
            rssi = min(127, 66 + level * 10 + offset)
            for i, b in enumerate((2 * rssi, rssi - 10, 25, 70, 90, 30)):
                flash[base + level + i * 0x10] = b
    flash[SETUP:SETUP + 16] = setup_record()  # a radio already set up
    return flash


def setup_record():
    record = b"CWSETUP1" + struct.pack("<I", 1)
    return record + struct.pack("<I", zlib.crc32(record))


def stock_fixture():
    """Quansheng stock 7.x storage: the original UV-K5 map, stock audio where
    Fusion keeps its state, the stock logo magic and no Fusion version."""
    flash = bytearray(b"\xff" * 0x200000)
    flash[0x100000:0x100008] = bytes([0, 0, 0, 0, 0x5D, 0x0E, 0, 0])
    flash[0x101000:0x101020] = b"\x12" * 32
    flash[0x11000:0x11006] = bytes([0x5A, 0x5A, 0xBC, 0x9A, 0, 4])
    for channel, name, frequency, attribute in ((0, b"RIDGE", 14552500, 0xC2), (1, b"LOOKOUT", 43392000, 0x45)):
        struct.pack_into("<I10xBx", flash, channel * 16, frequency, 4)
        flash[0xE000 + channel * 16:0xE010 + channel * 16] = name.ljust(16, b"\0")
        flash[0x2000 + channel] = attribute
    flash[0x2002] = 0x0F  # stock's empty channel
    flash[0x5000:0x5006] = bytes([0, 0, 205, 205, 0, 205])  # A on channel 0, B on 400-470 MHz
    struct.pack_into("<I12x", flash, 0x1000 + 5 * 32 + 16, 43350000)
    flash[0x4000:0x4010] = bytes([0, 4, 2, 1, 0, 0, 5, 2, 0xFF, 0, 0, 4, 0, 5, 1, 1])  # dual watch off
    flash[0x10000:0x10200] = bytes((i * 37 + 11) & 0xFF for i in range(512))
    return flash


def check_setup(args, image, flash, label):
    """The first-start setup on a radio from another firmware: welcome screen,
    EXIT writes nothing, M wipes exactly the agreed ranges and restarts into
    PMR 1; calibration and Fusion's firmware copies and assets stay intact."""
    original = bytes(flash)
    radio = Radio(image, args.elf, bytearray(flash))
    radio.run(43_000_000)
    welcome = radio.screen()
    radio.press("exit")
    home = radio.screen()
    assert home != welcome, f"{label}: no welcome screen"
    for digit in "145650":  # tune, then try to save a channel: refused
        radio.press(digit)
    radio.press("menu")
    for key in ("menu", "9", "menu", "2", "menu"):
        radio.press(key)
    radio.run(60_000_000)
    assert not radio.programs and not radio.erases, f"{label}: wrote before setup {radio.erases}"
    assert not radio.violations, radio.violations

    # Power cut in the middle of the wipe: the next start asks again.
    cut = Radio(image, args.elf, bytearray(flash), setup=True)
    cut.run(43_000_000)
    cut.press("menu")
    for _ in range(40):
        if len(cut.erases) >= 3:
            break
        cut.run(2_000_000)
    assert len(cut.erases) >= 3, f"{label}: setup did not start"
    again = Radio(image, args.elf, bytearray(cut.flash))
    again.run(43_000_000)
    assert same_outside_header(pixels(again.screen()), pixels(welcome)), f"{label}: a cut setup must ask again"

    radio = Radio(image, args.elf, bytearray(flash), setup=True)
    radio.run(43_000_000)
    radio.press("menu")
    for _ in range(400):
        if radio.restarted:
            break
        radio.run(5_000_000)
    assert radio.restarted, f"{label}: setup did not restart"
    assert not radio.violations, radio.violations
    new = radio.flash
    for start, end in ((0x10000, 0x11000), (0x20000, 0xC0000), (0x1CA000, 0x200000)):
        assert new[start:end] == original[start:end], f"{label}: {start:#x} changed"
    for start, end in WIPE:
        for sector in range(start, end, 0x1000):
            if sector in (0x0, 0x4000, 0x8000, 0xA000):
                continue
            assert new[sector:sector + 0x1000] == b"\xff" * 0x1000, f"{label}: {sector:#x} not wiped"
    assert new[SETUP:SETUP + 16] == setup_record()
    for n in range(16):
        assert struct.unpack_from("<I", new, n * 16)[0] == 44600625 + 1250 * n
    assert new[0x4000:0x4006] == b"PMR 1\0" and new[0x40F0:0x40F6] == b"PMR 16"
    assert new[0x8000:0x8002] == bytes([5, 1]) and new[0x880E:0x8812] == b"PMR\0"
    fresh = Radio(image, args.elf, bytearray(new))
    fresh.run(43_000_000)
    assert fresh.cpu.mem_read(fresh.status, 1)[0] == 0
    assert fresh.frequency == 44600625, f"{label}: not on PMR 1 after setup ({fresh.frequency})"
    assert not same_outside_header(pixels(fresh.screen()), pixels(welcome)) and not fresh.violations
    print(f"Setup from {label}: welcome screen, nothing written before M, a cut setup asks again, "
          f"wipe confined to the agreed ranges with calibration, firmware copies and assets intact, "
          f"PMR446 1-16 and a restart onto PMR 1.")
    return welcome


def check_stock(args, image):
    """ClearWave over Quansheng stock firmware before setup: stock storage is
    read in its own map, nothing is written, and the cable names it."""
    radio = Radio(image, args.elf, stock_fixture())
    radio.run(43_000_000)
    radio.press("exit")  # past the welcome screen
    assert radio.cpu.mem_read(radio.status, 1)[0] == 0, "stock storage not recognised"
    assert radio.frequency == 14552500, f"VFO A is not stock channel 0: {radio.frequency}"
    sys.path.insert(0, str(ROOT / "tools"))
    import backup_fusion as client
    def exchange(opcode, payload):
        radio.uart_tx.clear()
        radio.serial_send(client.request_frame(opcode, payload))
        radio.run(3_000_000)
        return client.parse_reply(bytes(radio.uart_tx))
    session = 0x5EED4321
    original = stock_fixture()
    reply, data = exchange(0x0514, struct.pack("<I", session))
    assert reply == 0x0515 and data[:16].split(b"\0")[0] == b"ClearWave s1", data[:16]
    for offset, size, expected in ((0x1E00, 128, original[0x10000:0x10080]),
                                   (0x0F50, 16, original[0xE000:0xE010]),
                                   (0x3000, 16, original[0x11000:0x11010])):
        reply, data = exchange(0x051B, struct.pack("<HBBI", offset, size, 0, session))
        assert reply == 0x051C and data[4:] == bytes(expected), f"stock read at {offset:#x}"
    assert not radio.programs and not radio.erases and not radio.violations
    print("Stock storage before setup: stock channel 0 on VFO A, nothing written, identity ClearWave s1 with stock's map.")
    check_setup(args, image, original, "stock")
    fusion = fixture()
    fusion[SETUP:SETUP + 16] = b"\xff" * 16  # Fusion's data, ClearWave never set up
    fusion[0x102000:0x102004] = b"FAP1"  # a Fusion app
    fusion[0x20000:0x20010] = b"slot 0 firmware!"
    fusion[0x1CA000:0x1CA010] = b"fusion assets..."
    check_setup(args, image, fusion, "Fusion")
    if STOCK_FACTORY.exists():  # the private reconstructed factory dump, when present
        factory = bytearray(STOCK_FACTORY.read_bytes())
        factory[0x10000:0x10200] = original[0x10000:0x10200]  # its calibration is a placeholder
        check_setup(args, image, factory, "the reconstructed K5 V3 factory flash")


def TX_BANDS(frequency):
    return 1800000 <= frequency < 130000000  # the radio's range; the firmware checks the band plan


class PowerCut(Exception):
    pass


class Radio:
    def __init__(self, image, elf_path, flash, battery_raw=1940, transmit=False, setup=False):
        self.cpu = Uc(UC_ARCH_ARM, UC_MODE_THUMB | UC_MODE_MCLASS)
        self.cpu.ctl_set_cpu_model(UC_CPU_ARM_CORTEX_M0)
        self.cpu.ctl_set_tcg_buffer_size(16 * 1024 * 1024)  # many radios in one process
        self.cpu.mem_map(0x08000000, 0x20000)
        self.cpu.mem_write(APP, image)
        self.cpu.mem_map(0x20000000, 0x4000)
        self.cpu.mem_write(0x20000000, b"\xcc" * 0x4000)  # stack watermark
        self.cpu.mem_map(0x40000000, 0x30000)
        self.cpu.mem_map(0x50000000, 0x2000)
        self.cpu.mem_map(0xE000E000, 0x1000)
        self.out = {port: 0 for port in GPIO.values()}
        self.flash = flash
        self.elf_path = elf_path
        self.transmit = transmit  # only the transmit build may write TX registers
        self.setup = setup  # the owner will press M on the welcome screen
        self.restarted = False
        self.keyups = []  # (frequency, PA bias word) for every completed key-up
        self.rf = {}
        self.trace = []
        self.signals = {}
        self.tones = {}  # frequency -> raw registers 0x68, 0x69, 0x6A
        self.selected = self.clock = False
        self.bits = self.word = 0
        self.command = bytearray()
        self.spi_rx = bytearray()
        self.busy_polls = 0
        self.ignore_once = None  # opcode of a silently dropped flash operation
        self.reads = set()
        self.write_enabled = False
        self.erases = []
        self.removable = set()
        self.programs = []
        self.edit_writes = []  # sectors touched by channel edits
        self.setup_writes = []  # sectors the first-start setup erased or programmed
        self.af_samples = []
        self.af_index = 0
        self.interference = {}  # frequency -> (noise, glitch), independent of RSSI
        self.rf_irq = 0  # the chip's pending events (register 0x02)
        self.sql = False  # the chip's squelch: a carrier is present
        self.fm_signals = {}
        self.fm_stc = True
        self.fm_reads = 0
        self.i2c = {"scl": 1, "sda": 1, "bits": [], "bytes": None}
        self.fm_writes = []  # (register, value) written to the BK1080
        self.cut_after = None  # bytes to program before a simulated power cut
        self.uart_tx = bytearray()  # bytes the radio sent on USART1
        self.ticks = 0  # SysTick polls, 50 us of emulated time each
        self.dma_count = 256  # DMA1 channel 2 CNDTR: bytes left before the ring wraps
        self.powered = True
        self.key = None
        self.ptt = False
        self.cvr = 0xFFFFFF
        self.battery_raw = battery_raw
        self.lcd = [[0] * 132 for _ in range(8)]
        self.page = self.column = 0
        self.lcd_on = False
        self.lcd_commands = []
        self.lcd_bytes = 0
        self.rssi_reads = 0
        self.acquiring = {}
        self.frame_ticks = []
        self.frames = []  # every complete screen, captured when chip select is released
        self.data_since_release = 0
        self.violations = []
        self.backlight_history = []
        with open(elf_path, "rb") as f:
            symbols = ELFFile(f).get_section_by_name(".symtab")
            self.status = symbols.get_symbol_by_name("CW_STORAGE_STATUS")[0]["st_value"]
            self.frame_address = symbols.get_symbol_by_name("CW_FRAME")[0]["st_value"]
        self.cpu.hook_add(UC_HOOK_MEM_WRITE, self.on_write, begin=0x40000000, end=0x5000FFFF)
        self.cpu.hook_add(UC_HOOK_MEM_WRITE, self.on_reset, begin=SCB_AIRCR, end=SCB_AIRCR + 3)
        self.cpu.hook_add(UC_HOOK_MEM_READ, self.on_read, begin=0x40000000, end=0x5000FFFF)
        self.cpu.hook_add(UC_HOOK_MEM_READ, self.on_systick, begin=SYST_CVR, end=SYST_CVR + 3)
        self.image = image
        sp, reset = struct.unpack_from("<II", image)
        self.cpu.reg_write(UC_ARM_REG_SP, sp)
        self.pc = reset

    def warm_reset(self):
        """Continue after a system reset request: RAM keeps its content (the
        app-mode note lives there), the stack watermark is laid again below it."""
        assert self.restarted, "no reset was requested"
        self.restarted = False
        self.cpu.mem_write(0x20000000, b"\xcc" * (APP_NOTE - 0x20000000))
        sp, reset = struct.unpack_from("<II", self.image)
        self.cpu.reg_write(UC_ARM_REG_SP, sp)
        self.pc = reset

    # ---- peripherals ----
    def on_systick(self, uc, access, address, size, value, data):
        self.cvr = (self.cvr - 2400) & 0xFFFFFF  # 50 us per poll
        self.ticks += 1
        uc.mem_write(SYST_CVR, struct.pack("<I", self.cvr))

    def on_reset(self, uc, access, address, size, value, data):
        if value == 0x05FA0004:
            self.restarted = True
            uc.emu_stop()

    def serial_send(self, data):
        """Deliver host bytes the way DMA1 channel 2 fills the firmware's ring."""
        ring = struct.unpack("<I", self.cpu.mem_read(DMA_CH2 + 0x0C, 4))[0]
        assert 0x20000000 <= ring < 0x20004000, "serial ring not configured"
        for byte in data:
            self.cpu.mem_write(ring + 256 - self.dma_count, bytes([byte]))
            self.dma_count = self.dma_count - 1 or 256

    def on_write(self, uc, access, address, size, value, data):
        if address == DMA_CH2 + 0x04:
            self.dma_count = value
        elif address == USART1 + 0x04:
            assert not self.transmitting and not self.rf.get(0x33, 0) & 0x20, "serial reply with PA enabled"
            self.uart_tx.append(value & 0xFF)
        if FLASH_CTRL <= address < FLASH_CTRL + 0x400:
            self.violations.append(f"flash controller write at {address:#x}")
        base = address & ~0x3FF
        if base in GPIO:
            port = GPIO[base]
            offset = address - base
            if offset == 0x18:  # BSRR
                if port == "B" and value & (1 << 2) and not self.out["B"] & (1 << 2) and self.data_since_release:
                    self.frame_ticks.append(self.ticks)
                    self.frames.append(self.screen())
                    self.data_since_release = 0
                self.out[port] = (self.out[port] | (value & 0xFFFF)) & ~(value >> 16)
            elif offset == 0x28:  # BRR
                self.out[port] &= ~value
            elif offset == 0x14:  # ODR
                self.out[port] = value
            if port == "F":
                self.check_i2c()
            if self.out["A"] & 8:
                if self.command:
                    self.finish_flash_command()
                self.command.clear()
            self.check_pins()
        elif address == SPI2 + 0x0C:
            if size != 1 or self.out["A"] & 8:
                raise RuntimeError("invalid SPI2 transfer")
            if not self.command and value not in (0x03, 0x9F, 0x05, 0x06, 0x20, 0x02):
                raise RuntimeError(f"forbidden flash command {value:#x}")
            self.command.append(value)
            n = len(self.command)
            reply = 0xff
            if self.flash is not None:
                if self.command[0] == 0x9F:
                    if 2 <= n <= 4:
                        reply = (0x85, 0x60, 0x15)[n - 2]
                elif self.command[0] == 0x05:
                    reply = int(self.busy_polls > 0) | (int(self.write_enabled) << 1)
                elif self.command[0] in (0x06, 0x20, 0x02):
                    pass
                elif n > 4:
                    offset = int.from_bytes(self.command[1:4], "big") + n - 5
                    self.reads.add(offset)
                    reply = self.flash[offset]
            self.spi_rx.append(reply)
        elif address == SPI1 + 0x0C:
            self.lcd_byte(value & 0xFF)

    def finish_flash_command(self):
        op = self.command[0]
        if op == 0x05:
            self.busy_polls = max(0, self.busy_polls - 1)
            return
        if self.busy_polls:
            self.violations.append(f"flash command {op:#x} while busy")
            return
        if op == 0x06:
            self.write_enabled = len(self.command) == 1 and self.ignore_once != op
            if self.ignore_once == op:
                self.ignore_once = None
            return
        if op not in (0x20, 0x02):
            return
        if self.flash is None or len(self.command) < 4:
            raise RuntimeError("short flash write command")
        address = int.from_bytes(self.command[1:4], "big")
        if not self.write_enabled:
            self.violations.append(f"flash write without write enable at {address:#x}")
            return
        self.write_enabled = False
        sector = address & ~0xFFF
        if self.setup and (sector == SETUP or any(a <= sector < b for a, b in WIPE)):
            # The owner's first-start setup: wipe ranges and its starter pages.
            program = op != 0x20
            if not program or sector in (0x0, 0x4000, 0x8000, 0xA000, SETUP):
                self.setup_writes.append(sector)
                if self.ignore_once == op:
                    self.ignore_once = None
                    return
                self.operate(op, address)
                return
        if sector == 0x11000 and getattr(self, "allow_art", False):
            assert (op == 0x20 and address == sector) or (op == 2 and address + len(self.command) - 4 <= 0x11410)
            self.operate(op, address)
            return
        banks = (0,) + tuple(0xC0000 + 0x10000 * i for i in range(4))
        # Stock storage keeps its channel names at 0x00E000.
        channel_area = any(b <= sector < b + 0xB000 for b in banks) or sector == STOCK_NAMES
        app_area = APP_AREA[0] <= sector < APP_AREA[1]
        # A Fusion app is never written; only the slot a test approved for
        # removal on the keypad may be erased.
        if (app_area and self.flash[sector & ~0x1FFF:(sector & ~0x1FFF) + 4] == b"FAP1"
                and not (op == 0x20 and sector & ~0x1FFF in self.removable)):
            self.violations.append(f"flash write over a Fusion app at {address:#x}")
            return
        if sector not in JOURNAL + STAGING and not channel_area and not app_area:
            self.violations.append(f"flash write outside the journal, staging and channel areas at {address:#x}")
            return
        if channel_area or sector in STAGING:
            self.edit_writes.append(sector)
        if self.ignore_once == op:
            self.ignore_once = None
            return
        self.operate(op, address)

    def operate(self, op, address):
        """Carry out an erase or page program the guard accepted."""
        self.busy_polls = 2
        if op == 0x20:
            if address & 0xFFF or len(self.command) != 4:
                self.violations.append(f"misaligned sector erase at {address:#x}")
                return
            self.flash[address:address + 0x1000] = b"\xff" * 0x1000
            self.erases.append(address)
            return
        data = self.command[4:]
        if (address & 0xFF) + len(data) > 0x100:
            self.violations.append(f"page program wraps at {address:#x}")
            return
        if self.cut_after is not None:
            data = data[:self.cut_after]
            self.cut_after = None
            self.powered = False
        for i, byte in enumerate(data):
            self.flash[address + i] &= byte
        self.programs.append(address)
        if not self.powered:
            raise PowerCut()

    @property
    def frequency(self):
        return self.rf.get(0x38, 0) | (self.rf.get(0x39, 0) << 16)

    @property
    def fm_on(self):
        """The BK1080 is powered: initialised and not since powered down."""
        power = [v for r, v in self.fm_writes if r == 2]
        return bool(power) and power[-1] != 0x0241

    def check_i2c(self):
        """Decode the bit-banged BK1080 bus on PF5 (clock) and PF6 (data)."""
        scl, sda = (self.out["F"] >> 5) & 1, (self.out["F"] >> 6) & 1
        bus = self.i2c
        if scl and bus["scl"] and sda != bus["sda"]:
            if not sda:  # start
                bus["bits"], bus["bytes"] = [], []
            elif bus["bytes"] is not None:  # stop
                frame = bus["bytes"]
                if len(frame) == 4 and frame[0] == 0x80 and not frame[1] & 1:
                    self.fm_writes.append((frame[1] >> 1, frame[2] << 8 | frame[3]))
                bus["bytes"] = None
        elif scl and not bus["scl"] and bus["bytes"] is not None:
            bus["bits"].append(sda)
            if len(bus["bits"]) == 9:  # eight data bits and the acknowledge
                bus["bytes"].append(int("".join(map(str, bus["bits"][:8])), 2))
                bus["bits"] = []
        bus["scl"], bus["sda"] = scl, sda

    @property
    def transmitting(self):
        return bool(self.rf.get(0x33, 0) & 0x20 and self.rf.get(0x36, 0) & 0x80)

    @property
    def speaker(self):
        return bool(self.out["A"] & 256)

    def check_pins(self):
        selected = not self.out["F"] & 512 and self.out_mode("F", 9)
        clock = bool(self.out["B"] & 256)
        if selected and not self.selected:
            self.bits = self.word = 0
        if selected and clock and not self.clock:
            self.word = self.word * 2 + ((self.out["B"] >> 9) & 1)
            self.bits += 1
        if self.selected and not selected:
            assert self.bits == 24, "incomplete RF transaction"
            reg, value = self.word >> 16, self.word & 0xffff
            if reg < 128:
                allowed = {
                    0: (0x8000, 0), 0x10: (0x0318,), 0x11: (0x033a,), 0x12: (0x03db,),
                    0x13: (0x03df,), 0x14: (0x0210,), 0x2a: (0x7434, 0x7400),
                    0x28: (0x0a40, 0x0b40), 0x29: (0xaa00,), 0x2b: (0, 0x0300, 0x0500, 0x0700), 0x2c: (0x1822,),
                    0x2f: (0x9890, 0x9990), 0x53: (0x2028,), 0x77: (0x88ef,), 0x7e: (0x303e,),
                    0x30: (0, 0xbff1), 0x31: (0, 1), 0x33: (0x9000, 0x9044, 0x9048, 0x9046, 0x904a),
                    0x37: (0x9d1f, 0x9f1f, 0x1d00), 0x38: range(65536), 0x39: range(1984),
                    0x3d: (0, 0x2aab), 0x42: (0x6f5c, 0x6b5a), 0x43: (0x3028, 0x4048, 0x2058, 0x7e2c),
                    0x47: (0x6042, 0x6142, 0x6542, 0x6742, 0x6942), 0x48: tuple(0x3008 | g << 4 for g in range(64)), 0x49: (0x2ab2,),
                    0x54: (0x9009, 0x8546, 0x8566, 0x8846), 0x55: (0x31a9, 0x3200, 0x33a9, 0x3600, 0x3af0, 0x3d00, 0x38c0), 0x73: (0x4681, 0x4691), 0x7b: (0x73dc,),
                    # Sub-audio detection only: CTCSS mode, 55 Hz reference, tail detect.
                    0x51: (0x9040,), 0x07: (0x0470, 0x21ce, 0x61ce),
                    # The chip's own squelch: calibrated thresholds, found/lost events.
                    0x4d: range(0xa000, 0xa100), 0x4e: range(0x6f00, 0x7000), 0x4f: range(32768),
                    0x70: (0,), 0x78: range(65536), 0x3f: (0x0c,), 0x02: (0,),
                    # The rest of Fusion's BK4829 init: deviation, RF setup, band
                    # threshold, microphone AGC and DTMF coefficients. None keys up.
                    0x40: (0x3516,), 0x1c: (0x07c0,), 0x1d: (0xe555,), 0x1e: (0x4c58,),
                    0x1f: (0xc65a,), 0x3e: (0x94c6,), 0x19: (0x1041,), 0x4a: (0x5430,),
                    0x46: (0x600a,),
                    0x09: tuple(i << 12 | c for i, c in enumerate(
                        (111, 107, 103, 98, 80, 71, 58, 44, 65, 55, 37, 23, 228, 203, 181, 159))),
                }
                allowed[0x2a] = allowed[0x2a] + (0x6600,)
                # An app's local beep (API level 3, Fusion BK4819_PlayTone):
                # tone generator, AF DAC and transmit DSP only. The PLL and PA
                # stay off, so nothing radiates; the checks below still hold.
                for r, extra in {0x50: (0xbb20, 0x3b20), 0x47: (0x6340,), 0x70: (0xbc00,),
                                 0x30: (0x0302,), 0x71: range(65536)}.items():
                    if reg == r and value in extra:
                        allowed[r] = allowed.get(r, ()) + tuple(extra) if not isinstance(extra, range) else extra
                if self.transmit:
                    # Transmit sequence values, ClearWave transmit build only.
                    for r, extra in {0x7d: (0xe960,), 0x51: (0, 0xa033), 0x50: (0x3b18, 0xbb18),
                                     0x07: range(0x2000), 0x08: range(65536),
                                     0x70: (0xc200, 0xa000, 0xc300, 0xc3c3), 0x71: range(65536),
                                     0x72: range(65536), 0x3f: (0x3c,),
                                     0x31: (4, 5), 0x46: (0xa064,), 0x79: (0x1832,), 0x7a: (0x289a,),
                                     0x52: (0x028f,), 0x30: (0xc1fe, 0xc3fa), 0x36: range(65536),
                                     0x33: (0x9004, 0x9008, 0x9025, 0x9029)}.items():
                        if reg == r and value in extra:
                            allowed[r] = extra
                assert value in allowed.get(reg, ()), f"unexpected RF write {reg:#x} = {value:#x}"
                pa_on = bool(self.rf.get(0x33, 0) & 0x20)
                if reg == 0x33 and value & 0x20:
                    assert self.rf.get(0x30) == 0xc1fe, "PA enabled before the transmit link"
                    assert not self.rf.get(0x36, 0), "PA enabled with bias already applied"
                    assert TX_BANDS(self.frequency), f"PA enabled at {self.frequency}"
                if reg == 0x33 and pa_on and not value & 0x20:
                    assert not self.rf.get(0x36, 0), "PA disabled before its bias"
                if reg == 0x36 and value:
                    assert pa_on and value & 0x80, "bias without PA enable"
                    self.keyups.append((self.frequency, value))
                if reg == 0x30:
                    assert not (pa_on and value not in (0xc1fe, 0xc3fa)), "link changed while the PA is on"
                if reg in (0x38, 0x39):
                    assert not pa_on, "retuned while transmitting"
                self.rf[reg] = value
                self.trace.append((reg, value))
                if reg == 0x30 and value == 0:
                    self.sql = False  # a retune or transmit starts the squelch closed
                if reg == 0x30 and value == 0xbff1:
                    assert self.trace[-3:] == [(0x37, 0x9f1f), (0x30, 0), (0x30, 0xbff1)]
                    assert self.rf[0x48] & 0xF00F == 0x3008 and self.rf[0x7e] == 0x303e
                    assert self.rf[0x33] == (0x9044 if self.frequency < 28000000 else 0x9048)
                    assert 1800000 <= self.frequency <= 130000000
        self.selected, self.clock = selected, clock
        if self.speaker and not self.fm_on:
            assert self.rf.get(0x30) == 0xbff1 and self.rf.get(0x47) in (0x6142, 0x6542)
        self.backlight_history.append(bool(self.out["F"] & (1 << 8)))

    def out_mode(self, port, pin):
        base = {v: k for k, v in GPIO.items()}[port]
        moder = struct.unpack("<I", self.cpu.mem_read(base, 4))[0]
        return (moder >> (pin * 2)) & 3 == 1

    def on_read(self, uc, access, address, size, value, data):
        if address == DMA_CH2 + 0x04:
            uc.mem_write(address, struct.pack("<I", self.dma_count))
            return
        if address == USART1:  # status: transmit empty and complete
            uc.mem_write(address, struct.pack("<I", 0xC0))
            return
        base = address & ~0x3FF
        if base == 0x50000400 and address - base == 0x10:  # GPIOB IDR
            uc.mem_write(address, struct.pack("<I", self.gpiob_idr()))
        elif address == 0x50001410:  # GPIOF IDR, BK1080 driving PF6
            frame = self.i2c["bytes"]
            assert not self.out_mode("F", 6) and self.i2c["scl"]
            assert len(frame) in (2, 3) and frame[0] == 0x80 and frame[1] in (15, 21)
            channel = dict(self.fm_writes)[3] & 0x3ff
            band = (dict(self.fm_writes)[5] >> 6) & 3
            quality, signal = self.fm_signals.get(channel + (875, 760, 760, 640)[band], (0, 0))
            if frame[1] == 21 and len(frame) == 2 and len(self.i2c["bits"]) == 1:
                self.fm_reads += 1
            if self.fm_stc and dict(self.fm_writes)[3] & 0x8000:
                signal |= 0x4000  # STC stays set until TUNE clears
            word = quality if frame[1] == 15 else signal
            shift = 16 - 8 * (len(frame) - 2) - len(self.i2c["bits"])
            uc.mem_write(address, struct.pack("<I", ((word >> shift) & 1) << 6))
        elif address == SPI2 + 0x0C:
            uc.mem_write(address, bytes([self.spi_rx.pop(0)]))
        elif address == SPI2 + 0x08:
            uc.mem_write(address, struct.pack("<I", 2 | bool(self.spi_rx)))  # TXE, RXNE
        elif address == SPI1 + 0x08:
            uc.mem_write(address, struct.pack("<I", 0x3))  # TXE | RXNE
        elif address == ADC1 + 0x08:  # CR2: calibration completes at once
            cr2 = struct.unpack("<I", uc.mem_read(address, 4))[0]
            uc.mem_write(address, struct.pack("<I", cr2 & ~0x4))
        elif address == ADC1 + 0x00:
            uc.mem_write(address, struct.pack("<I", 0x2))  # EOC
        elif address == ADC1 + 0x50:
            selected = int.from_bytes(uc.mem_read(ADC1 + 0x38, 4), "little")
            value = self.battery_raw
            if selected == 4:
                value = self.af_samples[self.af_index % len(self.af_samples)] if self.af_samples else 2048
                self.af_index += 1
            uc.mem_write(address, struct.pack("<I", value))

    def update_squelch(self):
        """Synthetic comparators driven by the programmed registers. No
        analogue settling or delay model. Only transitions raise events."""
        level = self.signals.get(self.frequency, 60)
        noise, glitch = self.interference.get(self.frequency, (0, 0))
        if self.sql:
            rssi_min = self.rf[0x78] & 255
            noise_max = self.rf[0x4f] >> 8
            glitch_max = self.rf[0x4d] & 255
        else:
            rssi_min = self.rf.get(0x78, 0xffff) >> 8
            noise_max = self.rf.get(0x4f, 0) & 127
            glitch_max = self.rf.get(0x4e, 0) & 255
        want = (self.rf.get(0x30) == 0xbff1 and level >= rssi_min
                and noise <= noise_max and glitch <= glitch_max)
        if want != self.sql:
            self.sql = want
            bit = 0x04 if want else 0x08
            if self.rf.get(0x3f, 0) & bit:
                self.rf_irq |= bit

    def gpiob_idr(self):
        if self.selected and 8 <= self.bits < 24:
            assert not self.out_mode("B", 9)
            command = self.word >> (self.bits - 8)
            # The last six are written registers the cable status report reads back.
            assert command in (0x82, 0x8c, 0xb1, 0xbf, 0xf3, 0xe3, 0xe5, 0xe7, 0xe8, 0xe9, 0xea,
                               0xb0, 0xb3, 0xb7, 0xc3, 0xc7)
            if command == 0x8c:
                self.update_squelch()
                value = int(bool(self.rf_irq))
            elif command == 0x82:
                value = self.rf_irq
                if self.bits == 23:
                    self.rf_irq = 0
            elif command in (0xe3, 0xe5):
                noise, glitch = self.interference.get(self.frequency, (0, 0))
                value = glitch if command == 0xe3 else noise
            elif command == 0xe7:
                if self.bits == 8:
                    self.rssi_reads += 1
                    if self.frequency in self.signals and not self.speaker:
                        f = self.frequency
                        self.acquiring[f] = self.acquiring.get(f, 0) + 1
                value = self.signals.get(self.frequency, 60)
            elif command in (0xe8, 0xe9, 0xea):
                # Detector registers: bit 15 set means nothing found.
                value = self.tones.get(self.frequency, (0x8000, 0x8000, 0))[command - 0xe8]
            else:
                value = self.rf.get(command & 127, 0)
            return ((value >> (23 - self.bits)) & 1) << 9
        rows = 0xF000 | (1 << 10)
        if self.ptt:
            rows &= ~(1 << 10)
        if self.key:
            column, row = KEYS[self.key]
            driven = column == 0 or not self.out["B"] & (1 << (6 - (column - 1)))
            # Column 0 keys read low only when no column is driven low.
            if column == 0:
                driven = (self.out["B"] >> 3) & 0xF == 0xF
            if driven:
                rows &= ~(1 << (15 - row))
        return rows | (self.out["B"] & 0x0FFF & ~(1 << 10))

    def lcd_byte(self, byte):
        if self.out["B"] & (1 << 2):
            return  # chip select released
        self.lcd_bytes += 1
        if not self.out["A"] & (1 << 6):  # command
            self.lcd_commands.append(byte)
            if 0xB0 <= byte <= 0xB7:
                self.page = byte & 7
            elif 0x10 <= byte <= 0x1F:
                self.column = (self.column & 0x0F) | ((byte & 0x0F) << 4)
            elif byte <= 0x0F:
                self.column = (self.column & 0xF0) | byte
            elif byte in (0xAE, 0xAF):
                self.lcd_on = byte == 0xAF
        else:
            if self.column < 132:
                self.lcd[self.page][self.column] = byte
            self.column += 1
            self.data_since_release += 1

    # ---- control ----
    def run(self, instructions):
        self.cpu.emu_start(self.pc | 1, 0, count=instructions)
        self.pc = self.cpu.reg_read(UC_ARM_REG_PC)

    def press(self, key, hold=1_800_000, after=2_000_000):
        self.key = key
        self.run(hold)
        self.key = None
        self.run(after)
        # A poll can land mid-transfer. Allow up to three million
        # instructions for the physical LCD to catch up with the framebuffer.
        for _ in range(60):
            if self.screen() == self.frame():
                break
            self.run(50_000)
        assert self.screen() == self.frame(), f"LCD did not settle after {key}"

    def cpu_symbol(self, name):
        with open(self.elf_path, "rb") as f:
            return ELFFile(f).get_section_by_name(".symtab").get_symbol_by_name(name)[0]["st_value"]

    def screen(self):
        """The visible 128×64 pixels as ST7565 pages (columns 4..131)."""
        return bytes(b for page in self.lcd for b in page[4:132])

    def frame(self):
        return bytes(self.cpu.mem_read(self.frame_address, 1024))

    def stack_used(self, low=STACK_BOTTOM):
        """Deepest stack use: the lowest written word between `low` (above the
        app window, or above a big app's RAM image) and the stack top."""
        ram = bytes(self.cpu.mem_read(0x20000000, 0x4000))
        for index in range(low - 0x20000000, STACK_TOP - 0x20000000, 4):
            if ram[index:index + 4] != b"\xcc" * 4:
                return STACK_TOP - 0x20000000 - index
        return 0


def pixels(pages):
    return [[bool(pages[(y >> 3) * 128 + x] & (1 << (y & 7))) for x in range(128)] for y in range(64)]


def snapshot(name):
    pbm = (ROOT / "firmware/ui/tests/snapshots" / f"{name}.pbm").read_bytes()[10:]
    return [[bool(pbm[y * 16 + x // 8] & (0x80 >> (x % 8))) for x in range(128)] for y in range(64)]


def same_outside_header(actual, expected):
    """Compare everything except the battery and signal marks in the header."""
    return all(actual[y][x] == expected[y][x]
               for y in range(64) for x in range(128) if not (y < 9 and x >= 100))


def lab_frame(op, payload):
    import binascii
    body = struct.pack("<HH", op, len(payload)) + payload
    body += struct.pack("<H", binascii.crc_hqx(body, 0))
    mask = bytes.fromhex("166c14e62e910d402135d5401303e980")
    packet = bytes(b ^ mask[i % 16] for i, b in enumerate(body))
    return b"\xab\xcd" + struct.pack("<H", len(body) - 2) + packet + b"\xdc\xba"


def lab_replies(stream):
    """(opcode, payload) for every framed reply in the radio's output."""
    mask = bytes.fromhex("166c14e62e910d402135d5401303e980")
    out = []
    while True:
        at = stream.find(b"\xab\xcd")
        if at < 0 or len(stream) < at + 4:
            return out
        size = int.from_bytes(stream[at + 2:at + 4], "little")
        body = bytes(b ^ mask[i % 16] for i, b in enumerate(stream[at + 4:at + 6 + size]))
        out.append((int.from_bytes(body[:2], "little"), body[4:size]))
        stream = stream[at + 8 + size:]


def check_installed_apps(args, image, shots, idle):
    """Install the Signal Meter over the cable, approve it on the keypad, run it."""
    package = (ROOT / "target/app-candidates/signal-meter.cwa").read_bytes()
    header, stream = package[:64], package[64:]
    flash = fixture()
    fusion = bytes(b"FAP1" + bytes(range(60)))
    flash[0x102000:0x102040] = fusion          # slot 0: a Fusion app, protected
    flash[0x104000:0x104010] = b"\x00" * 16    # slot 1: unrecognised data
    radio = Radio(image, args.elf, flash)
    radio.run(43_000_000)

    def send(op, payload=b"", wait=3_000_000):
        radio.uart_tx.clear()
        radio.serial_send(lab_frame(op, payload))
        radio.run(wait)
        return lab_replies(bytes(radio.uart_tx))

    assert send(0x7c13, b"\0") == [(0x7c94, bytes([0, 62, 0, 0]))]
    # Confirmed in Lab: the radio picks a slot and erases it at once, then
    # shows progress. Nothing is programmed before the data arrives.
    got = send(0x7c10, header, 5_000_000)
    assert got == [(0x7c90, bytes([0, 0, 0])), (0x7c91, bytes([3, 0, 0]))], got
    assert not radio.programs, "programmed before the data arrived"
    # Slot 0 holds a Fusion app; a blank slot wins over slot 1's unknown data.
    assert radio.erases == [0x106000, 0x107000], [hex(e) for e in radio.erases]
    shots["app_install"] = radio.screen()
    for offset in range(0, len(stream), 128):
        chunk = stream[offset:offset + 128]
        if offset == 128:
            radio.spi_rx.extend(b"\x00\xff")  # residual replies before the next write
            radio.busy_polls = 3
        reply = send(0x7c11, struct.pack("<HBB", offset, len(chunk), 0) + chunk, 2_000_000)
        assert reply == [(0x7c92, bytes([3]) + struct.pack("<H", offset + len(chunk)))], reply
    shots["app_receiving"] = radio.screen()
    assert flash[0x106000:0x106004] == b"\xff" * 4, "header written before verification"
    assert send(0x7c12, b"", 5_000_000) == [(0x7c93, bytes([7, 0, 0]))]
    assert flash[0x106000:0x106040] == header and flash[0x102000:0x102040] == fusion
    assert flash[0x104000:0x104010] == b"\x00" * 16
    code = package[64 + int.from_bytes(header[16:18], "little"):]
    assert flash[0x107000:0x107000 + len(code)] == code
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([1, 62, 0, 1]) + header[32:48])]
    shots["app_installed"] = radio.screen()
    # The result returns to the screen the radio was on; open Apps.
    radio.press("exit")
    for key in ("menu", "5"):
        radio.press(key)
    shots["apps_installed"] = radio.screen()
    runs = radio.cpu_symbol("CW_APP_RUNS")
    before = radio.frequency
    radio.signals = {before: 200}
    radio.press("menu", after=6_000_000)
    assert radio.cpu.mem_read(runs, 1)[0] == 1, "app did not start"
    assert bytes(radio.cpu.mem_read(0x20000000, len(code))) == code
    shots["signal_meter"] = radio.screen()
    radio.press("up", after=4_000_000)
    assert radio.frequency == before + 1250, (radio.frequency, before)
    radio.press("exit", after=6_000_000)
    assert radio.frequency == before, "radio not retuned after the app"
    used, free = radio.stack_used(), STACK_TOP - STACK_BOTTOM
    assert used < free - 512, f"stack {used} B of {free} B while installing and running an app"
    print(f"Installing and running an app: deepest stack {used} B of {free} B.")
    assert not radio.violations, radio.violations
    # A damaged code sector refuses to run.
    flash[0x107010] ^= 0xFF
    radio.press("menu", after=6_000_000)
    assert radio.cpu.mem_read(runs, 1)[0] == 1, "damaged app ran"
    # The 65th title is refused before review, but an update is still offered.
    import zlib
    def title(i):
        b = bytearray(header)
        b[32:48] = f"Demo {i}".encode().ljust(16, b"\0")
        struct.pack_into("<I", b, 60, zlib.crc32(b[:60]))
        return bytes(b)
    full = fixture()
    for i in range(64):
        start = 0x102000 + i * 8192
        full[start:start+64] = title(i)
    full[start+4096:start+4096+len(code)] = code
    radio = Radio(image, args.elf, full)
    radio.run(43_000_000)
    for key in ("menu", "5", "6", "4"):
        radio.press(key, after=6_000_000)
    assert radio.cpu.mem_read(runs, 1)[0] == 1, "last installed app did not launch"
    radio.press("exit", after=6_000_000)
    assert not radio.violations and set(radio.programs + radio.erases) <= set(JOURNAL), (radio.erases, radio.programs)
    radio = Radio(image, args.elf, full)
    radio.run(43_000_000)
    assert send(0x7c13, bytes([62])) == [(0x7c94, bytes([64,64,62,2])+title(62)[32:48]+title(63)[32:48])]
    assert send(0x7c10, title(64)) == [(0x7c90, bytes([5,0,0]))]
    assert not radio.erases and not radio.programs
    assert send(0x7c10, title(63)) == [(0x7c90, bytes(3)), (0x7c91, bytes([3,0,0]))]
    assert radio.erases == [0x180000, 0x181000] and not radio.programs, [hex(e) for e in radio.erases]
    radio.ignore_once = 0x02
    first = struct.pack("<HBB", 0, 128, 0) + stream[:128]
    assert send(0x7c11, first) == [(0x7c92, bytes([6, 0, 0]))]
    assert send(0x7c13, bytes([62])) == [(0x7c94, bytes([63, 64, 62, 1]) + title(62)[32:48])], "stale title after failed update"
    assert not radio.violations, radio.violations
    print("App install confirmed in Lab, Fusion slot protection, launch, tuning and CRC refusal passed.")

    # A stalled install gives up on its own, a resent block is accepted without
    # a second write, and EXIT cancels. The header is never written.
    flash = fixture()
    radio = Radio(image, args.elf, flash)
    radio.run(43_000_000)
    def wait(seconds):
        start = radio.ticks
        while (radio.ticks - start) * 50e-6 < seconds:
            radio.run(1_000_000)
    assert send(0x7c10, header, 5_000_000) == [(0x7c90, bytes(3)), (0x7c91, bytes([3, 0, 0]))]
    wait(7.5)
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([0, 64, 0, 0]))]
    assert flash[0x102000:0x102040] == b"\xff" * 64, "a stalled install left a header"
    assert send(0x7c10, header, 5_000_000) == [(0x7c90, bytes(3)), (0x7c91, bytes([3, 0, 0]))], "radio stayed busy"
    assert send(0x7c11, first, 2_000_000) == [(0x7c92, bytes([3]) + struct.pack("<H", 128))]
    programs = len(radio.programs)
    assert send(0x7c11, first, 2_000_000) == [(0x7c92, bytes([3]) + struct.pack("<H", 128))], "resent block refused"
    assert len(radio.programs) == programs, "a resent block was written twice"
    shots["app_installing"] = radio.screen()
    radio.press("exit")
    assert send(0x7c11, struct.pack("<HBB", 128, 128, 0) + stream[128:256], 2_000_000) == [], "data accepted after EXIT"
    assert flash[0x102000:0x102040] == b"\xff" * 64, "a cancelled install left a header"
    wait(2)
    assert send(0x7c10, header, 5_000_000)[0] == (0x7c90, bytes(3)), "radio stayed busy after EXIT"
    assert not radio.violations, radio.violations
    print("A stalled install gives up, a resent block is not rewritten and EXIT cancels; no header is left.")

    # Simulate lost commands even though status returns to ready. The second
    # half of a page must never be acknowledged if it stayed erased.
    second = struct.pack("<HBB", 128, 128, 0) + stream[128:256]
    for op in (0x02, 0x06):
        assert send(0x7c11, first, 2_000_000) == [(0x7c92, bytes([3, 128, 0]))]
        radio.ignore_once = op
        before = len(radio.programs)
        got = send(0x7c11, second, 2_000_000)
        assert got == [(0x7c92, bytes([6, 128, 0]))], got
        assert radio.ignore_once is None and len(radio.programs) == before
        assert flash[0x103080:0x103100] == b"\xff" * 128
        assert flash[0x102000:0x102040] == b"\xff" * 64
        assert send(0x7c11, second) == [], "continued a failed install"
        wait(2)
        if op == 0x02:
            assert send(0x7c10, header, 5_000_000)[-1] == (0x7c91, bytes([3, 0, 0]))
    # A nonblank byte at the end of the header sector must stop the install
    # before the code sector is erased.
    flash[0x102fff] = 0
    radio.ignore_once = 0x20
    before = len(radio.erases)
    assert send(0x7c10, header, 5_000_000)[-1] == (0x7c91, bytes([6, 0, 0]))
    assert radio.ignore_once is None and len(radio.erases) == before
    assert flash[0x103000:0x103080] == stream[:128]
    assert not radio.violations, radio.violations
    print("Dropped program, write enable and erase each stop the install without a retry.")

    # Removal: the slot map names each app, only the owner's M erases, and
    # unrecognised data is never offered.
    def name(s):
        return s.encode().ljust(16, b"\0")
    fox = bytearray(b"FAP1" + bytes(60))
    fox[20:28] = b"Fox Hunt"
    fox = bytes(fox)
    flash = fixture()
    flash[0x102000:0x102040] = fox
    flash[0x103000:0x103010] = b"\x11" * 16
    flash[0x104000:0x104010] = b"\x00" * 16
    flash[0x106000:0x106040] = header
    flash[0x107000:0x107000 + len(code)] = code
    before = bytes(flash)
    radio = Radio(image, args.elf, flash)
    radio.run(43_000_000)
    blank = bytes([0]) + bytes(16)
    assert send(0x7c15, b"\0") == [(0x7c96, bytes([0, 7, 2]) + name("Fox Hunt") + bytes([3]) + bytes(16)
                                     + bytes([1]) + header[32:48] + blank * 4)]
    assert send(0x7c15, bytes([63])) == [(0x7c96, bytes([63, 1]) + blank)]
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([1, 62, 0, 1]) + header[32:48])]
    remove_fox = bytes([0]) + name("Fox Hunt")
    for refused in (bytes([1]) + bytes(16), bytes([0]) + name("Snake"), bytes([5]) + bytes(16),
                    bytes([64]) + name("Fox Hunt")):
        assert send(0x7c14, refused) == [(0x7c95, bytes([10, 0, 0]))], refused
    assert not radio.erases and bytes(flash) == before, "a refused request wrote"
    # Confirmed in Lab: the radio checks the slot and title, then erases.
    radio.removable = {0x102000}
    got = send(0x7c14, remove_fox)
    assert got == [(0x7c95, bytes([0, 0, 0])), (0x7c97, bytes([9, 0, 0]))], (got, [hex(e) for e in radio.erases])
    assert radio.erases == [0x102000, 0x103000], [hex(e) for e in radio.erases]
    assert flash[0x102000:0x104000] == b"\xff" * 0x2000 and not radio.programs
    assert bytes(flash[0x104000:]) == before[0x104000:], "touched another slot"
    shots["app_removed"] = radio.screen()
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([1, 63, 0, 1]) + header[32:48])]
    # A ClearWave app goes the same way.
    got = send(0x7c14, bytes([2]) + header[32:48])
    assert got == [(0x7c95, bytes([0, 0, 0])), (0x7c97, bytes([9, 0, 0]))], (got, [hex(e) for e in radio.erases])
    assert flash[0x106000:0x108000] == b"\xff" * 0x2000
    assert flash[0x104000:0x104010] == b"\x00" * 16, "unrecognised slot changed"
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([0, 63, 0, 0]))]
    assert not radio.violations, radio.violations
    # Unrecognised slots report their first bytes in the slot map.
    assert send(0x7c15, bytes([1])) [0][1][2:19] == bytes([3]) + b"\x00" * 16
    print("App removal from Lab with slot and name checks and unrecognised slot protection passed.")

    # All previous-firmware apps at once: the count must match, and only FAP1
    # slots are erased.
    flash = fixture()
    for slot in (0, 5, 9):
        app = bytearray(b"FAP1" + bytes(60))
        app[20:24] = f"A{slot}".encode().ljust(4, b"\0")
        flash[0x102000 + slot * 0x2000:0x102000 + slot * 0x2000 + 64] = app
    flash[0x104000:0x104010] = b"\x5a" * 16
    flash[0x106000:0x106040] = header
    before = bytes(flash)
    radio = Radio(image, args.elf, flash)
    radio.run(43_000_000)
    assert send(0x7c15, bytes([1]))[0][1][2:19] == bytes([3]) + b"\x5a" * 16
    assert send(0x7c16, bytes([2])) == [(0x7c95, bytes([10, 0, 0]))], "stale count accepted"
    assert bytes(flash) == before and not radio.erases
    radio.removable = {0x102000, 0x10C000, 0x114000}
    got = send(0x7c16, bytes([3]), 8_000_000)
    assert got == [(0x7c95, bytes([0, 0, 0])), (0x7c97, bytes([9, 3, 0]))], got
    assert sorted(radio.erases) == [0x102000, 0x103000, 0x10C000, 0x10D000, 0x114000, 0x115000], [hex(e) for e in radio.erases]
    assert flash[0x104000:0x104010] == b"\x5a" * 16 and flash[0x106000:0x106040] == header
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([1, 63, 0, 1]) + header[32:48])]
    assert not radio.violations, radio.violations
    print("Removing all previous-firmware apps with a count check passed.")

    # Free every slot that is not a ClearWave app: previous-firmware apps and
    # unrecognised data, after a read-only copy. ClearWave apps stay.
    flash = fixture()
    fox = bytearray(b"FAP1" + bytes(60))
    fox[20:23] = b"Fox"
    flash[0x102000:0x102040] = fox
    for slot in (2, 40):
        base = 0x102000 + slot * 0x2000
        flash[base:base + 0x2000] = bytes((slot * 7 + i) % 251 for i in range(0x2000))
    flash[0x10C000:0x10C040] = header
    radio = Radio(image, args.elf, flash)
    radio.run(43_000_000)
    base = 0x102000 + 40 * 0x2000
    assert send(0x7c19, bytes([40]) + struct.pack("<H", 0x1F80)) == [(0x7c99, bytes([40, 0x80, 0x1F]) + bytes(flash[base + 0x1F80:base + 0x2000]))]
    assert send(0x7c19, bytes([40]) + struct.pack("<H", 0x1F81)) == [(0x7c99, bytes([40, 0x81, 0x1F]))], "read past the slot"
    assert send(0x7c19, bytes([64, 0, 0])) == [(0x7c99, bytes([64, 0, 0]))], "read past the app area"
    assert send(0x7c18, bytes([1, 1])) == [(0x7c95, bytes([10, 0, 0]))], "stale counts accepted"
    assert not radio.erases
    radio.removable = {0x102000}
    got = send(0x7c18, bytes([1, 2]), 8_000_000)
    assert got == [(0x7c95, bytes([0, 0, 0])), (0x7c97, bytes([9, 3, 0]))], got
    assert sorted(radio.erases) == [0x102000, 0x103000, 0x106000, 0x107000, 0x152000, 0x153000], [hex(e) for e in radio.erases]
    assert flash[0x10C000:0x10C040] == header, "a ClearWave app was erased"
    assert send(0x7c13, b"\0") == [(0x7c94, bytes([1, 64, 0, 1]) + header[32:48])]
    assert not radio.violations, radio.violations
    print("Freeing all non-ClearWave slots with a count check and a bounded read-only copy passed.")


def with_app(name):
    """Boot with just one explicitly selected private test package."""
    data = (ROOT / f"target/app-candidates/{name}.cwa").read_bytes()
    split = 64 + int.from_bytes(data[16:18], "little")
    flash = fixture()
    flash[0x102000:0x102000+split] = data[:split]
    flash[0x103000:0x103000+len(data)-split] = data[split:]
    return flash


def place_app(flash, slot, data):
    """Write a package to a slot as the radio lays it out: assets after the
    header, then the code in the code sector, or for a big app (flag 1) after
    the assets up to the settings store and on into the code sector."""
    assets = int.from_bytes(data[16:18], "little")
    code = data[64 + assets:]
    base = 0x102000 + slot * 0x2000
    flash[base:base + 64 + assets] = data[:64 + assets]
    if int.from_bytes(data[18:20], "little") & 1:
        start = (0x40 + assets + 3) & ~3
        first = min(len(code), 0xFE0 - start)
        flash[base + start:base + start + first] = code[:first]
        flash[base + 0x1000:base + 0x1000 + len(code) - first] = code[first:]
    else:
        flash[base + 0x1000:base + 0x1000 + len(code)] = code


def check_level3_apps(args, image, transmit):
    """Run the showcase apps on the real image. Band Scope is a big app: the
    radio saves, restarts into app mode, runs it with its 7 KiB RAM image and
    restarts back to the home screen. DTMF Beacon runs in place and must not
    key up without a band (or at all on the receive-only image)."""
    def package(name):
        for folder in ("target/app-candidates", "target/l3"):
            path = ROOT / folder / f"{name}.cwa"
            if path.exists():
                return path.read_bytes()
        return None
    scope, beacon = package("band-scope"), package("dtmf-beacon")
    if not scope or not beacon:
        print("Level 3 and 4 apps not built; skipped.")
        return
    assert int.from_bytes(scope[18:20], "little") == 1, "Band Scope should be a big app"
    ram_len = int.from_bytes(scope[56:60], "little")
    flash = fixture()
    place_app(flash, 0, scope)
    place_app(flash, 1, beacon)
    radio = Radio(image, args.elf, flash)
    radio.run(43_000_000)
    runs = radio.cpu_symbol("CW_APP_RUNS")
    for k in ("menu", "5", "menu"):
        radio.press(k)
        if radio.restarted:
            break
    assert radio.restarted, "the radio did not restart into app mode"
    assert radio.cpu.mem_read(runs, 1)[0] == 0, "a big app ran in place"
    radio.warm_reset()
    radio.run(30_000_000)
    assert radio.cpu.mem_read(runs, 1)[0] == 1, "Band Scope did not start in app mode"
    assert bytes(radio.cpu.mem_read(0x20000000, 16)) != b"\xcc" * 16, "no RAM image"
    sweeps = sum(1 for reg, _ in radio.trace if reg == 0x38)
    radio.run(30_000_000)
    assert sum(1 for reg, _ in radio.trace if reg == 0x38) - sweeps >= 128, "no firmware sweep"
    screen = radio.screen()
    assert sum(bin(b).count("1") for b in screen[128:896]) > 40, "nothing drawn"
    used = radio.stack_used(0x20000000 + ram_len)
    room = STACK_TOP - 0x20000000 - ram_len
    assert used < room - 512, f"app mode stack {used} B of {room} B"
    radio.press("exit")
    for _ in range(20):
        if radio.restarted:
            break
        radio.run(2_000_000)
    assert radio.restarted, "the radio did not restart after the app"
    radio.warm_reset()
    start = radio.ticks
    for _ in range(200):
        radio.run(500_000)
        if any(radio.screen()[128:896]):
            break
    back_ms = (radio.ticks - start) * 0.05
    assert radio.cpu.mem_read(runs, 1)[0] == 0 and back_ms < 1000, f"slow return: {back_ms:.0f} ms"
    radio.run(20_000_000)
    for k in ("menu", "5", "down", "menu"):
        radio.press(k)
    assert not radio.restarted, "a classic app restarted the radio"
    assert radio.cpu.mem_read(runs, 1)[0] == 1, "DTMF Beacon did not start"
    radio.press("menu")  # start: no band is chosen, so the radio refuses
    radio.run(30_000_000)
    assert not radio.keyups and not radio.transmitting, "keyed up without a band"
    radio.press("exit")
    radio.run(10_000_000)
    assert not radio.violations, radio.violations
    what = "transmit" if transmit else "receive-only"
    print(f"Apps on the {what} image: Band Scope ran in app mode with a {ram_len} B RAM image and "
          f"{used} B of {room} B stack, back home in {back_ms:.0f} ms; DTMF Beacon refused without a band.")


def check_receive_apps(args, image, shots, idle):
    apps = Radio(image, args.elf, fixture())
    apps.run(43_000_000)
    for k in ("menu", "5"):
        apps.press(k)
    shots["apps_empty"] = apps.screen()
    for k in ("menu", "*", "down", "0", "1"):
        apps.press(k)
    assert apps.screen() == shots["apps_empty"]
    for k in ("exit", "menu", "side1"):
        apps.press(k)
    assert apps.screen() == shots["apps_empty"]
    assert not apps.cpu.mem_read(apps.cpu_symbol("CW_APP_RUNS"), 1)[0]
    print("Empty Apps menu ignores launch keys and has no built-in shortcuts.")

    # Viewer keepalive and exact host-side reconstruction from horizontal tiles.
    # The standalone firmware checkout has only the pinned level 1 test app.
    full = (ROOT / "tools/build_apps.sh").exists()
    link = Radio(image, args.elf, with_app("cable-import") if full else fixture())
    link.run(43_000_000)
    link.serial_send(bytes.fromhex("55 aa 05 00"))
    for _ in range(40):
        link.cvr = (link.cvr - 960_000) & 0xffffff
        link.run(400_000)
    stream = bytes(link.uart_tx)
    reconstructed = bytearray(1024)
    seen = set()
    while stream:
        assert stream[0] & 0xf0 == 0xf0 and stream[1:4] == b"\xaa\x55\x02"
        size = int.from_bytes(stream[4:6], "big")
        assert size % 9 == 0 and stream[6+size] == 10
        for pos in range(6, 6+size, 9):
            chunk = stream[pos]
            seen.add(chunk)
            for x in range(64):
                at = chunk//16*128 + chunk%2*64 + x
                bit = (stream[pos+1+x//8] >> (x%8)) & 1
                reconstructed[at] |= bit << (chunk//2%8)
        stream = stream[7+size:]
    assert len(seen) == 128 and reconstructed == link.screen(), len(seen)
    import binascii
    def chirp(op, payload, wait=3_000_000):
        body = struct.pack("<HH", op, len(payload)) + payload
        body += struct.pack("<H", binascii.crc_hqx(body, 0))
        mask = bytes.fromhex("166c14e62e910d402135d5401303e980")
        packet = bytes(b ^ mask[i%16] for i, b in enumerate(body))
        link.uart_tx.clear()
        link.serial_send(b"\xab\xcd" + struct.pack("<H", len(body)-2) + packet + b"\xdc\xba")
        link.run(wait)
        return bytes(b ^ mask[i%16] for i,b in enumerate(link.uart_tx[4:-4]))
    # Lab is always linked: it tunes reception, and remote keys work like the
    # keypad, except on screens only the owner's hand may operate.
    tune = struct.pack("<BI11x", 4, 14565000)
    chirp(0x7c01, tune, 5_000_000)
    assert link.frequency == 14565000
    chirp(0x7c01, struct.pack("<BBH", 5, 0, 3) + b"Field tally ", 5_000_000)
    assert link.frequency == 14565000 and not link.edit_writes, "retired tool command changed state"
    def remote(code, wait=2_000_000):
        chirp(0x7c01, struct.pack("<BB14x", 6, code), wait)
    home = link.screen()
    remote(0)                       # M: the menu opens as from the keypad
    assert link.screen() != home
    shots["remote_menu"] = link.screen()
    remote(1)                       # EXIT
    assert link.screen() == home
    for code in (0, 4 + 5):         # M 5: Apps
        remote(code)
    apps_screen = link.screen()
    assert apps_screen != home
    remote(1)
    remote(1)
    # Transmit settings (M then its launcher number) ignore remote keys.
    link.press("menu")
    for _ in range(7):
        link.press("down")
    link.press("menu")
    transmit_page = link.screen()
    shots["remote_blocked_transmit"] = transmit_page
    remote(2)                       # Up: ignored
    remote(1)                       # EXIT: ignored
    assert link.screen() == transmit_page, "remote key reached the Transmit page"
    link.press("exit")
    link.press("exit")
    assert not link.edit_writes
    # A faster line on request, and back to 38400 after three silent seconds.
    def brr():
        return int.from_bytes(link.cpu.mem_read(USART1 + 0x08, 4), "little")
    assert brr() == 1250
    reply = chirp(0x7c17, bytes([2]))
    assert reply[:2] == b"\x98\x7c" and reply[4] == 2, reply
    assert brr() == 208, brr()
    start = link.ticks
    while (link.ticks - start) * 50e-6 < 3.6:
        link.run(1_000_000)
    assert brr() == 1250, "line speed did not return to 38400"
    assert chirp(0x7c17, bytes([3])) == b"", "unknown speed accepted"
    # The cable checker's read-only status report.
    def status():
        reply = chirp(0x7c1a, b"")
        assert reply[:2] == b"\x9a\x7c" and len(reply) == 4 + 48, reply
        return reply[4:]
    before = status()
    assert before[0] == 1 and before[1] & 0b1100 == 0b1100, before[:4].hex()
    freq = int.from_bytes(before[4:8], "little")
    assert 1_800_000 <= freq <= 130_000_000, freq
    assert before[1] & 0x20 == 0 and before[28] == 0xFF, "phantom key or PTT"
    link.press("2")
    link.press("exit")
    after = status()
    assert after[29] == 1 and after[30] == (before[30] + 2) % 256, after[28:31].hex()
    assert int.from_bytes(after[24:28], "little") > int.from_bytes(before[24:28], "little")
    rx_enable = int.from_bytes(after[32:34], "little")
    assert rx_enable & 0x0002 == 0, f"status saw the transmitter enabled: {rx_enable:#06x}"
    assert chirp(0x7c1a, b"\0") == b"", "status accepted a payload"
    assert not link.edit_writes, "status report wrote to flash"
    # CHIRP: the first write raises a prompt on the radio and waits for M.
    session = bytes.fromhex("6a395764")
    def wait(seconds):
        start = link.ticks
        while (link.ticks - start) * 50e-6 < seconds:
            link.run(1_000_000)
    def write(offset, chunk, wait=250_000):
        return chirp(0x51d, struct.pack("<HBB", offset, len(chunk), 1) + session + chunk, wait)
    block = bytearray(link.flash[:128])
    struct.pack_into("<I", block, 0, 14552500)
    assert not write(0, block), "write accepted before identify"
    assert chirp(0x514, session)[:2] == b"\x15\x05"
    assert not write(0, block, 3_000_000) and not link.edit_writes, "wrote before the owner allowed it"
    assert status()[31] == 8, "no prompt on the radio"
    shots["chirp_prompt"] = link.screen()
    wait(6)                                  # CHIRP gives up after six seconds
    shots["chirp_refused"] = link.screen()
    assert not link.edit_writes, "refused upload wrote"
    assert 0x51e not in dict(lab_replies(bytes(link.uart_tx))), "refused upload answered"
    link.press("exit")
    assert status()[31] == 0, "refusal did not return home"
    # Retry: allow with M, then the held first block is answered.
    assert chirp(0x514, session)[:2] == b"\x15\x05"
    assert not write(0, block, 3_000_000)
    link.uart_tx.clear()
    link.press("menu")
    link.run(40_000_000)
    reply = bytes(b ^ bytes.fromhex("166c14e62e910d402135d5401303e980")[i % 16]
                  for i, b in enumerate(link.uart_tx[4:-4]))
    assert reply[:6] == bytes.fromhex("1e0504000000"), reply
    assert link.flash[:128] == block
    # Settings CHIRP shows: read them, change squelch, screen inversion and
    # Fusion's F_LOCK (a transmit restriction ClearWave must not take from a cable).
    shown = bytearray()
    for offset in range(0xa000, 0xa178, 128):
        n = min(128, 0xa178 - offset)
        data = chirp(0x51b, struct.pack("<HBB", offset, n, 0) + session)
        shown += data[8:8 + n]
    assert shown[0x01] == status()[10], "CHIRP shows the squelch the radio uses"
    shown[0x01] = 7
    shown[0x15D] |= 0x10
    shown[0x150] = 10
    for offset in range(128, 0xa178, 128):
        chunk = bytes(link.flash[offset:min(offset + 128, 0xa178)])
        changed = offset >= 0xa000
        if changed:
            chunk = bytes(shown[offset - 0xa000:offset - 0xa000 + len(chunk)])
        # A changed block is staged through three sector rewrites.
        reply = write(offset, chunk, 80_000_000 if changed else 250_000)
        assert reply[:6] == struct.pack("<HHH", 0x51e, 4, offset), (offset, reply)
    assert not write(0, block), "duplicate block accepted"
    assert not link.violations
    assert set(link.edit_writes) <= {0x0000, 0xA000, 0x14000, 0x15000}, link.edit_writes
    shots["chirp_done"] = link.screen()
    chirp(0x5dd, b"", 2_000_000)             # CHIRP's reset
    assert link.restarted, "radio did not restart after the import"
    after = Radio(image, args.elf, bytearray(link.flash))
    after.run(43_000_000)
    assert after.flash[0xa150] == 10, "Fusion bytes kept for a return to Fusion"
    def reboot_status(r):
        r.uart_tx.clear()
        r.serial_send(lab_frame(0x7c1a, b""))
        r.run(3_000_000)
        return dict(lab_replies(bytes(r.uart_tx)))[0x7c9a]
    st = reboot_status(after)
    assert st[10] == 7, f"squelch after import {st[10]}"
    assert after.screen() != home and not after.violations
    print("CHIRP: first write waits for M on the radio, a refusal changes nothing, an allowed upload "
          "applies channels and settings, keeps transmit settings radio-only and restarts on reset.")
    if not full:
        print("Standalone fixtures lack the optional FM package.")
        return

    # FM radio: the installed package powers the BK1080 up on 100.0 MHz and puts the BK4829 to sleep.
    fm = Radio(image, args.elf, with_app("fm-radio"))
    fm.fm_signals = {1000: (6, 42), 1015: (6, 35)}
    fm.run(43_000_000)
    for key in ("menu", "5", "menu"):
        fm.press(key)
    fm.run(20_000_000)
    regs = dict(fm.fm_writes)
    assert len({r for r, _ in fm.fm_writes}) >= 34 and regs[25] == 0xA8BC, "BK1080 not initialised"
    assert fm.fm_writes[-1] == (3, 125) and fm.speaker and fm.rf[0x37] == 0x1d00
    shots["fm"] = fm.screen()
    # In the foreground package a longer hold triggers arrow repeat.
    def tap(key):
        fm.press(key, hold=500_000, after=600_000)
        if key in ("exit", "*"):
            fm.run(6_000_000)
    tap("up")
    fm.run(5_000_000)
    assert fm.fm_writes[-1] == (3, 126), fm.fm_writes[-1]
    for key in ("1", "0", "1", "5", "menu"):
        tap(key)
    fm.run(5_000_000)
    assert fm.fm_writes[-1] == (3, 140), "typed 101.5 MHz"
    tap("menu")  # save 101.5
    tap("down")
    tap("*")
    assert fm.fm_writes[-1] == (3, 140)
    fm.fm_signals = {1016: (6, 9), 1017: (5, 0x1020), 1018: (0xff06, 35)}
    tap("side1")
    assert not fm.speaker
    fm.run(15_000_000)
    assert fm.fm_writes[-1] == (3, 143) and fm.speaker, fm.fm_writes[-6:]
    tap("side1")
    tap("exit")
    assert fm.fm_writes[-1] == (3, 143) and fm.speaker
    fm.press("exit", after=45_000_000)
    restored = Radio(image, args.elf, bytearray(fm.flash))
    restored.fm_signals = fm.fm_signals
    restored.run(43_000_000)
    for key in ("menu", "5", "menu"):
        restored.press(key)
    restored.run(20_000_000)
    assert restored.fm_writes[-1] == (3, 143)
    restored.press("*")
    restored.run(6_000_000)
    assert restored.fm_writes[-1] == (3, 140) and not restored.violations
    assert fm.fm_writes[-1] == (2, 0x0241) and not fm.speaker and fm.rf[0x30] == 0xbff1, "FM did not hand back"
    assert not fm.violations
    print("FM radio: BK1080 initialised over I2C, seek, cancel, preset recall after reboot and power down passed.")

    test = Radio(image, args.elf, fixture())
    test.run(43_000_000)
    home = test.screen()
    test.signals = {test.frequency: 170}
    idle(test, 1)
    assert test.speaker
    test.signals.clear()
    idle(test, 1)
    for key in ("menu", "5", "exit"):
        test.press(key)
    idle(test, 3)
    assert test.programs == [JOURNAL[0]], test.programs
    page = test.flash[JOURNAL[0]:JOURNAL[0]+256]
    assert (int.from_bytes(page[162:166], "little") & 0x7ffffff) == 14552500
    restart = Radio(image, args.elf, bytearray(test.flash))
    restart.run(43_000_000)
    for key in ("side1", "down", "menu"):
        restart.press(key)
    idle(restart, 4)
    assert restart.programs == [JOURNAL[1]], restart.programs
    idle(restart, 3)
    assert len(restart.programs) == 1, "scan steps wrote flash"
    assert restart.flash[JOURNAL[1]+246] == 0x85, "missing VHF checkpoint"
    assert restart.flash[JOURNAL[1]+162:JOURNAL[1]+169] == page[162:169]
    boot = Radio(image, args.elf, bytearray(restart.flash))
    boot.run(43_000_000)
    shots["resume"] = boot.screen()
    assert boot.frequency == 14552500 and boot.screen() != home
    boot.press("menu")
    idle(boot, 1)
    assert 14400000 <= boot.frequency <= 14600000 and boot.frequency != 14552500
    boot.press("exit")
    idle(boot, 3)
    assert boot.frequency == 14552500 and boot.flash[JOURNAL[0]+246] == 0
    assert not any(r.violations for r in (test, restart, boot))
    print("Previous activity and VHF scan resume passed.")


def check_front_controls(image, elf):
    radio = Radio(image, elf, fixture())
    radio.run(43_000_000)
    for key in ("f", "down", "down", "menu", "f", "f", "*", "5", "menu", "f"):
        radio.press(key)
    assert radio.rf[0x43] == 0x2058, "narrower FM receive filter"
    for key in ("menu", "3", "*", "5", "menu", "down", "menu", "8", "menu", "up", "menu", "f"):
        radio.press(key)
    commands = radio.lcd_commands
    levels = [commands[i + 1] for i, cmd in enumerate(commands[:-1]) if cmd == 0x81]
    assert levels[-2:] == [31, 32], levels
    radio.press("side1", hold=35_000_000)
    radio.uart_tx.clear()
    radio.serial_send(lab_frame(0x7c1a, b""))
    radio.run(3_000_000)
    assert dict(lab_replies(bytes(radio.uart_tx)))[0x7c9a][31] == 18, "hold to open RF log"
    print("Narrower FM, LCD contrast and RF log shortcut passed.")


def check_boot_art(image, elf):
    r = Radio(image, elf, fixture())
    r.run(43_000_000)
    def ask(op, data, wait=2_000_000):
        r.uart_tx.clear()
        r.serial_send(lab_frame(op, data))
        r.run(wait)
        replies = dict(lab_replies(bytes(r.uart_tx)))
        return replies[op + 128]
    def get():
        return b"".join(ask(0x7c1e, bytes([p]))[2:] for p in range(8))
    original = get()
    assert len(original) == 1024 and original == r.frames[1]
    bitmap = bytes((n * 17 + n // 5) & 255 for n in range(1024))
    crc = struct.pack("<I", zlib.crc32(bitmap))
    def offer():
        assert ask(0x7c1b, crc) == bytes([0])
        for page in range(8):
            reply = ask(0x7c1c, bytes([page]) + bitmap[page*128:page*128+128])
            assert reply == bytes([0, page]), reply
    assert ask(0x7c1b, crc) == bytes([0])
    assert ask(0x7c1c, bytes([1]) + bytes(128))[0] == 1
    offer()
    r.serial_send(lab_frame(0x7c01, bytes([6, 0]) + bytes(14)))
    r.run(3_000_000)
    assert ask(0x7c1d, crc) == bytes([2])
    r.press("exit")
    assert ask(0x7c1d, crc) == bytes([1]) and get() == original
    offer()
    r.press("menu")
    r.flash[0x11fff] = 0x55
    assert ask(0x7c1d, crc) == bytes([3])
    assert r.flash[0x11fff] == 0x55 and not r.violations
    r.flash[0x11fff] = 0xff
    before = bytes(r.flash)
    offer()
    r.press("menu")
    r.allow_art = True
    assert ask(0x7c1d, crc, 10_000_000) == bytes([0])
    r.allow_art = False
    assert get() == bitmap and ask(0x7c1d, crc) == bytes([1])
    assert r.flash[:0x11000] == before[:0x11000] and r.flash[0x12000:] == before[0x12000:]
    assert not r.violations, r.violations
    for damaged, expected in [(False, bitmap), (True, original)]:
        flash = bytearray(r.flash)
        if damaged:
            flash[0x11008] ^= 1
        boot = Radio(image, elf, flash)
        boot.run(3_000_000)
        assert boot.frames[1] == expected and not boot.violations
    print("Boot image: cancellation, local approval, bounds, readback, reboot and CRC fallback passed.")


def check_scan_display(candidate, shots):
    """Check the live list prompt, signal meter and tone on a held channel."""
    candidate.press("2")
    candidate.press("0")
    shots["scan_list_input"] = candidate.screen()
    candidate.press("0")
    candidate.run(10_000_000)
    plain = candidate.screen()
    assert candidate.speaker and candidate.frequency == 14625000
    assert pixels(plain)[56:] != pixels(shots["scan_list_input"])[56:]
    assert sum(pixels(plain)[49]) == 6 * 13, "expected six signal segments"
    candidate.tones = {14625000: ((885 * 10000 + 4842) // 4843, 0x8000, 0)}
    candidate.run(25_000_000)
    shots["scan_tone"] = candidate.screen()
    assert pixels(plain)[37:47] != pixels(candidate.screen())[37:47], "missing scan tone"
    assert candidate.speaker and not candidate.violations


def main():
    if not __debug__:
        sys.exit("Emulator checks require Python assertions")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("elf", type=Path)
    parser.add_argument("--save", type=Path, help="Write PBM screenshots here")
    parser.add_argument("--backup", type=Path, help="Local backup directory (never saved as screenshots)")
    parser.add_argument("--transmit", action="store_true", help="Check the transmit build instead")
    args = parser.parse_args()
    if args.transmit:
        return check_transmit(args)
    image = args.image.read_bytes()
    radio = Radio(image, args.elf, fixture())
    shots = {}

    radio.run(3_000_000)  # through LCD init and into the logo hold
    assert radio.lcd_on, "LCD never switched on"
    assert radio.lcd_commands[:2] == [0xAE, 0xE2], "LCD must be blanked and reset first"
    logo = (ROOT / "firmware/native/src/logo.rs").read_text()
    packed = [int(v, 16) for v in logo.split("[", 2)[2].split("]")[0].replace("\n", " ").split(",") if v.strip()]
    logo_bytes, i = bytearray(), 0
    while i < len(packed):  # 0x00, n is n zero bytes; anything else is itself
        logo_bytes += bytes(packed[i + 1]) if packed[i] == 0 else bytes([packed[i]])
        i += 2 if packed[i] == 0 else 1
    logo_bytes = bytes(logo_bytes)
    assert len(logo_bytes) == 1024, "boot logo does not unpack to one screen"
    assert len(radio.frames) >= 2 and radio.frames[0] == bytes(1024), "LCD RAM must be cleared first"
    assert radio.frames[1] == logo_bytes, "boot logo not shown"
    assert any(radio.backlight_history), "backlight never turned on"
    shots["boot"] = radio.frames[1]
    check_boot_art(image, args.elf)
    check_front_controls(image, args.elf)
    # The calibrated squelch for 145.525 MHz at level 3, as Fusion derives it.
    sq = {r: radio.rf.get(r) for r in (0x78, 0x4f, 0x4d, 0x4e)}
    assert sq == {0x78: 0x645A, 0x4f: 0x4632, 0x4d: 0xA05A, 0x4e: 0x6F3C}, {r: hex(v or 0) for r, v in sq.items()}
    assert radio.rf.get(0x3f, 0) & 0x0c == 0x0c, "squelch events not enabled"
    # Fusion's BK4829 setup that transmit audio and reception depend on.
    fusion_init = {0x40: 0x3516, 0x19: 0x1041, 0x1C: 0x07C0, 0x1D: 0xE555, 0x1E: 0x4C58,
                   0x1F: 0xC65A, 0x3E: 0x94C6, 0x4A: 0x5430}
    missing = {hex(r): hex(radio.rf.get(r, 0)) for r, v in fusion_init.items() if radio.rf.get(r) != v}
    assert not missing, f"BK4829 init differs from Fusion: {missing}"

    radio.run(40_000_000)  # past the 1.5 s logo into the home screen
    home = radio.screen()
    logo_ms = (radio.frame_ticks[2] - radio.frame_ticks[1]) / 20
    assert 1500 <= logo_ms <= 1800, logo_ms
    print(f"Logo visible for {logo_ms:.0f} ms including receiver setup.")
    assert home != logo_bytes, "never left the boot logo"
    assert home == radio.frame(), "LCD does not match the firmware's frame buffer"
    assert radio.cpu.mem_read(radio.status, 1)[0] == 0 and radio.reads
    # The reviewed radio has live signal. The initial emulated channel is quiet.
    expected = snapshot("radio")
    for y in range(48, 51):
        for x in range(2, 126):
            expected[y][x] = False
    assert same_outside_header(pixels(home), expected), "home mismatch"
    shots["home"] = home

    assert radio.frequency == 14552500 and not radio.speaker
    # Reproduce the owner's monitor check with no simulated station.
    for key in ("f", "0", "f"):
        radio.press(key)
    assert radio.speaker and radio.rf[0x47] == 0x6142
    assert not radio.rf[0x28] & 0x100, "monitor audio gate enabled"
    assert radio.rf[0x78] == 0 and radio.rf[0x4f] == 0x7f7f
    radio.press("side1")
    radio.press("side1")
    radio.run(10_000_000)
    assert radio.rf[0x78] >> 8 in (76, 80), "scan did not use level 1"
    assert not radio.speaker, "monitor held scan open"
    radio.press("exit")
    radio.run(10_000_000)
    assert radio.speaker and radio.frequency == 14552500
    for key in ("f", "3", "f"):
        radio.press(key)
    assert not radio.speaker and radio.screen() == home
    idle = radio.lcd_bytes
    radio.run(20_000_000)
    assert radio.lcd_bytes == idle
    radio.signals[radio.frequency] = 150
    radio.run(20_000_000)
    assert radio.speaker and same_outside_header(pixels(radio.screen()), snapshot("radio"))
    signal_cost = radio.lcd_bytes - idle
    assert 0 < signal_cost < 180
    radio.signals[radio.frequency] = 95
    radio.run(20_000_000)
    assert radio.speaker, "squelch chatter"
    # Strong but noisy RF must stay muted even when the signal meter is high.
    radio.signals[radio.frequency] = 180
    for noise, glitch in ((75, 0), (0, 95)):
        radio.interference[radio.frequency] = noise, glitch
        radio.run(20_000_000)
        assert not radio.speaker, "noise/glitch did not mute a high RSSI"
        radio.interference.clear()
        radio.run(20_000_000)
        assert radio.speaker, "squelch did not reopen"
    check_squelch_edges(radio)
    radio.signals[radio.frequency] = 85
    radio.run(20_000_000)
    assert not radio.speaker
    for key in ("f", "1", "f"):
        radio.press(key)
    assert radio.speaker and radio.rf[0x78] == 0x5046, "level 1 missed weak carrier"
    for key in ("f", "3", "f"):
        radio.press(key)
    assert not radio.speaker and radio.rf[0x78] == 0x645a
    radio.signals.clear()
    radio.run(20_000_000)
    assert not radio.speaker and radio.screen() == home
    radio.press("menu")
    menu = pixels(radio.screen())
    assert radio.screen() == radio.frame()
    assert same_outside_header(pixels(radio.screen()), snapshot("launcher")), \
        "menu does not match the reviewed launcher snapshot"
    shots["menu"] = radio.screen()
    for key in ("menu", "down", "down"):
        radio.press(key)
    assert same_outside_header(pixels(radio.screen()), snapshot("channels")), "channels mismatch"
    shots["channels"] = radio.screen()
    radio.press("exit")
    radio.press("down")
    radio.press("menu")
    controls = pixels(radio.screen())
    # Controls opens on Squelch; move to Step to compare with the reviewed snapshot.
    radio.press("down")
    assert same_outside_header(pixels(radio.screen()), snapshot("controls")), \
        "controls screen does not match the reviewed snapshot"
    shots["controls"] = radio.screen()
    radio.press("menu")
    radio.press("down")
    shots["adjust"] = radio.screen()
    assert shots["adjust"] != shots["controls"]
    radio.press("exit")
    assert radio.screen() == shots["controls"], "EXIT must cancel the edit"
    radio.press("exit")
    radio.press("exit")
    assert radio.screen() == home, "EXIT twice should return to the home screen"

    radio.press("*")
    radio.press("exit")
    assert radio.screen() == home
    for key in ("menu", "0"):
        radio.press(key)
    assert radio.frequency == 43392000
    radio.press("side1")
    shots["scan"] = radio.screen()
    radio.press("side1")
    # Scanning started; fast scan may already be past the first quiet channel.
    assert radio.frequency in (14552500, 14625000, 43392000, 43750000), radio.frequency
    radio.signals = {43392000: 155}
    radio.run(80_000_000)
    assert radio.frequency == 43392000 and radio.speaker
    radio.signals.clear()
    radio.press("up")
    # Fast scan may pass several quiet channels during one emulated key press.
    assert radio.frequency in (14552500, 14625000, 43750000), "scan did not resume"
    shots["scanning"] = radio.screen()
    radio.press("exit")
    assert radio.frequency == 43392000
    radio.press("*")
    radio.press("*")
    shots["recent"] = radio.screen()
    radio.press("menu")
    assert radio.frequency == 14552500, "scan positions leaked into recents"
    for key in ("*", "*", "menu"):
        radio.press(key)
    assert radio.frequency == 43392000
    for key in ("menu", "0", "menu", "5"):
        radio.press(key)
    shots["apps"] = radio.screen()
    for key in ("0", "8", "menu"):
        radio.press(key)
    assert radio.screen() == shots["apps"]
    radio.press("exit")
    assert radio.frequency == 14552500 and not radio.speaker
    for key in ("*", "side1","down","down","side1","*","*"):
        radio.press(key)
    shots["favorites"]=radio.screen()
    for key in ("exit","menu","4","*"):
        radio.press(key)
    shots["groups"]=radio.screen()
    for key in ("exit","exit"):
        radio.press(key)
    for key in "433921*0":
        radio.press(key)
    shots["entry"] = radio.screen()
    radio.press("menu")
    tuned = radio.screen()
    assert tuned != home, "frequency entry did not change the home screen"
    shots["tuned"] = tuned
    start = radio.lcd_bytes
    radio.press("up")
    step_cost = radio.lcd_bytes - start
    assert 0 < step_cost < 300
    print(f"LCD bytes including commands: idle 0, signal {signal_cost}, step {step_cost}, full frame 1049.")
    assert radio.screen() != tuned, "UP should step the frequency"

    assert radio.frequency == 43392500
    radio.press("f")
    radio.press("down")  # Tune now always opens on squelch.
    before = len(radio.trace)
    for key in ("menu", "up", "menu", "menu", "down", "menu"):
        radio.press(key)
    assert len(radio.trace) == before
    radio.press("down")
    radio.press("menu")
    assert radio.rf[0x43] == 0x4048
    radio.press("down")
    for key in ("menu", "up", "menu"):
        radio.press(key)
    assert radio.rf[0x31] & 1 and radio.rf[0x42] == 0x6f5c
    radio.signals[radio.frequency] = 165
    for key in ("menu", "up", "menu"):
        radio.press(key)
    radio.run(20_000_000)
    assert radio.rf[0x3d] == 0 and radio.rf[0x47] == 0x6542 and radio.speaker
    radio.press("f")
    before = len(radio.trace)
    radio.ptt = True
    radio.run(20_000_000)
    radio.ptt = False
    assert len(radio.trace) == before
    radio.signals = {43392000: 155}
    for key in ("menu", "3", "menu", "up", "menu", "f"):  # Watch: next choice
        radio.press(key)
    radio.run(100_000_000)
    assert radio.frequency == 43392000 and radio.speaker, "watch did not hold B"
    shots["watch"] = radio.screen()
    radio.signals = {43392500: 155}
    radio.run(100_000_000)
    assert radio.frequency == 43392500 and radio.speaker, "watch did not return to A"
    assert radio.screen() != shots["watch"]
    for key in ("menu", "3", "menu", "up", "menu", "f"):  # Watch: next choice
        radio.press(key)
    for name, freq in (("watch_c", 14552500), ("watch_d", 14625000)):
        radio.signals = {freq: 165}
        radio.run(180_000_000)
        assert radio.frequency == freq and radio.speaker, (name, radio.frequency)
        shots[name] = radio.screen()
    for key in ("menu", "3", "menu", "up", "menu", "f"):  # Watch: next choice
        radio.press(key)
    assert radio.frequency == 43392500, "watch changed A"
    radio.signals = {14552500: 165}
    for key in ("side1", "down", "2", "2"):
        radio.press(key)
    shots["priority_setup"] = radio.screen()
    radio.press("menu")
    radio.run(230_000_000)
    assert radio.frequency == 14552500 and radio.speaker, ("priority", radio.frequency)
    shots["priority"] = radio.screen()
    radio.press("*")
    assert 14400000 <= radio.frequency <= 14600000 and radio.rf[0x3d] == 0 and radio.rf[0x43] == 0x4048, "range mode or filter lost"
    radio.press("exit")
    assert radio.frequency == 43392500, "priority changed A"
    for key in ("menu", "3", "5", "menu", "2"):  # 5 selects Scan resume
        radio.press(key)
    shots["resume_timer"] = radio.screen()
    for key in ("3", "menu", "f", "side1", "up", "menu"):
        radio.press(key)
    radio.run(50_000_000)
    assert radio.frequency == 14552500 and radio.speaker
    radio.press("exit")
    assert radio.frequency == 14552500, "stop on signal restored previous VFO"
    for key in ("menu", "3", "*"):
        radio.press(key)
    shots["keys"] = radio.screen()
    for key in ("down", "down", "menu", "up", "menu", "f", "side2"):
        radio.press(key)
    mapped = radio.screen()
    radio.press("exit")
    home_after_stop = radio.screen()
    radio.press("*")
    assert mapped != home_after_stop and mapped == radio.screen(), "side key must match Channels with current favorites"
    for key in ("exit", "menu", "*"):
        radio.press(key)
    shots["locked"] = radio.screen()
    for key in ("up", "side1", "side2", "5", "f"):
        radio.press(key)
        assert radio.screen() == shots["locked"] and radio.frequency == 14552500
    radio.press("menu")
    shots["unlock"] = radio.screen()
    radio.press("*")
    radio.press("up")
    assert radio.frequency == 43392000
    radio.signals.clear()
    for key in ("menu", "3", "up", "up", "menu", "5"):
        radio.press(key)
    empty = radio.screen()
    radio.press("menu")
    assert radio.screen()==empty, "opened empty bank"
    radio.press("2")
    shots["banks"]=radio.screen()
    radio.press("menu")
    assert radio.frequency==43392000, "bank switch retuned without a selection"
    shots["bank_channels"]=radio.screen()
    radio.press("menu")
    assert radio.frequency==14572500, "wrong channel from second bank"
    for key in ("menu","3","up","up","menu","1","menu","menu"):
        radio.press(key)
    assert radio.frequency==14552500, "failed to restore first bank"
    for key in ("menu","7"):
        radio.press(key)
    shots["power"] = radio.screen()
    for key in ("*", "menu", "up", "menu", "exit"):
        radio.press(key)
    shots["volts"] = radio.screen()
    for key in ("menu","7","menu","up","menu","exit"):
        radio.press(key)
    shots["percent"] = radio.screen()
    assert shots["percent"] != shots["volts"]
    # Advance virtual time in jumps below the 24-bit SysTick wrap.
    for _ in range(55):
        radio.cvr = (radio.cvr - 9_600_000) & 0xFFFFFF
        radio.run(800_000)
    assert not radio.backlight_history[-1], "light timeout did not expire"
    # The battery saver now has the receiver asleep: the signal is heard at the
    # next 100 ms listen window, within the 200 ms sleep of the default level.
    # Observe a full listening window, independent of the exact scan-loop cost.
    for _ in range(7):
        if radio.rf[0x37] == 0x1d00 and radio.rf[0x30] == 0:
            break
        radio.cvr = (radio.cvr - 960_000) & 0xFFFFFF
        radio.run(800_000)
    assert radio.rf[0x37] == 0x1d00 and radio.rf[0x30] == 0, "saver did not sleep the receiver"
    radio.signals = {14552500: 165}
    for _ in range(50):
        radio.cvr = (radio.cvr - 960_000) & 0xFFFFFF  # 20 ms
        radio.run(1_000_000)
        if radio.speaker:
            break
    assert radio.speaker and radio.backlight_history[-1], "receive did not wake light"
    print("RX traces passed: FM, AM, USB, filter, RSSI, squelch, speaker, PTT inert, dual and full watch.")

    if radio.violations:
        sys.exit("Safety violations: " + "; ".join(sorted(set(radio.violations))))
    used = radio.stack_used()
    free = STACK_TOP - STACK_BOTTOM
    assert used < free - 512, f"stack {used} B is too close to the statics"

    def check_boot(flash, status, config=b""):
        test = Radio(image, args.elf, flash)
        test.run(43_000_000)
        assert test.cpu.mem_read(test.status, 1)[0] == status, "unexpected storage status"
        if status:
            assert not test.trace and not test.speaker
        if config:
            for key in ("menu", "menu"):
                test.press(key)
        assert not test.violations and test.screen() == test.frame()
        reference = subprocess.check_output(
            [ROOT / "target/debug/examples/storage_screen"], input=config)
        assert len(reference) == 1024
        assert same_outside_header(pixels(test.screen()), pixels(reference)), "storage screen mismatch"

    timers = fixture()
    timers[0xA157] = 0x84
    timers[0xA00D] = 0
    timers[0xA0AD:0xA0AF] = bytes([0, 40])
    saved = Radio(image, args.elf, timers)
    saved.run(43_000_000)
    assert saved.screen()==shots["volts"], "stored voltage display ignored"
    assert not saved.backlight_history[-1], "saved backlight Off ignored"
    for key in ("menu", "3", "*"):
        saved.press(key)
    shots["saved_keys"] = saved.screen()
    saved.press("exit")
    shots["saved_settings"] = saved.screen()
    saved.press("f")
    saved.signals = {43392000: 155}
    saved.press("side1")
    saved.press("side1")
    saved.run(90_000_000)
    assert saved.frequency == 43392000 and saved.speaker
    saved.press("exit")
    assert saved.frequency == 43392000 and not saved.violations, "stored Stop ignored"

    def idle(test, seconds):
        # Jump virtual time in 200 ms steps, below the 24-bit SysTick wrap.
        for _ in range(int(seconds * 5)):
            test.cvr = (test.cvr - 9_600_000) & 0xFFFFFF
            test.run(800_000)

    def outside_journal(old, new):
        return [i for i in range(0, len(old), 0x1000)
                if i not in JOURNAL and old[i:i + 0x1000] != new[i:i + 0x1000]]

    blank = fixture()
    persist = Radio(image, args.elf, bytearray(blank))
    persist.run(43_000_000)
    home = persist.screen()
    for key in ("menu", "7", "menu", "up", "menu", "exit"):
        persist.press(key)
    changed = persist.screen()
    assert changed != home, "battery readout did not change"
    assert not persist.programs, "saved before input went idle"
    idle(persist, 3)
    assert persist.programs == [JOURNAL[0]] and persist.erases == [JOURNAL[0]], "settings not saved once"
    assert not outside_journal(blank, persist.flash), "save wrote outside the journal"
    idle(persist, 3)
    assert len(persist.programs) == 1, "idle radio saved again"
    reboot = Radio(image, args.elf, bytearray(persist.flash))
    reboot.run(43_000_000)
    assert reboot.screen() == changed, "saved battery readout not restored"
    assert not persist.violations and not reboot.violations

    for cut in (0, 1, 128, 255):
        torn = Radio(image, args.elf, bytearray(persist.flash))
        torn.run(43_000_000)
        for key in ("menu", "7", "menu", "up", "menu", "exit"):
            torn.press(key)
        assert torn.screen() != changed
        torn.cut_after = cut
        try:
            idle(torn, 3)
            raise AssertionError("save did not reach the simulated power cut")
        except PowerCut:
            pass
        assert torn.erases == [JOURNAL[1]], "save erased the only good copy"
        after = Radio(image, args.elf, bytearray(torn.flash))
        after.run(43_000_000)
        assert after.screen() == changed, f"power cut after {cut} bytes lost the last good settings"
        for key in ("menu", "7", "menu", "up", "menu", "exit"):
            after.press(key)
        idle(after, 3)
        assert after.programs == [JOURNAL[1]], f"no recovery save after a cut at {cut} bytes"
        assert not torn.violations and not after.violations
    foreign = bytearray(persist.flash)
    foreign[JOURNAL[1] + 0x800] = 0x42  # another tool's data in ClearWave's spare sector
    guard = Radio(image, args.elf, foreign)
    guard.run(43_000_000)
    for key in ("menu", "7", "menu", "up", "menu", "exit"):
        guard.press(key)
    idle(guard, 3)
    assert not guard.erases and guard.flash == foreign, "erased a sector holding foreign data"
    assert guard.cpu.mem_read(guard.cpu_symbol("CW_SAVE_FAILURES"), 1)[0] == 1
    # A busy channel delays the save, but not past 10 s after the last key.
    noisy = fixture()
    noisy[0xA157] = 0x80  # Light on RX must not reset the settings timer.
    busy = Radio(image, args.elf, noisy)
    busy.run(43_000_000)
    busy.signals[busy.frequency] = 150
    busy.run(20_000_000)
    assert busy.speaker, "test station did not open the squelch"
    for key in ("menu", "7", "menu", "up", "menu", "exit"):
        busy.press(key)
    idle(busy, 4)
    assert not busy.programs, "saved while receiving within 10 s"
    idle(busy, 8)
    assert busy.speaker and {a & ~0xFFF for a in busy.programs} <= set(JOURNAL) and busy.programs, \
        "a station on the channel kept the settings from being saved"
    assert len(busy.programs) == 1 and not busy.violations
    reboot = Radio(image, args.elf, bytearray(busy.flash))
    reboot.run(43_000_000)
    assert reboot.screen() == changed, "busy-channel save lost on reboot"
    print("Settings saved to the two journal sectors only, restored after restart, "
          "and power cuts at 0, 1, 128 and 255 bytes kept the last good copy. Foreign data is never erased.")

    def golay(code):
        data = code | 0x800
        rem = data << 11
        for bit in range(22, 10, -1):
            if rem >> bit & 1:
                rem ^= 0xC75 << (bit - 11)
        return data | (rem & 0x7FF) << 12

    # Serial: a Fusion-protocol client reads the radio, exactly as the backup tool does.
    sys.path.insert(0, str(ROOT / "tools"))
    import backup_fusion as client

    link = Radio(image, args.elf, fixture())
    link.run(43_000_000)

    def exchange(opcode, payload, expect=True):
        link.uart_tx.clear()
        link.serial_send(client.request_frame(opcode, payload))
        link.run(3_000_000)
        if not expect:
            assert not link.uart_tx, "radio answered a request it should ignore"
            return None
        reply, data = client.parse_reply(bytes(link.uart_tx))
        return reply, data

    session = 0x5EED1234
    reply, data = exchange(0x0514, struct.pack("<I", session))
    assert reply == 0x0515 and data[:16].split(b"\0")[0] == b"ClearWave n1" and not any(data[16:18])
    image_flash = fixture()
    for offset, size, expected in (
        (12 * 16, 16, image_flash[12 * 16:12 * 16 + 16]),          # channel 12 record
        (0x4000 + 12 * 16, 16, image_flash[0x4000 + 12 * 16:0x4000 + 12 * 16 + 16]),  # its name
        (0xA000, 128, image_flash[0xA000:0xA080]),                 # settings
        (0x8860, 32, image_flash[0x8860:0x886E] + b"\xff" * 18),   # attributes, then a hole
        (0xB000, 128, image_flash[0x10000:0x10080]),               # calibration
        (0xC000, 64, image_flash[0x11000:0x11040]),                # boot logo
    ):
        reply, data = exchange(0x051B, struct.pack("<HBBI", offset, size, 0, session))
        assert reply == 0x051C and data[:4] == struct.pack("<HBB", offset, size, 0), hex(offset)
        if offset == 0xA000:
            # Live values replace the settings ClearWave keeps in its journal:
            # RX profiles, squelch, brightness, saver, watch and backlight.
            live = {0x00, 0x01, 0x08, 0x0B, 0x0C, 0x0D}
            # Default 12.5 kHz NFM RX replaces only the driver field.
            expected[0x0E] &= 0xF9
            assert all(data[4 + i] == expected[i] for i in range(size) if i not in live), "settings read"
            assert data[4 + 0x01] <= 9 and data[4 + 0x08] >> 4 == expected[0x08] >> 4
            continue
        assert data[4:] == bytes(expected), f"serial read at {offset:#x}"
    exchange(0x051B, struct.pack("<HBBI", 0, 16, 0, session + 1), expect=False)  # wrong session
    # A correctly framed and checksummed EEPROM write (0x051D) must be ignored.
    import binascii
    body = struct.pack("<HH", 0x051D, 12) + struct.pack("<HBBI", 0x0000, 4, 0, session) + b"\0" * 4
    write = (b"\xab\xcd" + struct.pack("<H", len(body))
             + client.transform(body + struct.pack("<H", binascii.crc_hqx(body, 0))) + b"\xdc\xba")
    link.uart_tx.clear()
    link.serial_send(write)
    link.run(3_000_000)
    assert not link.uart_tx and not link.violations and not link.programs and not link.erases
    print("Serial: identity and logical reads (channels, names, settings, attributes, calibration, logo, "
          "holes) match flash; wrong sessions and writes are ignored.")

    # Fast scan: quiet channels are skipped on a quick probe instead of a 150 ms dwell.
    def scan_rate(fast):
        test = Radio(image, args.elf, fixture())
        test.run(43_000_000)
        if not fast:
            for key in ("menu", "3", "6", "menu", "f"):  # Scan speed: Normal
                test.press(key)
        for key in ("side1", "side1"):
            test.press(key)
        tunes = sum(1 for r, _ in test.trace if r == 0x38)
        start = test.ticks
        test.run(40_000_000)
        steps = sum(1 for r, _ in test.trace if r == 0x38) - tunes
        return steps / ((test.ticks - start) * 50e-6), test
    fast_rate, fast = scan_rate(True)
    normal_rate, _ = scan_rate(False)
    assert fast_rate >= 5 * normal_rate, (fast_rate, normal_rate)
    # Start a separate trace at scan entry so the comparison always starts
    # at the same channel, independent of the quiet throughput test.
    candidate = Radio(image, args.elf, fixture())
    candidate.run(43_000_000)
    candidate.press("side1")
    candidate.press("side1")
    candidate.signals = {14625000: 165}
    candidate.rssi_reads = 0
    candidate.acquiring.clear()
    candidate.run(60_000_000)
    assert candidate.frequency == 14625000 and candidate.speaker
    # A single probe (discard + sample) and the first full squelch poll.
    # Allow fewer reads if the signal arrived during an existing dwell.
    assert 1 <= candidate.acquiring[14625000] <= 3, candidate.acquiring
    assert 0 < candidate.rssi_reads <= 100, candidate.rssi_reads
    print(f"Fast scan acquisition and hold: {candidate.rssi_reads} RSSI reads.")
    check_scan_display(candidate, shots)
    fast.signals = {14625000: 165}
    fast.run(60_000_000)
    assert fast.frequency == 14625000 and fast.speaker, "fast scan missed a signal"
    print(f"Fast scan: {fast_rate:.0f} positions/s against {normal_rate:.1f} in Normal (emulated time); "
          "a signal still stops the scan.")

    # Sound: audio level, FM profile and noise gate reach the receiver.
    snd = Radio(image, args.elf, fixture())
    snd.run(43_000_000)
    assert snd.rf[0x48] == 0x3008 | 58 << 4 and snd.rf[0x55] == 0x3200, "default sound"
    for key in ("menu", "3", "7", "menu",            # Settings, Sound
                "1", "menu", "down", "down", "menu",  # Audio level 15 -> 13
                "2", "menu", "up", "up", "up", "menu",  # FM sound Flat -> Boost
                "4", "menu"):                         # Noise gate On
        snd.press(key)
    shots["sound"] = snd.screen()
    snd.run(5_000_000)
    assert snd.rf[0x48] == 0x3008 | 50 << 4, hex(snd.rf[0x48])
    assert (snd.rf[0x54], snd.rf[0x55]) == (0x8546, 0x3af0) and snd.rf[0x28] == 0x0b40
    assert not snd.violations
    print("Sound: audio level, FM profile and noise gate are applied to the receiver.")

    # Brightness: step 4 runs TIM7 and DMA channel 7 over a 4-of-32 duty table.
    dim = Radio(image, args.elf, fixture())
    dim.run(43_000_000)
    for key in ("menu", "3", "4", "menu", "down", "down", "down", "down", "down", "down", "menu"):
        dim.press(key)
    dim.run(3_000_000)
    duty = struct.unpack("<32I", dim.cpu.mem_read(dim.cpu_symbol("CW_BACKLIGHT_DUTY"), 128))
    assert duty == (1 << 8,) * 4 + (1 << 24,) * 28, duty
    tim7 = struct.unpack("<I", dim.cpu.mem_read(0x40001400, 4))[0]
    dma = struct.unpack("<4I", dim.cpu.mem_read(0x40020080, 16))
    assert tim7 & 1 and dma[0] & 1 and dma[1] == 32 and dma[2] == 0x50001418, (hex(tim7), dma)
    assert not dim.violations
    print("Brightness: step 4 drives the backlight from a 4-of-32 DMA duty table at 4 kHz.")

    # Auto off: after 1 min idle the panel turns off; the first key only wakes it.
    sleepy = Radio(image, args.elf, fixture())
    sleepy.run(43_000_000)
    for key in ("menu", "7", "4", "menu", "up", "menu", "exit"):  # Battery, Auto off: 1 min
        sleepy.press(key)
    home = sleepy.screen()
    for _ in range(330):  # 66 s in 200 ms steps
        sleepy.cvr = (sleepy.cvr - 9_600_000) & 0xFFFFFF
        sleepy.run(400_000)
    assert sleepy.lcd_commands[-1] == 0xAE and not sleepy.backlight_history[-1], "screen stayed on"
    assert sleepy.rf[0x37] == 0x1d00, "receiver not asleep"
    sleepy.press("menu")
    assert 0xAF in sleepy.lcd_commands, f"screen stayed off {[hex(c) for c in sleepy.lcd_commands[-8:]]}"
    assert sleepy.screen() == home, "wake key acted"
    sleepy.press("menu")
    assert sleepy.screen() != home, "second key did not act"
    assert not sleepy.violations
    print("Auto off: the panel and receiver sleep after 1 min idle; the first key only wakes the radio.")

    # Channel editing in Fusion's format, staged so a power cut cannot lose a sector.
    ed = Radio(image, args.elf, fixture())
    ed.run(43_000_000)
    for digit in "145650":
        ed.press(digit)
    ed.press("menu")
    for key in ("menu", "9", "menu", "2", "3"):  # Edit, Save as new, name "AD"
        ed.press(key)
    shots["edit_name"] = ed.screen()
    def finish(press):
        # A save is three staged sector rewrites: let the emulated flash work finish.
        ed.press(press)
        ed.run(60_000_000)
    finish("menu")
    shots["edit_saved"] = ed.screen()
    rec = bytes(ed.flash[0:16])
    assert rec[:4] == struct.pack("<I", 14565000) and ed.flash[0x4000:0x4003] == b"AD\0", rec
    assert ed.flash[0x8000:0x8002] == bytes([2, 25]), "attribute: band 2, all lists"
    assert ed.flash[0x15000:0x15010] == b"\xff" * 16, "staging intent left behind"
    for ch in (12, 20, 43, 61):  # neighbours untouched
        assert ed.flash[ch * 16:ch * 16 + 16] == fixture()[ch * 16:ch * 16 + 16]
    for key in ("2", "menu", "*", "*", "5"):  # Name: delete both, type "J"
        ed.press(key)
    finish("menu")
    assert ed.flash[0x4000:0x4002] == b"J\0", ed.flash[0x4000:0x4004]
    for key in ("3", "menu", "up"):  # Scan list: All -> Off
        ed.press(key)
    finish("menu")
    assert ed.flash[0x8001] == 0
    for key in ("4", "menu"):  # Delete, confirm
        ed.press(key)
    finish("menu")
    assert ed.flash[0x8000:0x8002] == b"\xff\xff" and ed.flash[0:16] == b"\xff" * 16
    assert ed.frequency == 14565000, "delete retuned"
    assert set(ed.edit_writes) <= {0x0000, 0x4000, 0x8000, 0x14000, 0x15000}, ed.edit_writes
    assert not ed.violations, ed.violations
    print("Channel edits: save with a multi-tap name, rename, scan list and delete write Fusion-format "
          "records through the staging sectors and leave other channels untouched.")

    check_stock(args, image)
    check_receive_apps(args, image, shots, idle)
    check_installed_apps(args, image, shots, idle)
    check_level3_apps(args, image, False)

    tone = Radio(image, args.elf, fixture())
    tone.run(43_000_000)
    here = tone.frequency
    tone.signals = {here: 165}
    tone.run(20_000_000)
    assert tone.speaker
    plain = tone.screen()
    tone.tones = {here: ((885 * 10000 + 4842) // 4843, 0x8000, 0)}  # 88.5 Hz
    # Detection needs several matching reads: allow up to 0.15 s of radio time.
    for _ in range(30):
        tone.run(1_000_000)
        if tone.screen() != plain:
            break
    shots["tone_ctcss"] = tone.screen()
    assert tone.speaker and shots["tone_ctcss"] != plain, "heard CTCSS tone not shown"
    word = golay(0o023)
    rotated = ((word >> 5) | (word << 18)) & 0x7FFFFF  # the chip can report any rotation
    tone.tones = {here: (0x8000, rotated >> 12, rotated & 0xFFF)}
    tone.run(20_000_000)
    shots["tone_dcs"] = tone.screen()
    assert shots["tone_dcs"] not in (plain, shots["tone_ctcss"]), "heard DCS code not shown"
    tone.signals = {}
    tone.run(20_000_000)
    tone.signals = {here: 165}
    tone.tones = {}
    tone.run(20_000_000)
    assert tone.screen() == plain, "tone outlived the signal"
    assert not tone.violations
    print("Heard CTCSS 88.5 and DCS 023 (rotated word) shown while receiving; cleared when the signal ends.")

    damaged = fixture()
    damaged[0x100000:0x100004] = b"FMP3"  # missing payload and CRC
    check_boot(damaged, 2)
    check_boot(None, 3)
    print("Damaged bank and missing flash both display NO STORAGE.")
    if args.backup:
        config = (args.backup / "active-config.bin").read_bytes()
        cal = (args.backup / "calibration-a.bin").read_bytes()
        if len(config) != 0xb000 or len(cal) != 512 or cal != (args.backup / "calibration-b.bin").read_bytes():
            sys.exit("Invalid backup size or mismatched calibration")
        # Logical export contains the active bank only. Map it to bank zero.
        private = bytearray(b"\xff" * 0x200000)
        private[:len(config)] = config
        private[0x10000:0x10200] = cal
        private[SETUP:SETUP + 16] = setup_record()
        check_boot(private, 0, config)
        print("Private backup matches the first Channels page.")

    if args.save:
        args.save.mkdir(parents=True, exist_ok=True)
        for name, pages in shots.items():
            with open(args.save / f"{name}.pbm", "wb") as out:
                out.write(b"P4\n128 64\n")
                grid = pixels(pages)
                for row in grid:
                    out.write(bytes(sum(row[x + b] << (7 - b) for b in range(8)) for x in range(0, 128, 8)))
    print(f"Native ClearWave booted: logo, home, channels, menu and controls match; keys, entry and stepping work; "
          f"SPI flash writes confined to the settings journal, edit staging and channel sectors, receive only, no internal flash writes; deepest stack {used} B of {free} B.")


def check_busy_tx_settings(image, elf, idle):
    """Edit on a continuously open UHF channel, then reboot without keying."""
    flash = fixture()
    flash[0xA001] = 1
    flash[0xA157] = 0x80  # Light on RX
    struct.pack_into("<H", flash, 0xA010, 20)  # 433.920 MHz
    busy = Radio(image, elf, flash, transmit=True)
    busy.signals[43392000] = 150
    busy.run(43_000_000)
    assert busy.speaker and busy.rf[0x78] == 0x4c42, "wrong UHF level 1 thresholds"
    for key in ("menu", "8", "1", "menu", "up", "up", "up", "menu",
                "2", "menu", "down", "menu", "4", "menu"):
        busy.press(key)
    limits = busy.screen()
    busy.press("1")
    band_power = busy.screen()
    busy.press("exit")
    idle(busy, 9)
    assert busy.speaker and not busy.programs and not busy.erases
    idle(busy, 2)
    assert busy.speaker and busy.programs == [JOURNAL[0]] and busy.erases == [JOURNAL[0]]
    restored = Radio(image, elf, bytearray(busy.flash), transmit=True)
    restored.signals = busy.signals.copy()  # same signal indicator on both screens
    restored.run(43_000_000)
    for key in ("menu", "8", "1"):
        restored.press(key)
    assert restored.screen() == band_power, "band or power lost on restart"
    restored.press("4")
    assert restored.screen() == limits, "legal limits lost on restart"
    assert not any(r.violations or r.keyups for r in (busy, restored))
    print("Band, power and legal limits survived a busy-channel restart with Light on RX.")


def check_squelch_edges(radio):
    # Both transitions can latch between two 50 ms polls. Leave the final
    # state stable so no later edge can hide a stuck audio gate.
    f = radio.frequency
    for level, interference, audible in (
        (60, (0, 0), False), (180, (0, 0), True),
        (180, (85, 0), False), (180, (0, 110), False), (180, (0, 0), True),
    ):
        radio.signals[f] = level
        radio.interference[f] = interference
        radio.update_squelch()
        radio.rf_irq |= 0x0c
        radio.run(16_000_000)
        assert (radio.rf[0x33] & 3) == (2 if audible else 0), "RX LED does not follow audio"
        assert radio.speaker == audible, ("coalesced squelch edges", level, interference, radio.sql)
    radio.interference.clear()


def check_cable_interlock(image, elf, modes, idle):
    """Simulate a cable pulling the PTT input low during a backup."""
    session = 0x76543210
    hello = lab_frame(0x0514, struct.pack("<I", session))
    read = lab_frame(0x051b, struct.pack("<HBBI", 0xb000, 128, 0, session))

    def configured(mode):
        r = Radio(image, elf, bytearray(modes), transmit=True)
        r.run(43_000_000)
        for key in ("menu", "8", "1", "menu", "up", "up", "up", "menu"):
            r.press(key)
        if mode:
            for key in ("6", "menu", *("up",) * mode, "menu"):
                r.press(key)
        else:
            r.press("exit")
        idle(r, 1)
        return r

    def send(r, frame, reply):
        r.uart_tx.clear()
        r.serial_send(frame)
        r.run(4_000_000)
        [(op, data)] = lab_replies(bytes(r.uart_tx))
        assert op == reply and not r.transmitting
        return data

    r = configured(0)
    # Noise while receiving cannot start either supported protocol.
    noise = configured(0)
    noise.ptt = True
    noise.serial_send(b"\0\xff\x80\x00\xfe")
    idle(noise, 1)
    assert noise.transmitting, "idle serial noise swallowed a normal PTT press"
    noise.ptt = False
    idle(noise, 1)
    assert not noise.transmitting and len(noise.keyups) == 1
    noise.serial_send(b"\x55")
    noise.ptt = True
    idle(noise, 1)
    assert not noise.transmitting and len(noise.keyups) == 1, "viewer prefix ignored"
    # PTT precedes the very first byte by a short glitch. Split the frame
    # so a guard waiting for CRC or a complete request would be too late.
    r.ptt = True
    r.run(1_000_000)
    r.serial_send(hello[:1])
    idle(r, 1)
    assert not r.keyups and not r.uart_tx
    assert send(r, hello[1:], 0x0515)[12:16] == b"\0B01"
    for speed in (1, 0):
        assert send(r, lab_frame(0x7c17, bytes([speed])), 0x7c98) == bytes([speed, 0, 0])
        assert r.cpu.mem_read(USART1+8, 4) == struct.pack("<I", 48_000_000 // (115200 if speed else 38400))
        for _ in range(2):
            r.ptt = False
            idle(r, 1)
            r.ptt = True
            assert send(r, read, 0x051c)[4:] == modes[0x10000:0x10080]
            idle(r, 1)
    idle(r, 7)
    assert not r.keyups, "held cable contact keyed during or after reads"
    r.ptt = False
    idle(r, 1)
    r.ptt = True
    idle(r, 1)
    assert r.transmitting, "fresh PTT after cable release refused"
    send(r, hello, 0x0515)
    assert not r.transmitting and len(r.keyups) == 1

    once = configured(1)
    once.ptt = True
    idle(once, 1)
    once.ptt = False
    idle(once, 1)
    assert once.transmitting
    send(once, hello, 0x0515)
    idle(once, 7)
    assert not once.transmitting and len(once.keyups) == 1, "OnePush stayed latched"

    voice = configured(2)
    assert voice.rf[0x3f] == 0x3c
    voice.rf_irq = 0x10
    send(voice, hello, 0x0515)
    idle(voice, 7)
    assert voice.rf[0x3f] == 0x0c and not voice.keyups, "VOX survived serial activity"
    assert not any(test.violations for test in (r, once, voice))
    print("Cable interlock passed: fragmented backup, fast reads, held PTT, OnePush, VOX and release.")


def check_transmit(args):
    """The transmit build, against a simulated dummy load. No real RF exists here."""
    image = args.image.read_bytes()
    flash = fixture()
    # Factory calibration for the 137 MHz band: Low, Mid and High sets.
    for band in (2, 3, 5, 6):  # 137, 174, 400 and 470 MHz calibration rows
        flash[0x100D0 + band * 16:0x100D0 + band * 16 + 9] = bytes([0x5f] * 3 + [0x69] * 3 + [0x87] * 3)

    def idle(test, seconds):
        for _ in range(int(seconds * 5)):
            test.cvr = (test.cvr - 9_600_000) & 0xFFFFFF
            test.run(800_000)

    check_stock(args, image)
    check_busy_tx_settings(image, args.elf, idle)
    check_receive_apps(args, image, {}, idle)
    check_installed_apps(args, image, {}, idle)
    check_level3_apps(args, image, True)

    def hold(test, seconds=1):
        test.ptt = True
        idle(test, seconds)

    def release(test):
        test.ptt = False
        idle(test, 1)

    def text_on(test):
        return test.screen()

    modes = bytearray(flash)
    struct.pack_into("<H", modes, 0x10158, 100)
    struct.pack_into("<H", modes, 0x10170, 50)
    check_cable_interlock(image, args.elf, modes, idle)
    talk = Radio(image, args.elf, modes, transmit=True)
    talk.run(43_000_000)
    for k in ("menu", "8", "menu", "up", "up", "up", "menu", "6", "menu", "up", "menu"):
        talk.press(k)
    idle(talk, 1)
    assert not talk.transmitting
    hold(talk)
    release(talk)
    assert talk.transmitting, "OnePush did not stay keyed"
    talk.key = "5"
    idle(talk, 1)
    assert talk.rf[0x70] == 0xc3c3 and talk.rf[0x71] == (770*1353245+65536)>>17
    assert talk.rf[0x72] == (1336*1353245+65536)>>17
    talk.key = None
    idle(talk, 1)
    assert talk.rf[0x70] == 0 and talk.transmitting
    hold(talk)
    release(talk)
    assert not talk.transmitting, "second PTT did not stop"
    for k in ("menu", "8", "6", "menu", "up", "menu"):
        talk.press(k)
    idle(talk, 1)
    assert talk.rf.get(0x3f) == 0x3c and not talk.transmitting, "VOX not armed (squelch events kept)"
    talk.signals[talk.frequency] = 150
    talk.rf_irq = 0x20  # voice stopped alongside a squelch event
    idle(talk, 1)
    assert talk.speaker and not talk.transmitting, "VOX swallowed the squelch event"
    talk.signals.clear()
    idle(talk, 1)
    assert not talk.speaker
    talk.rf_irq = 0x10
    idle(talk, 1)
    assert talk.transmitting, "VOX did not open"
    talk.rf_irq = 0x20
    idle(talk, 1)
    assert not talk.transmitting, "VOX did not close"
    talk.rf_irq = 0x10
    idle(talk, 12)
    assert not talk.transmitting and talk.rf.get(0x3f) == 0x0c, "VOX timeout did not disarm"
    for k in ("menu", "7", "4", "menu", "up", "menu", "exit"):
        talk.press(k)
    idle(talk, 66)
    assert talk.lcd_commands[-1] == 0xae, "expected auto off"
    keyups = len(talk.keyups)
    hold(talk)
    assert len(talk.keyups) == keyups, "PTT must only wake the radio"
    release(talk)
    hold(talk)
    assert talk.transmitting
    release(talk)
    assert not talk.transmitting
    assert not talk.violations
    print("OnePush edges, DTMF pair, simulated VOX events, timeout and disarm passed.")

    # Held at power-on: must be released before anything can happen.
    early = Radio(image, args.elf, bytearray(flash), transmit=True)
    early.ptt = True
    early.run(43_000_000)
    idle(early, 2)
    assert not early.keyups, "transmitted with PTT held at power-on"

    radio = Radio(image, args.elf, bytearray(flash), transmit=True)
    radio.run(43_000_000)
    home = radio.screen()
    for digit in "145500":
        radio.press(digit)
    radio.press("menu")
    assert radio.frequency == 14550000
    hold(radio)
    assert not radio.keyups and not radio.transmitting, "transmitted with no band chosen"
    no_band = radio.screen()
    release(radio)
    assert radio.screen() != no_band

    # M 8, Band row, choose Europe ham (third step from Receive only).
    for key in ("menu", "8", "1", "menu", "up", "up", "up", "menu"):  # Band: Europe ham
        radio.press(key)
    transmit_settings = radio.screen()
    radio.press("exit")
    hold(radio)
    assert radio.transmitting and not radio.speaker, "did not key up on 145.500 in Europe"
    # Mid: 3/4 of the factory Mid set (0x69) = 78; VHF (below 280 MHz) PA gain 0x08.
    assert radio.keyups == [(14550000, 78 << 8 | 0x80 | 0x08)], radio.keyups
    keyed = radio.screen()
    release(radio)
    assert not radio.transmitting and radio.rf.get(0x30) == 0xbff1, "did not return to receive"
    assert radio.frequency == 14550000

    # Time limit: one minute by default, then nothing until PTT is released.
    hold(radio, 63)
    assert not radio.transmitting and len(radio.keyups) == 2, "time limit not enforced"
    timed_out = radio.screen()
    hold(radio, 3)
    assert len(radio.keyups) == 2, "keyed up again without a release"
    release(radio)
    hold(radio)
    assert radio.transmitting and len(radio.keyups) == 3
    release(radio)

    # Outside the chosen band.
    for digit in "150000":
        radio.press(digit)
    radio.press("menu")
    hold(radio)
    assert not radio.transmitting and len(radio.keyups) == 3, "transmitted outside the band"
    out_of_band = radio.screen()
    release(radio)
    assert not radio.violations, radio.violations
    shots = {"tx_no_band": no_band, "tx_settings": transmit_settings, "tx_keyed": keyed,
             "tx_time_limit": timed_out, "tx_out_of_band": out_of_band}
    assert len({*shots.values(), home}) == 6, "transmit screens are not distinct"
    # Repeaters: shift, offset, tone squelch, transmitted codes and reverse.
    rep = bytearray(flash)

    def channel(ch, offset, rx, tx, direction, flags):
        rep[ch * 16 + 4:ch * 16 + 13] = struct.pack("<IBBBBB", offset, rx[1], tx[1], rx[0] | tx[0] << 4,
                                                  direction, flags)
    channel(12, 60000, (1, 8), (1, 8), 2, 0)    # RIDGE 145.525, -0.6 MHz, CTCSS 88.5 both ways
    channel(43, 60000, (2, 0), (1, 8), 1, 1)    # RIVER 146.250, +0.6 MHz, reversed: listen 146.850
    test = Radio(image, args.elf, rep, transmit=True)
    test.run(43_000_000)
    for key in ("menu", "8", "1", "menu", "up", "up", "menu", "exit"):  # USA ham
        test.press(key)
    for key in ("menu", "menu", "1", "3", "menu"):
        test.press(key)
    assert test.frequency == 14552500, test.frequency
    shots["repeater_home"] = test.screen()
    test.signals = {14552500: 165}
    idle(test, 1)
    assert not test.speaker, "tone squelch opened without the tone"
    test.tones = {14552500: ((885 * 10000 + 4842) // 4843, 0x8000, 0)}
    idle(test, 1)
    assert test.speaker, "tone squelch stayed closed with CTCSS 88.5"
    test.signals, test.tones = {}, {}
    idle(test, 1)
    hold(test)
    assert test.transmitting and test.keyups[-1][0] == 14492500, "did not transmit on the input"
    assert test.rf[0x51] == 0x9040 and test.rf[0x07] == (885 * 206488 + 50000) // 100000, "88.5 not sent"
    shots["tx_repeater"] = test.screen()
    release(test)
    assert test.frequency == 14552500 and not test.transmitting
    for key in ("menu", "menu", "4", "4", "menu"):
        test.press(key)
    assert test.frequency == 14685000, f"reverse should listen on 146.850, got {test.frequency}"
    shots["reversed_home"] = test.screen()
    mark = len(test.trace)
    hold(test)
    assert test.transmitting and test.keyups[-1][0] == 14625000, "reverse did not transmit on 146.250"
    word = 0x763813  # Golay word for DCS 023
    sent = [v for r, v in test.trace[mark:] if r == 0x08]
    assert test.rf[0x51] == 0xa033 and sent == [word & 0xFFF, 0x8000 | word >> 12], sent
    release(test)
    assert test.frequency == 14685000 and not test.violations, test.violations
    # Owner-relaxed restrictions: unlock all, and licence-free limits off.
    for digit in "700000":
        test.press(digit)
    test.press("menu")
    hold(test)
    assert not test.transmitting, "700 MHz allowed under USA ham"
    release(test)
    for key in ("menu", "8", "1", "menu", "down", "down", "down", "menu"):  # USA -> Unlock all
        test.press(key)
    shots["tx_unlock_all"] = test.screen()
    test.press("exit")
    hold(test)
    assert test.transmitting and test.keyups[-1][0] == 70000000, "unlock all did not allow 700 MHz"
    release(test)
    for key in ("menu", "8", "1", "menu", "down", "down", "menu", "2", "menu", "up", "menu", "exit"):  # PMR446, 5 W
        test.press(key)
    for digit in "446100":
        test.press(digit)
    test.press("menu")
    hold(test)
    low4 = 0x5f * 4 // 9
    assert test.keyups[-1] == (44610000, low4 << 8 | 0x80 | 0x22) and test.rf[0x43] == 0x4048, \
        f"PMR446 limit not applied: {test.keyups[-1]} {test.rf[0x43]:#x} {test.frequency} {test.transmitting}"
    release(test)
    for key in ("menu", "8", "4", "menu"):  # Legal limits switches Off
        test.press(key)
    shots["tx_limits_off"] = test.screen()
    test.press("exit")
    hold(test)
    assert test.keyups[-1] == (44610000, (0x87 + 24) << 8 | 0x80 | 0x22) and test.rf[0x43] == 0x3028, \
        "limits off did not allow full power"
    release(test)
    assert not test.violations, test.violations
    # Per-channel options, 1750 Hz and roger, on a fresh radio set to USA ham.
    opts = bytearray(flash)

    def add_channel(ch, name, freq, flags):
        struct.pack_into("<I10xBx", opts, ch * 16, freq, 4)
        opts[ch * 16 + 12] = flags
        opts[0x4000 + ch * 16:0x4000 + ch * 16 + len(name)] = name
        struct.pack_into("<H", opts, 0x8000 + ch * 2, 0x106)
    add_channel(70, b"LOWPWR", 14552500, 4 << 2 | 1 << 6)            # Low 4, locked
    add_channel(71, b"BUSY", 14560000, 1 << 5 | 1 << 6)              # busy lock
    add_channel(72, b"MURS", 15182000, 0)                            # transmit lock off
    opt = Radio(image, args.elf, opts, transmit=True)
    opt.run(43_000_000)
    for key in ("menu", "8", "1", "menu", "up", "up", "menu", "exit"):  # USA ham
        opt.press(key)

    def channel_no(ch):
        for key in ("menu", "menu", *str(ch + 1), "menu"):
            opt.press(key)
    channel_no(70)
    hold(opt)
    low4 = 0x5f * 4 // 8  # VHF Low 4 from the factory Low set
    assert opt.keyups[-1] == (14552500, low4 << 8 | 0x80 | 0x08), f"channel power ignored {opt.keyups[-1]}"
    # Lower side key with PTT: 1750 Hz replaces the microphone, then voice returns.
    opt.key = "side2"
    idle(opt, 1)
    assert opt.transmitting and opt.rf[0x30] == 0xc3fa and opt.rf[0x71] == (1750 * 1353245 + (1 << 16)) >> 17
    shots["tx_1750"] = opt.screen()
    opt.key = None
    idle(opt, 1)
    assert opt.transmitting and opt.rf[0x30] == 0xc1fe and opt.rf[0x70] == 0, "voice did not return"
    release(opt)
    channel_no(71)
    opt.signals = {14560000: 165}
    idle(opt, 1)
    before = len(opt.keyups)
    hold(opt)
    assert len(opt.keyups) == before and not opt.transmitting, "busy lock ignored"
    shots["tx_busy"] = opt.screen()
    release(opt)
    opt.signals = {}
    idle(opt, 1)
    hold(opt)
    assert opt.transmitting, "busy lock did not release when the channel went quiet"
    release(opt)
    channel_no(72)
    hold(opt)
    assert opt.transmitting and opt.keyups[-1][0] == 15182000, "transmit lock off not honoured"
    release(opt)
    for digit in "151820":  # the same frequency typed: locked, so the band plan applies
        opt.press(digit)
    opt.press("menu")
    hold(opt)
    assert not opt.transmitting, "typed frequency bypassed the band plan"
    release(opt)
    # Roger beep: both tones go out before the PA bias drops.
    for key in ("menu", "8", "5", "menu", "exit"):
        opt.press(key)
    channel_no(70)
    for _ in range(3):
        opt.signals = {14552500: 180}
        idle(opt, 1)
        assert opt.speaker and opt.rf[0x33] & 3 == 2, "receiver did not reopen between calls"
        hold(opt)
        assert opt.transmitting and not opt.speaker
        assert opt.rf[0x33] & 3 == 1, "TX LED should be red"
        assert opt.rf[0x30] == 0xc1fe and opt.rf[0x50] == 0x3b18 and opt.rf[0x40] == 0x3516
        opt.signals.clear()
        mark = len(opt.trace)
        release(opt)
        tail = opt.trace[mark:]
        tones = [v for r, v in tail if r == 0x71]
        word = lambda hz: (hz * 1353245 + (1 << 16)) >> 17
        assert tones == [word(1540), word(1310)], tones
        assert [i for i, (r, v) in enumerate(tail) if r == 0x71][-1] < tail.index((0x36, 0)), "roger after PA off"
    assert not opt.violations, opt.violations
    print("Channel options: Low 4 overrides the global power; busy lock refuses while a signal is heard; "
          "transmit lock off allows MURS outside USA ham; 1750 Hz with the lower side key; roger before unkey.")
    print("Owner choices: unlock all transmits on 700 MHz; PMR446 is held to 0.5 W narrow until Legal limits "
          "is turned off, then 5 W wide.")
    print("Repeaters: -0.6 MHz with CTCSS 88.5 transmits on 144.925 with the tone; tone squelch opens only "
          "on 88.5; a reversed +0.6 MHz channel listens on 146.850 and sends DCS 023 on 146.250.")
    if args.save:
        args.save.mkdir(parents=True, exist_ok=True)
        for name, pages in shots.items():
            with open(args.save / f"{name}.pbm", "wb") as out:
                out.write(b"P4\n128 64\n")
                grid = pixels(pages)
                for row in grid:
                    out.write(bytes(sum(row[x + b] << (7 - b) for b in range(8)) for x in range(0, 128, 8)))
    print("Transmit build (simulated dummy load): no TX before a band is chosen, with PTT held at power-on, "
          "outside the band or past the 1 min limit; calibrated Mid bias on 145.500; PA after the link, "
          "bias off before PA off, back to receive on release.")


if __name__ == "__main__":
    main()
