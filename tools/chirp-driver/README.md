# ClearWave CHIRP driver

`uvk5_clearwave.py` lets [CHIRP](https://chirpmyradio.com/) program a Quansheng UV-K5 V3 running ClearWave. CHIRP lists it as vendor **Quansheng**, model **UV-K5 V3 ClearWave**. Until CHIRP ships it, load it with **Help → Developer mode** and **File → Load module**; see [the CHIRP guide](../../docs/chirp.md).

## What it does

- Says hello (`0x0514`), checks that the radio answers `ClearWave n1` and refuses every other identity: Fusion, stock firmware and ClearWave on the stock layout (`ClearWave s1`).
- Reads the logical map `0x0000`–`0xA177` (`0x051B`) and writes it back in order in 128-byte blocks (`0x051D`), then sends CHIRP's reset (`0x05DD`). It never reads or writes calibration (`0xB000`) or anything else outside that map.
- Before the first write it reads the radio's channel and VFO records and refuses, with the channel number, any image that would clear a channel's TX lock or set a frequency outside 1.8–1300 MHz. These are the radio's own import checks; doing them first means a refused channel cannot leave half an upload.
- Channels 1–1024: frequency, name (10 characters), FM, NFM, AM, NAM and USB, step, shift and offset, CTCSS and DCS (including cross and inverted DCS), per-channel power (blank uses the radio's power setting), skip, scan list, busy lock and reverse.
- Sets the channel's TX lock on every airband channel (108–137 MHz), on new channels and whenever the transmit frequency changes. A channel unlocked on the radio stays unlocked only while its transmit frequency is unchanged. The lock is shown but not editable.
- Settings: only those ClearWave applies after an upload (squelch, watch, sound profiles, narrow FM filter, auto lock, backlight, brightness, light on receive, inverted screen, contrast, scan resume and speed, battery saver, auto off, pack, battery readout, scan-list names). Transmit settings (F Lock, power, time-out, PTT mode) are not shown and their bytes go back unchanged; ClearWave never takes them from a cable.

## Tests

```sh
tools/check_chirp_driver.py target/clearwave-native.bin target/thumbv6m-none-eabi/release/clearwave-native
```

This runs the driver in real CHIRP against ClearWave in the ARM emulator. It covers refusing other identities, a download, edits made through the driver's own memory and settings calls, an upload with no key press, the download after the restart, the preflight refusal before any write and a failed final save. `tools/build_native.sh` runs it when CHIRP is installed.

`Quansheng_UV-K5_V3_ClearWave.img` is the test image CHIRP's own driver tests need. `tools/check_chirp_driver.py --save-image` regenerates it from the emulator. It holds only the emulator's synthetic channels and the check's edits. With the driver copied to `chirp/drivers/` and the image copied to `tests/images/` of CHIRP `bc80191`, CHIRP's `tests/test_drivers.py` passes (35 passed, 9 skipped for features the radio lacks, both strict bitwise checks clean). So do its `tools/cpep8.py` style check and the rules in its `tools/check_commit.sh`.

Physical radios and the CHIRP desktop GUI are untested with this driver.

## Licence and provenance

This directory is licensed **GPL-3.0-or-later** ([COPYING](COPYING)), unlike the rest of ClearWave (Apache-2.0). That covers `uvk5_clearwave.py` and its test image. CHIRP is GPL-3.0-or-later, and CHIRP's pull-request rules require GPLv3 files. The driver imports CHIRP's modules at run time. `tools/check_chirp_driver.py` stays Apache-2.0: like `tools/check_chirp.py`, it loads the GPL driver at run time and contains none of its code.

Audit, 2026-12-14:

- **Written clean-room** by the ClearWave project from ClearWave's own Apache-2.0 sources, which the project can relicense: the frame format, mask and opcodes in `firmware/core/src/serial.rs`; the native serial handler in `firmware/native/src/main.rs`; the record, name, attribute and scan-list layout in `firmware/storage/src/lib.rs` and `edit.rs`; band, step, tone and power tables in `firmware/core/src`; the settings offsets and value ranges in `firmware/ui/src/chirp.rs` and the menus' labels. CHIRP's public API (`chirp_common`, `bitwise`, `settings`, `split_tone_encode`/`decode`) is used as a library.
- **Not derived from** Fusion's `f4hwn.chirp.v7.0.0.py` or from CHIRP's `uvk5*.py` drivers. Neither was opened while writing it. Some facts did come from them indirectly: ClearWave's serial and storage code was researched against Fusion's firmware and driver (see THIRD_PARTY_NOTICES.md), and `firmware/ui/src/chirp.rs` names its offsets after the settings block Fusion's driver describes. Those facts are interoperability details: opcodes, mask, offsets, bit positions and value ranges. They reach this driver only through ClearWave's own code. No structure, naming or code from either driver does.
- **Similarity check.** By an automated word-sequence comparison, 22% of the driver's words appear, in order, in Fusion's driver. The longest shared runs are the standard 104-code DCS and 50-tone CTCSS tables, the GPL header and CHIRP's usual `valid_tmodes`/`valid_cross_modes` lines. Against every driver in CHIRP `bc80191` the highest overlap is 26% (`tyt_uvl15w.py`, mostly the header). CHIRP rejects new drivers above 51%.
- No third-party code or assets. Field names, comments and labels are ClearWave's.

Copyright 2026 i12bp8. Keep the GPL header in the driver. Upstream, CHIRP's commit check rejects any line mentioning a licence other than the GNU GPL, so the driver carries no SPDX tag.
