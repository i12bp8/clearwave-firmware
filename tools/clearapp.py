#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Create or list private, installable radio app projects."""
import argparse
from pathlib import Path
import re
import tomllib

SRC = Path(__file__).resolve().parents[1] / "radio-apps"
TEMPLATE = '''// SPDX-License-Identifier: Apache-2.0
#![no_std]
#![no_main]
use clearwave_app::{Font, Key, Radio, panel::*};

clearwave_app::entry!(main);

fn main(r: Radio) {
    let mut digit = 0;
    loop {
        begin(r, b"TITLE", b"");
        number(r, 56, 20, Font::Big, digit);
        hint(r, b"M NEXT    0-9 SET");
        match r.key() {
            Some(Key::Menu | Key::Up) => digit = (digit + 1) % 10,
            Some(Key::Down) => digit = (digit + 9) % 10,
            Some(Key::Digit(n)) => digit = n.into(),
            Some(Key::Exit) => return,
            _ => {}
        }
        r.delay_ms(20);
    }
}
'''


def app_names(src):
    for manifest in sorted(src.glob("*/Cargo.toml")):
        meta = tomllib.loads(manifest.read_text())["package"].get("metadata", {}).get("clearwave", {})
        if meta.get("title") and not meta.get("runtime"):
            yield meta["title"]


def create(src, name, github):
    if not re.fullmatch(r"[A-Z][A-Za-z0-9]{1,11}", name):
        raise ValueError("Use 2 to 12 letters or digits starting with a capital letter")
    if len(github) > 39 or not re.fullmatch(r"[A-Za-z0-9](?:-?[A-Za-z0-9])*", github):
        raise ValueError("Supply the author's GitHub username")
    slug = name.lower()
    if slug == "self" or slug in {s.lower().replace(" ", "") for s in app_names(src)}:
        raise ValueError("That name is already in use")
    manifest = src / "Cargo.toml"
    workspace = manifest.read_text()
    if workspace.count("members = [") != 1:
        raise ValueError("Expected one workspace members list")
    folder = src / slug
    folder.mkdir()
    (folder / "src").mkdir()
    path = folder / "src/main.rs"
    path.write_text(TEMPLATE.replace("TITLE", name))
    (folder / "Cargo.toml").write_text(f'''[package]
name = "{slug}"
version = "0.1.0"
edition = "2024"
publish = false
build = "../sdk/build-app.rs"

[dependencies]
clearwave-app = {{ path = "../sdk" }}

[package.metadata.clearwave]
title = "{name}"
github = "{github}"
''')
    manifest.write_text(workspace.replace("members = [", f'members = ["{slug}", '))
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    new = commands.add_parser("new")
    new.add_argument("name")
    new.add_argument("--github", required=True)
    commands.add_parser("list")
    args = parser.parse_args()
    try:
        if args.command == "new":
            print(create(SRC, args.name, args.github))
            print("Run cargo generate-lockfile --offline inside radio-apps, then tools/build_apps.sh from the root.")
        else:
            for name in app_names(SRC):
                print(name)
    except (ValueError, OSError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
