# Memory operations on the UV-K5(8) V3

How much work does it take to copy a 128 × 64 monochrome frame in RAM? We counted Thumb instructions in two linked ARM builds using Unicorn 2.1.4 in Cortex-M0 mode. The table covers aligned, direct calls. Both builds passed the correctness checks.

| Operation | ClearWave 128 B | Fusion 128 B | ClearWave 1,024 B | Fusion 1,024 B |
| --- | ---: | ---: | ---: | ---: |
| Copy | 88 | 773 | 648 | 6,149 |
| Move between separate buffers | 97 | 778 | 657 | 6,154 |
| Clear | 60 | 645 | 396 | 5,125 |
| Fill | 63 | 645 | 399 | 5,125 |

The ClearWave build uses dedicated aligned EABI helpers. The Fusion build calls the linked C library, including `memset` with a zero value for clear. The [test harness](tools/check_native_memory.py) counts from entry through return. It also checks alignment, overlap, tails, adjacent bytes and preserved registers across 3,510 ClearWave cases and 3,240 Fusion cases.

**Scope matters.** A compiler can inline operations or choose different routines. Instruction counts exclude caller setup, instruction timing, bus waits, screen transfers and radio settling. These results cannot predict display latency, scan speed, reception or battery life.

## Reproduce the comparison

Use the [ClearWave beta.12 source](https://github.com/i12bp8/clearwave-firmware/tree/c0ee963b57a9d3d5c00c2cfb0f416a5b87966727) and Rust 1.92.0. Follow the [build steps](README.md#build-and-test-locally) to generate the receive-only binary and matching ELF. The checker also runs as part of the build.

Build the unmodified Fusion preset from [F4HWN Fusion 7.0.0](https://github.com/armel/uv-k1-k5v3-firmware-custom/tree/f6f34cbc3e10dd688f8348cc7f4300a859064621) in a separate directory with Arm GNU 13.3.rel1. We used GCC 13.3.1, CMake 4.4.4 and Ninja 1.13.2. Set `FUSION_DIR` to that checkout. Run these commands from the ClearWave root.

```sh
python3 tools/check_native_memory.py target/clearwave-native.bin target/thumbv6m-none-eabi/release/clearwave-native
elf="$FUSION_DIR/build/Fusion/f4hwn.fusion.elf"
arm-none-eabi-objcopy -O binary -j .isr_vector -j .text "$elf" target/fusion-test.bin
python3 tools/check_native_memory.py target/fusion-test.bin "$elf" --fusion
sha256sum target/clearwave-native.bin target/fusion-test.bin
```

The extracted Fusion file contains only vectors and code for emulation. Never flash it. SHA-256 values for the tested inputs follow.

```text
cbeabad3c0ecac6da216c860d890c65fa71bbbdbbaca33e9dee562a0ecd563c4  target/clearwave-native.bin
7e0d212f7432d7efa452b3d4dbd8ed2860d53eab5f2b674703e3cfb19c172584  target/fusion-test.bin
```

## Fast scan on 14 December 2026

The [ARM emulator](tools/emulate_native.py) starts a memory scan on the synthetic four-channel fixture and introduces a signal at 146.250 MHz with a raw strength of 165. The same 60 million instruction trace was run on community commit `457da5b` and the development image using Rust 1.92.0. Both opened the speaker and stayed on that channel.

| RSSI register reads | Earlier ClearWave | Development build |
| --- | ---: | ---: |
| On the signal frequency before audio opened | 33 | 3 |
| Across the entire trace, including hold | 41 | 11 |

The new receiver probes once per tune, then waits for full squelch and tone checks. The quiet synthetic fixture measured 334 positions per emulated second on Fast and 5 on Normal. The emulator has no analog settling, sensitivity, current draw or voice-quality model. These measurements compare ClearWave builds and modes only. A comparison with Fusion on hardware still needs a controlled signal source and identical channel plans.
