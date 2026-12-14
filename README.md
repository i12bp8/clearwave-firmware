<a href="https://i12bp8.github.io/clearwave-site/"><img width="100%" alt="ClearWave firmware for the Quansheng UV-K5(8) V3" src="cover.svg"></a>

<p align="center">
  <strong>Open-source Rust firmware for the Quansheng UV-K5(8) V3</strong>
</p>

<p align="center">
  <a href="https://github.com/i12bp8/clearwave-firmware/actions/workflows/check.yml"><img alt="Build status" src="https://github.com/i12bp8/clearwave-firmware/actions/workflows/check.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/i12bp8/clearwave-firmware/releases"><img alt="Experimental beta" src="https://img.shields.io/badge/firmware-experimental%20beta-ff893f?labelColor=203434"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-88c7b5?labelColor=203434"></a>
</p>

<p align="center">
  <strong><a href="https://i12bp8.github.io/clearwave-site/">Try the radio in your browser →</a></strong><br>
  <sub><a href="https://i12bp8.github.io/clearwave-site/docs.html">Guide</a> &nbsp; · &nbsp; <a href="https://i12bp8.github.io/clearwave-site/lab/">Radio Lab</a> &nbsp; · &nbsp; <a href="https://github.com/i12bp8/clearwave-apps">Apps</a> &nbsp; · &nbsp; <a href="https://github.com/i12bp8/clearwave-firmware/releases">Beta downloads</a></sub>
</p>

ClearWave is an experimental Rust firmware for one radio board. The base firmware handles tuning, memories and scanning. Add native apps individually through Radio Lab, or try them in a browser before you touch the radio.

For this development branch, see the [Fusion 7 comparison](docs/fusion-defaults.md), [scan controls](docs/scanning.md), [CHIRP guide](docs/chirp.md) and [radio checks](docs/radio-check.md). Published builds and the hosted simulator may differ.

## Try it in a minute

