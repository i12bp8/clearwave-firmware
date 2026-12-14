# Copyright 2026 i12bp8
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <http://www.gnu.org/licenses/>.

"""Quansheng UV-K5 V3 running ClearWave firmware.

Written from ClearWave's own protocol and storage code (firmware/core/src/
serial.rs, firmware/storage/src, firmware/ui/src/chirp.rs). See
tools/chirp-driver/README.md in the ClearWave repository for its provenance.

The radio answers a hello with the identity "ClearWave n1" and serves its
active configuration bank as a logical map of 0xA178 bytes: channel
records, names, attributes, scan-list names, VFO records and settings.
Calibration lives outside that map and is never read or written here.
"""

import binascii
import logging
import struct
import time

from chirp import bitwise
from chirp import chirp_common
from chirp import directory
from chirp import errors
from chirp import memmap
from chirp.settings import RadioSetting
from chirp.settings import RadioSettingGroup
from chirp.settings import RadioSettings
from chirp.settings import RadioSettingValueBoolean
from chirp.settings import RadioSettingValueInteger
from chirp.settings import RadioSettingValueList
from chirp.settings import RadioSettingValueString

LOG = logging.getLogger(__name__)

CHANNELS = 1024
MEM_SIZE = 0xA178
BLOCK = 0x80
# Copies of one block sent before an upload gives up.
SENDS = 4
IDENTITY = b"ClearWave n1"

MEM_FORMAT = """
struct record {
  ul32 freq;
  ul32 offset;
  u8 rx_code;
  u8 tx_code;
  u8 tx_kind:4,
     rx_kind:4;
  u8 modulation:4,
     shift:4;
  u8 flag7:1,
     tx_lock:1,
     busy_lock:1,
     power:3,
     narrow:1,
     reverse:1;
  u8 byte13;
  u8 step;
  u8 byte15;
};

struct record channel[1024];

struct {
  char name[10];
  u8 pad[6];
} names[1024];

struct {
  u8 no_scan:1,
     flags:4,
     band:3;
  u8 scan_list;
} attr[1024];

#seekto 0x880E;
struct {
  char name[3];
  u8 end;
} list_names[24];

#seekto 0xA000;
struct {
  u8 am_profile:4,
     fm_profile:4;
  u8 squelch;
} audio;

#seekto 0xA008;
struct {
  u8 minimum:4,
     brightness:4;
} light;

#seekto 0xA00B;
struct {
  u8 battery_save;
  u8 dual_watch;
  u8 backlight;
  u8 nfm_keep:5,
     nfm_fusion:1,
     narrower:1,
     nfm_low:1;
} general;

#seekto 0xA0AD;
struct {
  u8 scan_resume;
  u8 auto_lock;
} timers;

#seekto 0xA0C4;
u8 battery_type;

#seekto 0xA157;
struct {
  u8 light_rx:1,
     keep_a:3,
     battery_text:2,
     keep_b:2;
} display;

#seekto 0xA15C;
struct {
  u8 auto_off:7,
     keep:1;
} power_off;

struct {
  u8 keep:3,
     invert:1,
     contrast:4;
} screen;

#seekto 0xA15F;
struct {
  u8 keep_a:6,
     normal_scan:1,
     keep_b:1;
} scan;
"""

# The obfuscation applied to every frame body.
MASK = bytes([0x16, 0x6C, 0x14, 0xE6, 0x2E, 0x91, 0x0D, 0x40,
              0x21, 0x35, 0xD5, 0x40, 0x13, 0x03, 0xE9, 0x80])

OP_HELLO, OP_HELLO_REPLY = 0x0514, 0x0515
OP_READ, OP_READ_REPLY = 0x051B, 0x051C
OP_WRITE, OP_WRITE_REPLY = 0x051D, 0x051E
OP_RESET = 0x05DD

# Bands in ClearWave's numbering, in Hz. Attributes store the index.
BANDS = [(18000000, 108000000), (108000000, 137000000),
         (137000000, 174000000), (174000000, 350000000),
         (350000000, 400000000), (400000000, 470000000),
         (470000000, 1300000000)]
AIRBAND = BANDS[1]
# The import check on the radio: 1.8 MHz to 1300 MHz in 10 Hz units.
RADIO_FREQ_10HZ = (1800000, 130000000)

