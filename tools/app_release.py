#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Only stage packages the owner has tested and added to the catalog by digest."""
import argparse
import hashlib
import json
from pathlib import Path
import re

ROOT = Path(__file__).resolve().parents[1]
CANDIDATES = ROOT / "target/app-candidates"
PUBLIC = ROOT / "simulator/web/apps"


def checked(folder, entry):
    name = entry["id"]
    if not re.fullmatch("[a-z0-9-]+", name) or entry["file"] != name + ".cwa":
        raise ValueError("Invalid app filename")
    data = (folder / entry["file"]).read_bytes()
    if len(data) != entry["size"] or hashlib.sha256(data).hexdigest() != entry["sha256"]:
        raise ValueError(f"{name} has changed since review")
    if (data[:4] != b"CWA1" or data[32:48].rstrip(b"\0").decode("ascii") != entry["name"]
            or data[48:56].rstrip(b"\0").decode("ascii") != entry["version"]):
        raise ValueError(f"{name} package metadata differs")
    return data


def approve(candidates, public, name, digest):
    entries = json.loads((candidates / "catalog.json").read_text())["apps"]
    [entry] = [e for e in entries if e["id"] == name]
    if entry["sha256"] != digest:
        raise ValueError("This is not the package you tested")
    checked(candidates, entry)
    path = public / "catalog.json"
    approved = [e for e in json.loads(path.read_text())["apps"] if e["id"] != name]
    if any(e["name"].casefold() == entry["name"].casefold() for e in approved):
        raise ValueError("Duplicate app title")
    approved.append(entry)
    approved.sort(key=lambda e: e["id"])
    path.write_text(json.dumps({"apps": approved}, indent=2) + "\n")


def stage(candidates, public, out):
    catalog = (public / "catalog.json").read_bytes()
    packages = [(e["file"], checked(candidates, e)) for e in json.loads(catalog)["apps"]]
    runtime = (public / "runtime.dat").read_bytes()
    info = (public / "runtime.json").read_bytes()
    if hashlib.sha256(runtime).hexdigest() != json.loads(info)["sha256"]:
        raise ValueError("Unexpected editor runtime")
    out.mkdir(parents=True, exist_ok=True)
    if any(out.glob("*.cwa")):
        raise ValueError("Stage in a clean directory to avoid stale packages")
    for name, data in packages:
        (out / name).write_bytes(data)
    (out / "runtime.dat").write_bytes(runtime)
    (out / "runtime.json").write_bytes(info)
    (out / "catalog.json").write_bytes(catalog)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--stage", type=Path)
    action.add_argument("--tested", nargs=2, metavar=("APP_ID", "SHA256"))
    args = parser.parse_args()
    if args.stage:
        stage(CANDIDATES, PUBLIC, args.stage)
    else:
        approve(CANDIDATES, PUBLIC, *args.tested)