| Open the simulator | What to try |
| --- | --- |
| [Spectrum](https://i12bp8.github.io/clearwave-site/?demo=spectrum) | Press **M**, select **Show waterfall** and press **M** again. Use the arrows to move across 128 sampled channels. |
| [FM Radio](https://i12bp8.github.io/clearwave-site/?demo=fm-radio) | Tune with the arrows and try saving a favorite. |
| [Radio controls](https://i12bp8.github.io/clearwave-site/) | Press **✱** to browse channels. Try **M 4** to scan and **M 5** to open Apps. |

The browser runs the same app packages on an emulated Cortex-M0+ with generated signals. FM Radio and Spectrum have also been tried on physical hardware. The current [catalog](https://i12bp8.github.io/clearwave-site/lab/#apps) tracks the exact tested builds.

## How apps fit in RAM

Classic apps launch immediately. Larger apps temporarily restart the radio in app mode to make more RAM available. Both use a single 8 KiB storage slot.

| | Classic | Big |
| --- | --- | --- |
| Code and assets | 4,092 bytes of code and up to 4,000 bytes of assets | Up to 8,093 bytes combined |
| RAM image | 4 KiB window | Up to 9 KiB including zero-initialized data |
| Example | [FM Radio](https://github.com/i12bp8/clearwave-apps/tree/main/radio-apps/fm-radio) | [Spectrum](https://github.com/i12bp8/clearwave-apps/tree/main/radio-apps/spectrum) |

Spectrum 0.2.1 uses 5,388 bytes of code and constants. Its waterfall and peak history stay in RAM. The [Rust SDK](https://github.com/i12bp8/clearwave-apps) exposes the display, keypad, receiver and audio sampling. API 5 adds profiling, files and switching between installed modules. Native apps have full device access. Only install code you trust.

[Build your first app](docs/apps.md) · [Read the memory benchmarks](BENCHMARKS.md) · [Explore the keypad](docs/front-panel.md)

## Experimental beta

> [!WARNING]
> **Hardware testing is limited.** A failed installation can leave a radio unusable.
> Confirm the PY32F071 board and factory bootloader, verify backups and prepare a
> matching recovery image before writing anything. Start with the
> [hardware checklist](HARDWARE_SAFETY.md).

[Download the beta](https://github.com/i12bp8/clearwave-firmware/releases)
or [check compatibility](docs/lab.md). The default image is **receive-only**.
Individual owners have tested reception. RF output and recovery still require independent verification. Read the [transmit guide](docs/transmit.md) before considering
the optional build.

The target is the **UV-K5(8) V3 with a PY32F071 and factory bootloader 7.00.07**. First setup clears channels, settings and apps. [Review the installer checks](https://i12bp8.github.io/clearwave-site/lab/#firmware) before connecting.

> [!CAUTION]
> **Only transmit where your licence allows it.** You alone are responsible for every
> transmission made with this firmware. Transmit only on the frequencies, power levels
> and modes that your amateur radio licence, or a licence-free service such as PMR446,
> permits in your country. Unlocking bands, raising power or changing band profiles
> does not make a transmission legal. Unlicensed transmission can interfere with
> emergency, aviation and maritime services and can lead to fines or confiscation of
> equipment. When in doubt, stay on the receive-only build. See the
> [transmit guide](https://github.com/i12bp8/clearwave-firmware/blob/main/docs/transmit.md).

## Build and test locally

Install Rust 1.92.0 with the thumbv6m-none-eabi and wasm32-unknown-unknown targets,
GNU Arm binutils, Python 3.11+, pyelftools 0.32 and Unicorn 2.1.4.

```sh
git clone https://github.com/i12bp8/clearwave-apps.git app-fixtures
git -C app-fixtures checkout --detach c456326cecbc77dbd048e38c5855894efa766a6b
bash app-fixtures/tools/build_apps.sh
mkdir -p target/app-candidates
cp app-fixtures/target/app-candidates/*.cwa target/app-candidates/
cargo test --locked --offline --workspace --exclude clearwave-native
python3 -m unittest discover -s tests
bash tools/build_native.sh
```

Both images boot in a virtual radio. The separate checkout matches the [CI fixtures](.github/workflows/check.yml), including historical packages used by the tests. For published apps use the [current catalog](https://i12bp8.github.io/clearwave-site/lab/#apps).

<details>
<summary><strong>How release checks work</strong></summary>

A maintainer reviews both tested images and their manifest before tagging a release.
The tag check compares both rebuilt binaries with the pinned SHA-256 digests.
Publish the three files from the verified artifact as individual assets on the corresponding
GitHub release. Mark all betas as pre-releases. The site consumes published releases only. Never include a device
backup or a reference checkout.

</details>

## Credits

ClearWave would not exist without **[F4HWN Fusion](https://github.com/armel/uv-k1-k5v3-firmware-custom)** by Armel F4HWN, muzkr and the Fusion contributors, and the earlier Quansheng work by Dual Tachyon, Egzumer, OneOfEleven and fagci that Fusion builds on. Much of what ClearWave knows about this radio comes from their published research:

- **Memory and flash layout.** ClearWave stores its data in Fusion 7.0.0's format: channel records, names, attributes, scan lists, VFOs, settings block, banks, calibration location and app slots. First-start setup erases the radio's channels, settings, apps and logs (calibration stays), but because the format is the same, channel lists saved from Fusion can be imported again afterwards and the same backup tools can read the radio.
- **Cable protocol.** Identity, logical reads and writes, and the reset follow Fusion's handler, and screen mirroring follows its K5Viewer support. ClearWave has [its own CHIRP driver](tools/chirp-driver/README.md), written from that shared protocol and format. Because they are the same, [Fusion's CHIRP driver](https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/tag/v7.0.0) also works with ClearWave.
- **[UV Studio](https://github.com/armel/armel.github.io/tree/main/uvstudio)** shaped the browser installer, backups and the stock-firmware map.
- **Fusion 7.0.0 as the reference** for menu defaults, keypad behaviour and transmit power levels and time-limit steps, and as the documented way back to a known-good firmware.

ClearWave's startup code, drivers, UI and package format are independently written in Rust, and Fusion overlay apps don't run on it. Thank you, Armel and everyone who contributed to Fusion. See [credits](docs/credits.md) and [sources and acknowledgements](THIRD_PARTY_NOTICES.md).

## Contributing

Start with [a reproducible issue](https://github.com/i12bp8/clearwave-firmware/issues)
or a [small patch](CONTRIBUTING.md). Include the firmware version, key sequence and
whether you used a simulator or physical radio. Leave out personal radio data.

---

**Development disclosure** · Agentic AI was used to help develop this firmware,
including implementation, tests and documentation.

See [boot artwork](docs/front-panel.md#personalize-the-boot-image) and [RF log and shortcuts](docs/front-panel.md#rf-log-and-shortcuts).
