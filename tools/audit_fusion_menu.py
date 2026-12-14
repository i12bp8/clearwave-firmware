#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Compare the pinned build's preprocessed menu and categories with our inventory."""
import json
from pathlib import Path
import re
import shlex
import subprocess

ROOT = Path(__file__).resolve().parents[1]
FUSION = ROOT / ".reference/fusion"
BUILD = FUSION / "build/Fusion"
GCC = ROOT / ".reference/arm-gnu-toolchain-13.3.rel1-x86_64-arm-none-eabi/bin/arm-none-eabi-gcc"


def main():
    revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=FUSION, text=True).strip()
    if revision != "f6f34cbc3e10dd688f8348cc7f4300a859064621":
        raise SystemExit("Expected the pinned Fusion v7.0.0 checkout")
    database = json.loads((BUILD / "compile_commands.json").read_text())
    row = next(r for r in database if r["file"].endswith("/App/ui/menu.c"))
    flags = [f for f in shlex.split(row["command"]) if f.startswith(("-D", "-I", "-mcpu=", "-std="))]
    source = subprocess.check_output([GCC, *flags, "-E", "-P", FUSION / "App/ui/menu.c"],
                                     cwd=BUILD, text=True)
    visible = re.search(r"const uint8_t MenuListId\[\]\s*=\s*\{([^}]+)", source)
    menu = re.findall(r"MENU_(\w+)", visible[1])
    categories = re.findall(r"uint8_t Cat(\w+)\[\]\s*=\s*\{([^}]+)", source)
    report = (ROOT / "docs/fusion-defaults.md").read_text()
    enabled = sorted(flag[2:] for flag in flags if flag.startswith("-DENABLE_"))
    recorded = sorted(re.findall(r"^`(ENABLE_[A-Z0-9_]+)`$", report, re.MULTILINE))
    if enabled != recorded:
        raise SystemExit(f"Review Fusion feature switches: {set(enabled) ^ set(recorded)}")
    grouped = []
    for group, body in categories:
        items = re.findall(r"MENU_(\w+)", body)
        grouped.extend(items)
        expected = f"| {group} | {len(items)} | `{', '.join(items)}` |"
        if expected not in report:
            raise SystemExit(f"Review the {group} row against the compiled preset")
    if len(set(menu)) != 80 or sorted(menu) != sorted(grouped) or len(menu) != 80:
        raise SystemExit("Menu and category membership differ")
    print(f"Fusion v7.0.0: {len(menu)} unique menu entries across {len(categories)} categories and {len(enabled)} enabled build switches accounted for.")


if __name__ == "__main__":
    main()
