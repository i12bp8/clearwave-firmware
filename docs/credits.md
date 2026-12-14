# Credits and sources

ClearWave is independent Rust firmware by i12bp8. The original interface, pixel fonts, icons, drivers and app tools are part of ClearWave. The project uses the Apache 2.0 license for original work.

## Radio research

ClearWave is built on the research of **[F4HWN Fusion](https://github.com/armel/uv-k1-k5v3-firmware-custom/tree/v7.0.0)** by Armel F4HWN, muzkr and the Fusion contributors. Fusion in turn builds on earlier Quansheng work by Dual Tachyon, Egzumer, OneOfEleven and fagci. Their published sources made it possible to study the board, radio controls, settings formats and display timing. In particular:

- ClearWave stores its data in Fusion 7.0.0's memory and flash format: channel records, names, attributes, scan lists, VFOs, the settings block, banks, the calibration location and the app slots. First-start setup erases the contents (calibration stays); the shared format is what lets channel lists saved from Fusion be imported afterwards.
- The cable protocol (identity, logical reads and writes, reset) and screen mirroring follow Fusion's UART and K5Viewer handlers. ClearWave's own [CHIRP driver](../tools/chirp-driver/README.md) is written from that shared protocol and format, which is also why Fusion's [CHIRP driver](https://github.com/armel/uv-k1-k5v3-firmware-custom/releases/tag/v7.0.0) works with ClearWave.
- Armel's [UV Studio](https://github.com/armel/armel.github.io/tree/main/uvstudio) informed the browser installer, backups and the stock-firmware map.
- Fusion 7.0.0 is the reference for menu defaults, keypad behaviour and transmit power levels and time-limit steps, and the documented recovery firmware.

ClearWave runs its own startup code and drivers. Register layouts were checked against the Puya PY32F071 device headers, credited to Puya and STMicroelectronics under BSD-3-Clause.

## Hardware

Quansheng makes the handheld radio. ClearWave is an independent project with no manufacturer affiliation. The current target is the UV-K5(8) V3 with a PY32F071 microcontroller.
