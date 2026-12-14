# SPDX-License-Identifier: Apache-2.0
"""The cable checker stays read-only and decodes the firmware's status report."""
import struct
import sys
from pathlib import Path
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import radio_check  # noqa: E402


class RadioCheckTests(unittest.TestCase):
    def test_only_read_only_requests_can_be_framed(self):
        radio_check.frame(0x7C1A)
        radio_check.frame(0x0514, b"\0" * 4)
        radio_check.frame(0x051B, b"\0" * 8)
        for opcode, payload in ((0x051D, b"\0" * 136), (0x7C01, b"\6" + b"\0" * 15),
                                (0x7C10, b"\0" * 64), (0x7C14, b"\0" * 17), (0x7C1A, b"\0")):
            with self.assertRaises(ValueError):
                radio_check.frame(opcode, payload)

    def test_frame_round_trip(self):
        raw = radio_check.frame(0x7C1A)
        self.assertEqual(radio_check.unframe(raw), (0x7C1A, b""))

    def test_status_decode(self):
        d = bytearray(48)
        d[0] = 1
        d[1] = 0b10001110
        d[4:8] = struct.pack("<I", 14_552_500)
        d[10] = 3
        d[12:14] = struct.pack("<H", 0x200 | 150)
        d[20:22] = struct.pack("<H", 795)
        d[28], d[29], d[30], d[31] = 0xFF, 15, 7, 15
        d[32:34] = struct.pack("<H", 0xBFF1)
        d[45], d[46] = 0, 41
        s = radio_check.decode_status(bytes(d))
        self.assertFalse(s["transmit_build"])
        self.assertTrue(s["audio_open"] and s["receiver_on"] and s["storage_ok"] and s["tone_heard"])
        self.assertEqual(s["frequency_mhz"], 145.525)
        self.assertEqual(s["rssi"], 150)
        self.assertEqual(s["battery_v"], 7.95)
        self.assertEqual((s["key_held"], s["key_last"], s["key_count"]), ("none", "Upper side", 7))
        self.assertEqual(s["screen"], "Scanning")
        self.assertEqual(s["channel"], 42)
        self.assertEqual(s["registers"]["0x30"], "0xbff1")
        with self.assertRaises(ValueError):
            radio_check.decode_status(bytes([2]) + bytes(47))


if __name__ == "__main__":
    unittest.main()
