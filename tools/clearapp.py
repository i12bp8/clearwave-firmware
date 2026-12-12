#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Create or list trusted ClearSDK source apps."""
import argparse
from pathlib import Path
import re
import tempfile

SRC = Path(__file__).resolve().parents[1] / "firmware/apps/src"
ENTRY = re.compile(r'^    (\w+): (\w+)::\w+ => b"([^"]+)",$', re.M)
RADIO_APPS = ["Spectrum", "FM radio", "Last heard", "Fox Hunt"]
DECODERS = ["CW reader", "APRS RX", "DTMF reader"]
IMPORT = "Cable import"


def app_names(entries):
    stopwatch, counter, countdown, *extra = [entry[2] for entry in entries]
    return RADIO_APPS + DECODERS + [stopwatch, countdown, counter, IMPORT, "Lab link"] + extra


TEMPLATE = '''// SPDX-License-Identifier: Apache-2.0
use clearwave_sdk::{App, Event, View};

#[derive(Default)]
pub struct APP_TYPE(u8);

impl App for APP_TYPE {
    fn event(&mut self, event: Event) -> bool {
        let old = self.0;
        self.0 = match event {
            Event::Select | Event::Up => (old + 1) % 10,
            Event::Down => (old + 9) % 10,
            Event::Digit(n @ 0..=9) => n,
            _ => old,
        };
        old != self.0
    }

    fn view(&self) -> View {
        let mut digits = [b' '; 10];
        digits[0] = b'0' + self.0;
        View {
            digits,
            caption: b"Pick a digit",
            hint: b"M NEXT    0-9 SET",
        }
    }
}
'''


def registry(src):
    text = (src / "lib.rs").read_text()
    start = text.index("tools! {")
    end = text.index("\n}", start)
    entries = ENTRY.findall(text[start:end])
    if len(entries) < 3:
        raise ValueError("Unrecognized app registry")
    return text, end, entries


def create(src, name):
    if not re.fullmatch(r"[A-Z][A-Za-z0-9]{1,11}", name):
        raise ValueError("Use 2 to 12 letters or digits starting with a capital letter")
    text, end, entries = registry(src)
    module = "app_" + name.lower()
    reserved = {"self", "spectrum", "lastheard", "running", "app", "event", "view"}
    reserved.update(label.lower().replace(" ", "") for label in app_names(entries))
    for kind, _, label in entries:
        reserved.update((kind.lower(), label.lower()))
    if name.lower() in reserved:
        raise ValueError("That name is already in use")
    entry = f'    {name}: {module}::{name} => b"{name}",'
    updated = text[:end] + "\n" + entry + text[end:]
    anchor = updated.index("mod ")
    updated = updated[:anchor] + f"mod {module};\n" + updated[anchor:]
    path = src / (module + ".rs")
    with path.open("x") as output:
        output.write(TEMPLATE.replace("APP_TYPE", name))
    with tempfile.NamedTemporaryFile(mode="w", dir=src, delete=False) as output:
        output.write(updated)
    temp = Path(output.name)
    temp.chmod((src / "lib.rs").stat().st_mode)
    temp.replace(src / "lib.rs")
    return path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("new").add_argument("name")
    commands.add_parser("list")
    args = parser.parse_args()
    try:
        if args.command == "new":
            print(f"Registered {create(SRC, args.name)}")
        names = app_names(registry(SRC)[2])
        for number, name in enumerate(names, 1):
            print(f"{number:02}  {name}")
    except (ValueError, OSError) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
