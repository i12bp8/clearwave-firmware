# SPDX-License-Identifier: Apache-2.0
import struct
import unittest
import zlib

from tools import check_fusion_image as checker


def package(*, stack=0x20004000, reset=0x08002809, payload=b"assets",
            payload_crc=None):
    image = struct.pack("<II", stack, reset) + bytes(8)
    if payload_crc is None:
        payload_crc = zlib.crc32(payload)
    asset = struct.pack("<4sHHII16s", b"FWA1", 1, 32, len(payload),
                        payload_crc, b"example-build-id") + payload
    trailer = struct.pack("<4sIII", b"FWAT", len(image), len(asset),
                          zlib.crc32(image + asset))
    return image + asset + trailer


class FirmwareImageTests(unittest.TestCase):
    def test_valid_package(self):
        self.assertEqual(checker.verify(package()), (16, 38, b"example-build-id"))

    def test_raw_image_is_an_explicit_distinct_format(self):
        image = package()[:16]
        checker.verify_raw(image)
        with self.assertRaises(ValueError):
            checker.verify_raw(package())
        with self.assertRaises(ValueError):
            checker.verify(image)

    def test_invalid_flash_and_ram_vectors(self):
        for candidate in (package(reset=0x08000009), package(reset=0x08002808),
                          package(stack=0x20004008), package(stack=0x20003FFE)):
            with self.subTest(candidate=candidate[:8]), self.assertRaises(ValueError):
                checker.verify(candidate)

    def test_rejects_truncation_and_invalid_crcs(self):
        intact = package()
        corrupted = bytearray(intact)
        corrupted[10] ^= 1
        for candidate in (intact[:-1], corrupted, package(payload_crc=0)):
            with self.subTest(candidate=candidate), self.assertRaises(ValueError):
                checker.verify(candidate)
