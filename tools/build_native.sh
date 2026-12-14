#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Build native ClearWave, check the image, and boot it in the PY32F071 emulator.
set -euo pipefail
root=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$root"
if [[ -x .reference/cargo-home/bin/cargo ]]; then
    export CARGO_HOME="$root/.reference/cargo-home" RUSTUP_HOME="$root/.reference/rustup-home"
    export PATH="$CARGO_HOME/bin:$PATH"
fi
tools="$root/.reference/arm-gnu-toolchain-13.3.rel1-x86_64-arm-none-eabi/bin"
python="$root/.reference/bench-venv/bin/python"
[[ -x "$python" ]] || python=python3
if [[ -d "$tools" ]]; then export PATH="$tools:$PATH"; fi
if [[ -x tools/build_apps.sh ]]; then ./tools/build_apps.sh; fi
# Pinned Rust 1.92.0. Outline repeated IR and run the size passes again
# after inlining. Short, distinct source paths keep panic locations portable.
export RUSTFLAGS="-Ctarget-cpu=cortex-m0plus -Cllvm-args=--inline-threshold=26 -Cllvm-args=--ir-outliner -Cpasses=default<Oz> --remap-path-prefix=$root=/clearwave"
for krate in native ui core storage; do
    export RUSTFLAGS="$RUSTFLAGS --remap-path-prefix=firmware/$krate/src=/$krate --remap-path-prefix=$root/firmware/$krate/src=/$krate"
done
export SOURCE_DATE_EPOCH=0
# The transmit build first, checked on its own, then the default receive-only image.
cargo build --locked --offline --release -p clearwave-native --target thumbv6m-none-eabi --features transmit
cp target/thumbv6m-none-eabi/release/clearwave-native target/clearwave-native-tx.elf
arm-none-eabi-objcopy -O binary target/clearwave-native-tx.elf target/clearwave-native-tx.bin
"$python" tools/check_native.py target/clearwave-native-tx.bin target/clearwave-native-tx.elf
"$python" tools/check_native_memory.py target/clearwave-native-tx.bin target/clearwave-native-tx.elf
"$python" tools/emulate_native.py target/clearwave-native-tx.bin target/clearwave-native-tx.elf --transmit --save target/native-screens
cargo build --locked --offline --release -p clearwave-native --target thumbv6m-none-eabi
env -u RUSTFLAGS cargo build --locked --offline -p clearwave-storage --example storage_screen
elf=target/thumbv6m-none-eabi/release/clearwave-native
out=target/clearwave-native.bin
arm-none-eabi-objcopy -O binary "$elf" "$out"
"$python" tools/check_native.py "$out" "$elf"
"$python" tools/check_native_memory.py "$out" "$elf"
arm-none-eabi-size "$elf"
sha256sum "$out"
"$python" tools/emulate_native.py "$out" "$elf" --save target/native-screens "$@"
# Fusion's own CHIRP driver against this image (skipped without the local reference copy).
"$python" tools/check_chirp.py "$out" "$elf"
# ClearWave's own CHIRP driver against this image (skipped without CHIRP installed).
"$python" tools/check_chirp_driver.py "$out" "$elf"
