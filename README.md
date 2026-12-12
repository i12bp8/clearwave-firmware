# ClearWave firmware

ClearWave is open-source Rust firmware for the Quansheng UV-K5(8) V3.
It includes a keypad interface, channel and scan tools, a receiver, a serial link
and a loader for small native apps. The default build is receive-only.

[Try the simulator](https://i12bp8.github.io/clearwave-site/) · [Read the guide](https://i12bp8.github.io/clearwave-site/docs.html) · [Browse apps](https://github.com/i12bp8/clearwave-apps) · [Radio Lab](https://i12bp8.github.io/clearwave-site/lab/)

## Experimental beta

Try a channel scan, switch between tuning positions or adjust squelch in the
browser before touching a radio. The simulator uses sample signals.

[Beta downloads and checksums](https://github.com/i12bp8/clearwave-firmware/releases)
are for experienced testers. This build has been tested in software only.
Real reception, transmission, recovery and persistent writes still need hardware
verification. A failed installation can leave a radio unusable. Check the
[PY32F071 board requirements](docs/lab.md) and [hardware checklist](HARDWARE_SAFETY.md)
before any write. Keep an independent recovery route and verified backups.

The [keypad guide](docs/front-panel.md) covers scanning, Spectrum, broadcast FM
and built-in tools. The [app guide](docs/apps.md) explains how to add up to 64
trusted apps. The SDK provides receive operations only. Native code has full
device access. Review its source first.

## Build and test

Install Rust 1.92.0 with the thumbv6m-none-eabi and wasm32-unknown-unknown targets,
GNU Arm binutils, Python 3.11+, pyelftools 0.32 and Unicorn 2.1.4.

```sh
cargo test --locked --offline --workspace --exclude clearwave-native
python3 -m unittest discover -s tests
bash tools/build_native.sh
```

Both images run in a virtual radio. The installable-app integration check also
needs the Signal Meter fixture from clearwave-apps at `simulator/web/apps/signal-meter.cwa`. See [Contributing](CONTRIBUTING.md)
for test expectations and [source notices](THIRD_PARTY_NOTICES.md) for attribution.

## Releases

A maintainer reviews both tested images and their manifest before tagging a release.
The tag check compares both rebuilt binaries with the pinned SHA-256 digests.
Publish the three files from the verified artifact as individual assets on the corresponding
GitHub release. Mark all betas as pre-releases. The site consumes published releases only. Never include a device
backup or a reference checkout.

## Development disclosure

Agentic AI was used to help develop this firmware, including implementation,
documentation and tests. Report reproducible defects with the build version and
steps to reproduce them.
