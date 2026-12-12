# SPDX-License-Identifier: Apache-2.0
import json
from pathlib import Path
import os
import struct
import unittest
from unittest.mock import patch

from tools import backup_fusion as backup


def reply(opcode, payload):
    body = struct.pack("<HH", opcode, len(payload)) + payload
    return b"\xab\xcd" + struct.pack("<H", len(body)) + backup.transform(
        body + b"\xff\xff"
    ) + b"\xdc\xba"


class BackupProtocolTests(unittest.TestCase):
    def test_hello_matches_chirp_wire_frame(self):
        self.assertEqual(
            backup.request_frame(0x0514, bytes.fromhex("6a395764")).hex(),
            "abcd0800026910e644a85a24b9a9dcba",
        )

    def test_write_and_reset_are_rejected(self):
        for opcode, body in [(0x051D, bytes(8)), (0x05DD, b""), (0x0738, bytes(8))]:
            with self.subTest(opcode=opcode), self.assertRaises(ValueError):
                backup.request_frame(opcode, body)

    def test_reply_checks_frame_and_lengths(self):
        frame = reply(0x051C, b"example")
        self.assertEqual(backup.parse_reply(frame), (0x051C, b"example"))
        for bad in (frame[:-1], frame[:6] + b"\x00" + frame[7:], frame + b"x"):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                backup.parse_reply(bad)

    def test_calibration_chunks_stay_in_verified_region(self):
        seen = []

        def exchange(_fd, opcode, request, expected):
            offset, length, padding, session = struct.unpack("<HBBI", request)
            self.assertEqual((opcode, expected, length, padding, session),
                             (0x051B, 0x051C, 16, 0, 17))
            seen.append(offset)
            return request[:4] + bytes(length)

        with patch.object(backup, "exchange", exchange):
            self.assertEqual(len(backup.read_region(0, 17, "calibration", 16)), 512)
        self.assertEqual(seen, list(range(0xB000, 0xB200, 16)))

    def test_repeated_bootloader_announcements_are_recognized_passively(self):
        fd, detector = os.pipe()
        try:
            boot = reply(0x0518, bytes(range(16)) + b"7.00.07".ljust(16, b"\0"))
            os.write(detector, b"discard partial frame" + boot * 3)
            self.assertEqual(backup.detect_bootloader(fd), "7.00.07")
        finally:
            os.close(detector)
            os.close(fd)

    def test_exact_cable_echo_is_ignored_once(self):
        session = bytes.fromhex("6a395764")
        request = backup.request_frame(0x0514, session)
        payload = backup.FIRMWARE.ljust(36, b"\0")
        with patch.object(backup.os, "write", return_value=len(request)), patch.object(
            backup, "receive_frame", side_effect=[request, reply(0x0515, payload)]
        ):
            self.assertEqual(backup.exchange(0, 0x0514, session, 0x0515), payload)

    def test_inventory_reads_only_published_slots(self):
        sizes = {0x0720: 66, 0x0730: 66, 0x0750: 52}

        def exchange(_fd, opcode, request, expected):
            self.assertEqual(expected, opcode + 1)
            self.assertEqual(request[1], 0)
            return bytes((request[0], 0)) + bytes(sizes[opcode] - 2)

        with patch.object(backup, "exchange", exchange):
            inventory = json.loads(backup.read_slot_metadata(0))
        self.assertEqual([len(inventory[group]) for group in
                          ["firmware", "assets", "applications"]], [5, 5, 64])
        self.assertEqual(inventory["applications"][-1]["slot"], 63)

    def test_wrong_version_and_lock_stop_before_read(self):
        for payload in (b"other", b"F4HWN v6.9".ljust(36, b"\0"),
                        backup.FIRMWARE.ljust(16, b"\0") + b"\0\1" + bytes(18)):
            with patch.object(backup, "exchange", return_value=payload):
                with self.assertRaises(ValueError):
                    backup.identify(0, 0)

    def test_stock_fusion_and_clearwave_trial_identify(self):
        for name in (b"F4HWN v7.0.0", b"CWave v7.0.0", b"ClearWave n1"):
            with patch.object(backup, "exchange", return_value=name.ljust(36, b"\0")):
                self.assertEqual(backup.identify(0, 0), name.decode())

    def test_save_backup_records_the_reported_firmware(self):
        import tempfile
        with tempfile.TemporaryDirectory() as root:
            with patch.object(backup, "ROOT", Path(root)):
                files = {"calibration-a.bin": ("calibration", bytes(range(256)) * 2),
                         "active-chirp-map.bin": ("chirp", bytes(16))}
                name = backup.save_backup(Path("/dev/ttyUSB0"), "unit", files, "1a86:7523",
                                          None, "CWave v7.0.0")
                manifest = json.loads((Path(root) / "backups" / name / "manifest.json").read_text())
        self.assertEqual(manifest["firmware_reported"], "CWave v7.0.0")
        self.assertEqual(manifest["files"]["calibration-a.bin"]["bytes"], 512)


if __name__ == "__main__":
    unittest.main()