# The stored step index, in kHz.
STEPS = [2.5, 5.0, 6.25, 10.0, 12.5, 25.0, 8.33, 0.01, 0.05, 0.1, 0.25,
         0.5, 1.0, 1.25, 9.0, 15.0, 20.0, 30.0, 50.0, 100.0, 125.0, 200.0,
         250.0, 500.0]

TONES = [67.0, 69.3, 71.9, 74.4, 77.0, 79.7, 82.5, 85.4, 88.5, 91.5, 94.8,
         97.4, 100.0, 103.5, 107.2, 110.9, 114.8, 118.8, 123.0, 127.3,
         131.8, 136.5, 141.3, 146.2, 151.4, 156.7, 159.8, 162.2, 165.5,
         167.9, 171.3, 173.8, 177.3, 179.9, 183.5, 186.2, 189.9, 192.8,
         196.6, 199.5, 203.5, 206.5, 210.7, 218.1, 225.7, 229.1, 233.6,
         241.8, 250.3, 254.1]

DCS = [23, 25, 26, 31, 32, 36, 43, 47, 51, 53, 54, 65, 71, 72, 73, 74, 114,
       115, 116, 122, 125, 131, 132, 134, 143, 145, 152, 155, 156, 162, 165,
       172, 174, 205, 212, 223, 225, 226, 243, 244, 245, 246, 251, 252, 255,
       261, 263, 265, 266, 271, 274, 306, 311, 315, 325, 331, 332, 343, 346,
       351, 356, 364, 365, 371, 411, 412, 413, 423, 431, 432, 445, 446, 452,
       454, 455, 462, 464, 465, 466, 503, 506, 516, 523, 526, 532, 546, 565,
       606, 612, 624, 627, 631, 632, 654, 662, 664, 703, 712, 723, 731, 732,
       734, 743, 754]

# Per-channel power 1..7. A stored 0 uses the radio's own power setting.
POWER_LEVELS = [chirp_common.PowerLevel("20 mW", watts=0.02),
                chirp_common.PowerLevel("125 mW", watts=0.125),
                chirp_common.PowerLevel("250 mW", watts=0.25),
                chirp_common.PowerLevel("0.5 W", watts=0.5),
                chirp_common.PowerLevel("1 W", watts=1.0),
                chirp_common.PowerLevel("2 W", watts=2.0),
                chirp_common.PowerLevel("5 W", watts=5.0)]

MODES = ["FM", "NFM", "AM", "NAM", "USB"]
SCAN_LISTS = ["Off"] + ["%d" % n for n in range(1, 25)] + ["All"]

SAVERS = ["Off", "Low (1:1)", "Medium (1:2)", "High (1:3)", "Max (1:4)"]
AUTO_OFF = [0, 1, 5, 10, 30, 60, 120]
PACKS = ["1600 mAh", "2200 mAh", "3500 mAh", "1400 mAh", "2500 mAh"]
BATTERY_TEXT = ["Icon", "Voltage", "Percent"]
FM_PROFILES = ["Flat", "Clean", "Mid", "Boost", "Max"]
AM_PROFILES = ["Sharp", "Stock", "Open"]
LIST_CHARS = chirp_common.CHARSET_UPPER_NUMERIC + "-+/ "


