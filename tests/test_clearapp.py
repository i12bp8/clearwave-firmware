# SPDX-License-Identifier: Apache-2.0
import shutil
import tempfile
import unittest
from pathlib import Path

from tools.clearapp import SRC, app_names, create, registry


class AppSourceTests(unittest.TestCase):
    def test_scaffold_registers_once_without_overwriting(self):
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp)
            shutil.copy(SRC / "lib.rs", src)
            before = registry(src)[2]
            path = create(src, "Laps")
            self.assertIn("impl App for Laps", path.read_text())
            self.assertEqual(registry(src)[2], before + [("Laps", "app_laps", "Laps")])
            self.assertEqual(app_names(registry(src)[2])[9:13], ["Counter", "Cable import", "Lab link", "Laps"])
            for bad in ["Laps", "FoxHunt", "CableImport", "Countdown", "Self", "../escape", "bad name", "A"*13]:
                with self.assertRaises(ValueError):
                    create(src, bad)
            self.assertEqual(len(registry(src)[2]), len(before)+1)
