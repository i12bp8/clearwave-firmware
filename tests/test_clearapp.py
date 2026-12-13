# SPDX-License-Identifier: Apache-2.0
from pathlib import Path
import hashlib
import json
import tempfile
import tomllib
import unittest

from tools.clearapp import app_names, create
from tools.app_release import approve, stage


class AppSourceTests(unittest.TestCase):
    def test_scaffold_only_registers_in_private_workspace(self):
        with tempfile.TemporaryDirectory() as tmp:
            src = Path(tmp)
            manifest = src / "Cargo.toml"
            manifest.write_text('[workspace]\nmembers = ["sdk"]\n')
            path = create(src, "Laps", "tester")
            self.assertIn("clearwave_app::entry!", path.read_text())
            self.assertEqual(list(app_names(src)), ["Laps"])
            for bad in ["Laps", "Self", "../escape", "bad name", "A"*13]:
                with self.assertRaises(ValueError):
                    create(src, bad, "tester")
            self.assertEqual(tomllib.loads(manifest.read_text())["workspace"]["members"], ["laps", "sdk"])
            self.assertFalse((src / "catalog.json").exists())

    def test_only_the_tested_bytes_can_be_staged(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            private, public = root / "private", root / "public"
            private.mkdir()
            public.mkdir()
            (public / "catalog.json").write_text('{"apps":[]}')
            (public / "runtime.dat").write_bytes(b"engine")
            (public / "runtime.json").write_text(json.dumps({"sha256": hashlib.sha256(b"engine").hexdigest()}))
            data = b"CWA1".ljust(32, b"\0") + b"Test".ljust(16, b"\0") + b"1.0.0".ljust(16, b"\0") + bytes(8)
            digest = hashlib.sha256(data).hexdigest()
            app = dict(name="Test", version="1.0.0", id="test", file="test.cwa", sha256=digest, size=len(data))
            (private / "catalog.json").write_text(json.dumps({"apps": [app]}))
            (private / "test.cwa").write_bytes(data)
            (private / "extra.cwa").write_bytes(data)
            stage(private, public, root / "empty")
            self.assertEqual(list((root / "empty").glob("*.cwa")), [])
            with self.assertRaises(ValueError):
                approve(private, public, "test", "0" * 64)
            approve(private, public, "test", digest)
            stage(private, public, root / "tested")
            self.assertEqual((root / "tested/test.cwa").read_bytes(), data)
            self.assertFalse((root / "tested/extra.cwa").exists())
            (private / "test.cwa").write_bytes(data[:-1]+b"x")
            with self.assertRaises(ValueError):
                stage(private, public, root / "changed")
