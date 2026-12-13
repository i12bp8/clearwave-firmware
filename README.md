**API 5 development source** · [Try Pulse](https://i12bp8.github.io/clearwave-site/?demo=pulse) · [SDK guide](https://github.com/i12bp8/clearwave-apps/blob/main/radio-apps/sdk/RUNTIME.md). The reviewed beta.11 installation remains on API 2.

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

> [!CAUTION]
> **Only transmit where your licence allows it.** You alone are responsible for every
> transmission made with this firmware. Transmit only on the frequencies, power levels
> and modes that your amateur radio licence, or a licence-free service such as PMR446,
> permits in your country. Unlocking bands, raising power or changing band profiles
> does not make a transmission legal. Unlicensed transmission can interfere with
> emergency, aviation and maritime services and can lead to fines or confiscation of
> equipment. When in doubt, stay on the receive-only build. See the
> [transmit guide](https://github.com/i12bp8/clearwave-firmware/blob/main/docs/transmit.md).

## Take it for a spin

Open the simulator and press **✱ 2 1 M** to tune to Lookout. Press **M 4** to
scan, then turn the simulated signal down to watch the radio move on.
You can try the keypad, menus and display without a cable.

| On the radio | Shortcut | What to try |
| --- | --- | --- |
| Channels | `✱` | Browse memories and switch between stations |
| Apps | `M 5` | Open your personal library or find the Lab prompt |
| Channel bank | `M 6` | Preview a bank |

[Keypad reference](docs/front-panel.md) · [Scanning guide](docs/scanning.md) · [Build an app](docs/apps.md)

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

## Make it yours

Start a script in [Radio Lab](https://i12bp8.github.io/clearwave-site/lab/#create)
or see [the app SDK](https://github.com/i12bp8/clearwave-apps).
Add [FM Radio](docs/install-apps.md) through Lab. The library starts empty and has room for up to 64 installed apps. Use **M 6** for channel banks.
The SDK provides receive operations only. Native code has full device access.

<details>
<summary><strong>Build and test locally</strong></summary>

Install Rust 1.92.0 with the thumbv6m-none-eabi and wasm32-unknown-unknown targets,
GNU Arm binutils, Python 3.11+, pyelftools 0.32 and Unicorn 2.1.4.

```sh
cargo test --locked --offline --workspace --exclude clearwave-native
python3 -m unittest discover -s tests
bash tools/build_native.sh
```

Both images run in a virtual radio. The installable-app integration check also
needs the Signal Meter fixture from clearwave-apps at `target/app-candidates/signal-meter.cwa`. See [Contributing](CONTRIBUTING.md)
for test expectations and [source notices](THIRD_PARTY_NOTICES.md) for attribution.

</details>

<details>
<summary><strong>How release checks work</strong></summary>

A maintainer reviews both tested images and their manifest before tagging a release.
The tag check compares both rebuilt binaries with the pinned SHA-256 digests.
Publish the three files from the verified artifact as individual assets on the corresponding
GitHub release. Mark all betas as pre-releases. The site consumes published releases only. Never include a device
backup or a reference checkout.

</details>

## Contributing

Start with [a reproducible issue](https://github.com/i12bp8/clearwave-firmware/issues)
or a [small patch](CONTRIBUTING.md). Include the firmware version, key sequence and
whether you used a simulator or physical radio. Leave out personal radio data.

---

**Development disclosure** · Agentic AI was used to help develop this firmware,
including implementation, tests and documentation.