def _seconds(seconds):
    if seconds >= 60 and seconds % 60 == 0:
        return "%d min" % (seconds // 60)
    return "%d s" % seconds


BACKLIGHT = ["Off"] + [_seconds(5 * n) for n in range(1, 61)] + ["Always"]
AUTO_LOCK = ["Off"] + [_seconds(15 * n) for n in range(1, 41)]
SCAN_RESUME = (["Stop"] +
               ["Carrier + %g s" % (n / 4) for n in range(1, 81)] +
               ["Timer %d s" % (5 * n) for n in range(1, 25)])


def _crc16(data):
    return binascii.crc_hqx(data, 0)


def _frame(opcode, payload):
    body = struct.pack("<HH", opcode, len(payload)) + payload
    if len(body) % 2:
        body += b"\x00"
    plain = body + struct.pack("<H", _crc16(body))
    masked = bytes(b ^ MASK[i % 16] for i, b in enumerate(plain))
    return b"\xAB\xCD" + struct.pack("<H", len(body)) + masked + b"\xDC\xBA"


def _read_exact(pipe, count, deadline):
    data = b""
    while len(data) < count:
        chunk = pipe.read(count - len(data))
        if chunk:
            data += chunk
        elif time.monotonic() > deadline:
            break
    return data


def _receive(pipe, expect, wait=10.0):
    """Read one reply frame. Skips stray bytes before the start marker."""
    deadline = time.monotonic() + wait
    window = b""
    for _ in range(1024):
        byte = _read_exact(pipe, 1, deadline)
        if not byte:
            break
        window = (window + byte)[-2:]
        if window == b"\xAB\xCD":
            break
    else:
        raise errors.RadioError("No reply from the radio")
    if window != b"\xAB\xCD":
        raise errors.RadioError("No reply from the radio")
    head = _read_exact(pipe, 2, deadline)
    if len(head) != 2:
        raise errors.RadioError("Short reply from the radio")
    length = struct.unpack("<H", head)[0]
    rest = _read_exact(pipe, length + 4, deadline)
    if len(rest) != length + 4 or rest[-2:] != b"\xDC\xBA" or length < 4:
        raise errors.RadioError("Damaged reply from the radio")
    plain = bytes(b ^ MASK[i % 16] for i, b in enumerate(rest[:length]))
    opcode, size = struct.unpack("<HH", plain[:4])
    if opcode != expect or size > length - 4:
        raise errors.RadioError("Unexpected reply 0x%04X from the radio" %
                                opcode)
    return plain[4:4 + size]


def _send(pipe, opcode, payload=b""):
    pipe.write(_frame(opcode, payload))


def _hello(radio):
    """Start a session and check that the radio runs ClearWave."""
    pipe = radio.pipe
    flush = getattr(pipe, "reset_input_buffer", None)
    if flush:
        flush()
    session = int(time.time()) & 0xFFFFFFFF
    _send(pipe, OP_HELLO, struct.pack("<I", session))
    reply = _receive(pipe, OP_HELLO_REPLY)
    firmware = reply[:16].split(b"\x00")[0]
    radio.FIRMWARE_VERSION = firmware.decode("ascii", "replace")
    LOG.info("Radio firmware: %s", radio.FIRMWARE_VERSION)
    if firmware == b"ClearWave s1":
        raise errors.RadioError(
            "This ClearWave radio still has the stock memory layout. "
            "Finish the welcome setup on the radio first.")
    if firmware != IDENTITY:
        raise errors.RadioError(
            "The radio reports %r, not %s. Use the driver for its "
            "firmware." % (radio.FIRMWARE_VERSION, IDENTITY.decode()))
    return session


def _read_block(pipe, session, offset, size):
    _send(pipe, OP_READ, struct.pack("<HBBI", offset, size, 0, session))
    reply = _receive(pipe, OP_READ_REPLY)
    if len(reply) != 4 + size or struct.unpack("<HB", reply[:3]) != (
            offset, size):
        raise errors.RadioError("Wrong block at 0x%04X" % offset)
    return reply[4:]


def _read_range(radio, session, start, end, status=None):
    data = b""
    for offset in range(start, end, BLOCK):
        data += _read_block(radio.pipe, session, offset,
                            min(BLOCK, end - offset))
        if status:
            status.cur = offset + BLOCK
            radio.status_fn(status)
    return data


def _check_records(image, current, start):
    """Refuse an upload the radio would stop halfway. Mirrors its checks:
    a changed record needs a frequency from 1.8 to 1300 MHz and may not
    clear the TX lock of a stored channel."""
    for at in range(0, len(current), 16):
        new = image[start + at:start + at + 16]
        old = current[at:at + 16]
        if new == old or new == b"\xFF" * 16:
            continue
        where = ("Channel %d" % (at // 16 + 1) if start == 0
                 else "VFO record %d" % (at // 16 + 1))
        if old != b"\xFF" * 16 and old[12] & 0x40 and not new[12] & 0x40:
            raise errors.RadioError(
                "%s: the radio keeps this channel's TX lock. Unlock it on "
                "the radio, or download again before editing." % where)
        freq = struct.unpack("<I", new[:4])[0]
        if not RADIO_FREQ_10HZ[0] <= freq <= RADIO_FREQ_10HZ[1]:
            raise errors.RadioError("%s: frequency out of range" % where)


def do_download(radio):
    status = chirp_common.Status()
    status.msg = "Downloading from radio"
    status.max = MEM_SIZE
    session = _hello(radio)
    data = _read_range(radio, session, 0, MEM_SIZE, status)
    return memmap.MemoryMapBytes(data)


def do_upload(radio):
    session = _hello(radio)
    image = radio.get_mmap().get_packed()
    if len(image) != MEM_SIZE:
        raise errors.RadioError("This image is not from a ClearWave radio")
    status = chirp_common.Status()
    status.msg = "Checking radio"
    status.max = 0x4000 + 0xE0
    # Check every changed record before the first write, so a refused
    # channel cannot leave half an upload on the radio.
    _check_records(image, _read_range(radio, session, 0, 0x4000, status), 0)
    _check_records(image, _read_range(radio, session, 0x9000, 0x90E0), 0x9000)

    # The first write after a fresh hello opens the radio's import.
    session = _hello(radio)
    status.msg = "Uploading to radio"
    status.max = MEM_SIZE
    for offset in range(0, MEM_SIZE, BLOCK):
        block = image[offset:offset + BLOCK]
        header = struct.pack("<HBBI", offset, len(block), 1, session)
        # The last acknowledgement waits for the radio's settings save.
        last = offset + BLOCK >= MEM_SIZE
        # The programming cable occasionally loses a frame: the radio keeps
        # waiting for this block. Send it again a few times. A block the
        # radio refused has already stopped its import, so a copy gets no
        # reply either and the upload still ends here.
        for attempt in range(1, SENDS + 1):
            _send(radio.pipe, OP_WRITE, header + block)
            try:
                reply = _receive(radio.pipe, OP_WRITE_REPLY,
                                 20.0 if last else 10.0)
                break
            except errors.RadioError:
                if attempt == SENDS:
                    raise errors.RadioError(
                        "No reply at 0x%04X. Restart the radio before "
                        "trying again." % offset)
                LOG.warning("No reply at 0x%04X, sending it again", offset)
                time.sleep(0.5)
                flush = getattr(radio.pipe, "reset_input_buffer", None)
                if flush:
                    flush()
        if struct.unpack("<H", reply[:2])[0] != offset:
            raise errors.RadioError("Wrong acknowledgement at 0x%04X" %
                                    offset)
        status.cur = offset + len(block)
        radio.status_fn(status)
    _send(radio.pipe, OP_RESET)


def _list_index(options, value, default=0):
    return value if 0 <= value < len(options) else default


@directory.register
class ClearWaveUVK5V3Radio(chirp_common.CloneModeRadio):
    """Quansheng UV-K5 V3 with ClearWave firmware"""
    VENDOR = "Quansheng"
    MODEL = "UV-K5 V3"
    VARIANT = "ClearWave"
    BAUD_RATE = 38400
    NEEDS_COMPAT_SERIAL = False
    FIRMWARE_VERSION = ""

    @classmethod
    def get_prompts(cls):
        rp = chirp_common.RadioPrompts()
        rp.experimental = (
            "This driver is new. Download from the radio first and upload "
            "only images downloaded from the same radio.")
        rp.pre_download = (
            "1. Turn the radio on normally.\n"
            "2. Connect the programming cable.\n"
            "3. Press OK. The radio needs no key press.")
        rp.pre_upload = (
            "1. Turn the radio on normally.\n"
            "2. Connect the programming cable.\n"
            "3. Press OK. The radio shows Cable import, writes the blocks "
            "and restarts. Transmit settings stay as set on the radio.")
        return rp

    def get_features(self):
        rf = chirp_common.RadioFeatures()
        rf.memory_bounds = (1, CHANNELS)
        rf.has_settings = True
        rf.has_bank = False
        rf.has_comment = False
        rf.has_ctone = True
        rf.has_cross = True
        rf.has_rx_dtcs = True
        rf.has_dtcs_polarity = True
        rf.has_tuning_step = True
        rf.has_nostep_tuning = True
        rf.can_odd_split = False
        rf.valid_bands = [(BANDS[0][0], BANDS[-1][1])]
        rf.valid_modes = list(MODES)
        rf.valid_duplexes = ["", "+", "-"]
        rf.valid_tuning_steps = list(STEPS)
        rf.valid_power_levels = list(POWER_LEVELS)
        rf.valid_skips = ["", "S"]
        rf.valid_name_length = 10
        rf.valid_characters = chirp_common.CHARSET_ASCII
        rf.valid_tones = list(TONES)
        rf.valid_dtcs_codes = list(DCS)
        rf.valid_tmodes = ["", "Tone", "TSQL", "DTCS", "Cross"]
        rf.valid_cross_modes = ["Tone->Tone", "Tone->DTCS", "DTCS->Tone",
                                "->Tone", "->DTCS", "DTCS->", "DTCS->DTCS"]
        return rf

    def sync_in(self):
        try:
            self._mmap = do_download(self)
        except errors.RadioError:
            raise
        except Exception as e:
            LOG.exception("Download failed")
            raise errors.RadioError("Failed to download: %s" % e)
        self.process_mmap()

    def sync_out(self):
        try:
            do_upload(self)
        except errors.RadioError:
            raise
        except Exception as e:
            LOG.exception("Upload failed")
            raise errors.RadioError("Failed to upload: %s" % e)

    def process_mmap(self):
        self._memobj = bitwise.parse(MEM_FORMAT, self._mmap)

    def get_raw_memory(self, number):
        return repr(self._memobj.channel[number - 1])

    def _used(self, index):
        attr = self._memobj.attr[index]
        raw = self._memobj.channel[index].get_raw()
        freq = struct.unpack("<I", raw[:4])[0]
        return (attr.get_raw() != b"\xFF\xFF" and attr.band != 7 and
                freq not in (0, 0xFFFFFFFF))

    def get_memory(self, number):
        mem = chirp_common.Memory(number)
        index = number - 1
        if not self._used(index):
            mem.empty = True
            return mem
        rec = self._memobj.channel[index]
        attr = self._memobj.attr[index]
        flags = rec.get_raw()[12]

        mem.freq = int(rec.freq) * 10
        mem.offset = int(rec.offset) * 10
        if mem.offset in (0, 0xFFFFFFFF * 10):
            mem.offset = 0
        else:
            mem.duplex = {1: "+", 2: "-"}.get(int(rec.shift), "")
        narrow = flags != 0xFF and bool(rec.narrow)
        modulation = int(rec.modulation)
        if modulation == 1:
            mem.mode = "NAM" if narrow else "AM"
        elif modulation == 2:
            mem.mode = "USB"
        else:
            mem.mode = "NFM" if narrow else "FM"
        step = int(rec.step)
        mem.tuning_step = STEPS[step] if step < len(STEPS) else 12.5

        def code(kind, index):
            if kind == 1 and index < len(TONES):
                return "Tone", TONES[index], None
            if kind in (2, 3) and index < len(DCS):
                return "DTCS", DCS[index], "R" if kind == 3 else "N"
            return "", None, None

        chirp_common.split_tone_decode(
            mem, code(int(rec.tx_kind), int(rec.tx_code)),
            code(int(rec.rx_kind), int(rec.rx_code)))

        mem.name = ""
        for char in str(self._memobj.names[index].name):
            if not 32 <= ord(char) <= 126:
                break
            mem.name += char
        mem.name = mem.name.rstrip()

        if flags == 0xFF:
            power, busy, locked, reverse = 1, False, True, False
        else:
            power, busy = int(rec.power), bool(rec.busy_lock)
            locked, reverse = bool(rec.tx_lock), bool(rec.reverse)
        mem.power = POWER_LEVELS[power - 1] if 1 <= power <= 7 else None
        mem.skip = "S" if attr.no_scan else ""

        mem.extra = RadioSettingGroup("extra", "Extra")
        setting = RadioSetting("scan_list", "Scan list", RadioSettingValueList(
            SCAN_LISTS, current_index=_list_index(
                SCAN_LISTS, int(attr.scan_list))))
        mem.extra.append(setting)
        mem.extra.append(RadioSetting("busy_lock", "Busy channel lockout",
                                      RadioSettingValueBoolean(busy)))
        mem.extra.append(RadioSetting("reverse", "Reverse",
                                      RadioSettingValueBoolean(reverse)))
        lock = RadioSettingValueBoolean(locked)
        lock.set_mutable(False)
        mem.extra.append(RadioSetting("tx_lock", "TX lock (band plan)",
                                      lock))
        return mem

    def validate_memory(self, mem):
        msgs = super().validate_memory(mem)
        if mem.freq % 10 or mem.offset % 10:
            msgs.append(chirp_common.ValidationError(
                "Frequencies are stored in 10 Hz steps"))
        return msgs

    def set_memory(self, mem):
        index = mem.number - 1
        rec = self._memobj.channel[index]
        attr = self._memobj.attr[index]
        name = self._memobj.names[index]
        if mem.empty:
            rec.set_raw(b"\xFF" * 16)
            name.set_raw(b"\xFF" * 16)
            attr.set_raw(b"\xFF\xFF")
            return

        used = self._used(index)
        old = rec.get_raw()
        if not used or old[12] == 0xFF:
            rec.set_raw(b"\x00" * 16)

        rec.freq = mem.freq // 10
        shift = {"+": 1, "-": 2}.get(mem.duplex, 0)
        rec.offset = mem.offset // 10 if shift else 0
        rec.shift = shift if mem.offset else 0
        rec.modulation = {"AM": 1, "NAM": 1, "USB": 2}.get(mem.mode, 0)
        rec.narrow = mem.mode in ("NFM", "NAM")
        rec.step = (STEPS.index(mem.tuning_step)
                    if mem.tuning_step in STEPS else STEPS.index(12.5))

        (txmode, txval, txpol), (rxmode, rxval, rxpol) = \
            chirp_common.split_tone_encode(mem)

        def code(mode, value, polarity):
            if mode == "Tone":
                return 1, TONES.index(value)
            if mode == "DTCS":
                return (3 if polarity == "R" else 2), DCS.index(value)
            return 0, 0

        rec.tx_kind, rec.tx_code = code(txmode, txval, txpol)
        rec.rx_kind, rec.rx_code = code(rxmode, rxval, rxpol)

        rec.power = (POWER_LEVELS.index(mem.power) + 1
                     if mem.power in POWER_LEVELS else 0)
        extra = {s.get_name(): s.value for s in mem.extra}
        if "busy_lock" in extra:
            rec.busy_lock = bool(extra["busy_lock"])
        if "reverse" in extra:
            rec.reverse = bool(extra["reverse"])

        # The driver never creates or moves a transmit frequency without
        # the channel's TX lock, and always locks airband. A channel the
        # owner unlocked on the radio stays unlocked while its transmit
        # frequency (frequency, shift, offset, reverse) is unchanged.
        new = rec.get_raw()
        same_tx = (used and old[:8] == new[:8] and
                   old[11] & 15 == new[11] & 15 and old[12] & 1 == new[12] & 1)
        airband = AIRBAND[0] <= mem.freq < AIRBAND[1]
        rec.tx_lock = not (same_tx and old[12] != 0xFF and
                           not old[12] & 0x40 and not airband)

        name.set_raw(mem.name[:10].encode("ascii", "replace").ljust(16, b"\0"))

        band = next(i for i, (lo, hi) in enumerate(BANDS)
                    if lo <= mem.freq < hi)
        scan_list = 25 if not used else int(attr.scan_list)
        if "scan_list" in extra:
            scan_list = SCAN_LISTS.index(str(extra["scan_list"]))
        attr.set_raw(bytes([band | (0x80 if mem.skip == "S" else 0),
                            min(scan_list, 25)]))

    def get_settings(self):
        m = self._memobj
        basic = RadioSettingGroup("basic", "Basic")
        display = RadioSettingGroup("display", "Display")
        scan = RadioSettingGroup("scan", "Scan")
        battery = RadioSettingGroup("battery", "Battery")
        lists = RadioSettingGroup("lists", "Scan list names")
        group = RadioSettings(basic, display, scan, battery, lists)

        def choice(parent, key, label, options, index):
            parent.append(RadioSetting(key, label, RadioSettingValueList(
                options, current_index=_list_index(options, index))))

        def flag(parent, key, label, value):
            parent.append(RadioSetting(key, label,
                                       RadioSettingValueBoolean(value)))

        def number(parent, key, label, lo, hi, value):
            value = value if lo <= value <= hi else lo
            parent.append(RadioSetting(key, label, RadioSettingValueInteger(
                lo, hi, value)))

        number(basic, "squelch", "Squelch", 0, 9, int(m.audio.squelch))
        choice(basic, "dual_watch", "Watch", ["Single", "Dual"],
               min(int(m.general.dual_watch), 1))
        choice(basic, "fm_profile", "FM sound profile", FM_PROFILES,
               int(m.audio.fm_profile))
        choice(basic, "am_profile", "AM sound profile", AM_PROFILES,
               int(m.audio.am_profile))
        flag(basic, "narrower", "Narrow FM receive filter",
             bool(m.general.narrower))
        choice(basic, "auto_lock", "Auto keypad lock", AUTO_LOCK,
               int(m.timers.auto_lock))

        choice(display, "backlight", "Backlight time", BACKLIGHT,
               int(m.general.backlight))
        number(display, "brightness", "Brightness", 1, 10,
               max(1, int(m.light.brightness)))
        flag(display, "light_rx", "Backlight on receive",
             bool(m.display.light_rx))
        flag(display, "invert", "Inverted screen", bool(m.screen.invert))
        number(display, "contrast", "LCD contrast", 1, 15,
               int(m.screen.contrast))

        resume = int(m.timers.scan_resume)
        choice(scan, "scan_resume", "Scan resume", SCAN_RESUME,
               resume if resume <= 104 else 14)
        choice(scan, "scan_speed", "Scan speed", ["Fast", "Normal"],
               int(m.scan.normal_scan))

        choice(battery, "battery_save", "Battery saver", SAVERS,
               min(int(m.general.battery_save), 4))
        minutes = int(m.power_off.auto_off)
        choice(battery, "auto_off", "Auto off",
               ["Off"] + ["%d min" % n for n in AUTO_OFF[1:]],
               max(i for i, n in enumerate(AUTO_OFF) if n <= minutes))
        choice(battery, "battery_type", "Battery pack", PACKS,
               int(m.battery_type))
        choice(battery, "battery_text", "Home battery readout", BATTERY_TEXT,
               int(m.display.battery_text))

        for i, entry in enumerate(m.list_names):
            text = ""
            for char in str(entry.name):
                if char not in LIST_CHARS:
                    break
                text += char
            lists.append(RadioSetting(
                "list_name_%d" % (i + 1), "List %d" % (i + 1),
                RadioSettingValueString(0, 3, text, autopad=False,
                                        charset=LIST_CHARS)))
        return group

    def set_settings(self, settings):
        m = self._memobj
        for group in settings:
            for element in group:
                self._apply_setting(m, element.get_name(), element.value)

    @staticmethod
    def _apply_setting(m, key, value):
        index = value.get_options().index(str(value)) \
            if isinstance(value, RadioSettingValueList) else None
        if key == "squelch":
            m.audio.squelch = int(value)
        elif key == "dual_watch":
            m.general.dual_watch = index
        elif key == "fm_profile":
            m.audio.fm_profile = index
        elif key == "am_profile":
            m.audio.am_profile = index
        elif key == "narrower":
            m.general.narrower = bool(value)
            m.general.nfm_fusion = 0
        elif key == "auto_lock":
            m.timers.auto_lock = index
        elif key == "backlight":
            m.general.backlight = index
        elif key == "brightness":
            m.light.brightness = int(value)
        elif key == "light_rx":
            m.display.light_rx = bool(value)
        elif key == "invert":
            m.screen.invert = bool(value)
        elif key == "contrast":
            m.screen.contrast = int(value)
        elif key == "scan_resume":
            m.timers.scan_resume = index
        elif key == "scan_speed":
            m.scan.normal_scan = index
        elif key == "battery_save":
            m.general.battery_save = index
        elif key == "auto_off":
            m.power_off.auto_off = AUTO_OFF[index]
        elif key == "battery_type":
            m.battery_type = index
        elif key == "battery_text":
            m.display.battery_text = index
        elif key.startswith("list_name_"):
            entry = m.list_names[int(key[10:]) - 1]
            text = str(value).rstrip()[:3]
            entry.set_raw(text.encode("ascii").ljust(4, b"\0"))
        else:
            LOG.warning("Unknown setting %s", key)
