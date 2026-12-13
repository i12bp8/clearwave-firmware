# Building a ClearWave app

Open [Create](https://i12bp8.github.io/clearwave-site/lab/#create) in Radio Lab. Use **Radio script** to try an idea in your browser. Choose **Rust SDK** for packet decoding, audio processing or custom graphics. Neither path requires a connected radio to build.

## Write a radio script

Try **Channel Scout**. Select **Run preview**, then press ↑ to tune one step and move the signal slider to change the reading. The simulated radio starts at 145.525 MHz. The installed version starts on your active frequency. The preview has no cable access.

Programs have eight unsigned variables, A through H. Use **Commands and keys** under the editor for the instruction list. One instruction takes 32 bytes. You have 125 instructions and must reach a `show` within 96 instructions on every path. A frame waits 20 to 2,000 ms and reads a new key. EXIT always closes the app. A frequency is in units of 10 Hz. A step of 1250 changes tuning by 12.5 kHz.

```text
home A
tune A
loop:
rssi B
clear
text 2 4 Signal
number 2 18 B
bar 2 34 B
show 100
jump loop
```

Use **Save source** to keep an editable .cw file and **Open** to load it. Each starter has its own draft in this browser. You can stay connected while previewing. The slider drives the simulated RSSI from 0 to 511. The bar scales that range to the remaining screen width. Download a .cwa package to keep the compiled app. To install, connect a radio running ClearWave, choose **Install** and confirm in Lab. A matching name replaces the previous app. A script cannot initiate transmission, write settings or run arbitrary native code.

## Receiver examples

- **AIS RX** listens on one AIS channel at a time. ✱ switches channels. M holds or resumes the last position. It checks the frame checksum and handles message types 1, 2, 3, 18 and 19. For experiments only. Do not rely on it for navigation.
- **SSTV RX** listens on the current FM frequency. ✱ chooses Robot 36, Robot 72, PD120 or PD180. Choose the mode before the picture starts. M clears and listens again. The monochrome image stays on the screen until reset or exit.
- **Signal Meter** shows signal history. A signal peak alone does not establish a decoded weather or tire sensor reading.

The decoders use the ADC. On a radio without silent capture, M explicitly opens filtered speaker audio. This path can lose fast data, especially AIS. EXIT cancels. Tests used synthetic signals. Actual reception still needs verification.

## Installable apps

Installable apps stay on the radio after a restart and appear under Apps → Installed (M 5, then ✱). Each one is native Cortex-M0+ code with full access to the radio. The radio checks for damage, not intent, so install only apps you trust.

### Install from Radio Lab

1. Connect the radio in [Radio Lab](https://i12bp8.github.io/clearwave-site/lab/#apps) and open **Apps**.
2. Choose **Install** and confirm in Lab. Tick *Don't ask again* to skip the question on this computer. Lab checks the download against its catalog, and the radio shows progress while it installs. If the transfer stops, the radio gives up after five seconds and EXIT cancels at any time; the app is only added once every byte has arrived and verified, so nothing half-installed can launch. The result screen returns to where you were on its own.

**Capacity** is up to 64 installed apps, separate from the built-in tools. Lab reads the actual count and available space from the radio. Each package has a 64-byte header, up to 4,092 bytes of code and up to 4,000 bytes of assets. Protected or unrecognized headers reduce the number of usable slots. At capacity you can still update a matching title.

**Removing apps.** Open **Installed on this radio** under Apps in Radio Lab. It lists every ClearWave app and every app left behind by the firmware your radio ran before, with how many slots are free or protected. Those older apps share the same 64 slots, which is why a radio can show *No free app space* with no ClearWave apps installed. Choose **Remove** and confirm in the browser to erase that app and its settings. When apps from your previous firmware or data ClearWave does not recognize take up slots, Lab offers **Free slots** to clear all of it at once, so all 64 slots are available. ClearWave apps already installed are kept. **Save a copy first** downloads those slots before anything is erased. Slots ClearWave does not recognize are listed with their first bytes so you can see what is there; only **Free slots** erases them. The radio checks each slot again right before erasing it, and slots ClearWave does not recognize are never offered. A removed app from your previous firmware comes back only by reinstalling it with that firmware's own tools.

The radio reuses the slot of an app with the same name, so its settings carry over on an update. Otherwise it uses a blank slot. An install never erases a slot holding an app from another firmware; only an approved removal does. The header goes in last, after both checksums match, so a partial download cannot be launched. An interrupted update can lose the previous copy.

### Write one

Download the SDK from Create or clone [ClearWave apps](https://github.com/i12bp8/clearwave-apps). Apps live in `radio-apps/`. Copy `radio-apps/signal-meter`, add it to the workspace, and give it a title under `[package.metadata.clearwave]`.

```rust
#![no_std]
#![no_main]
use clearwave_app::{Font, Key, Radio};

clearwave_app::entry!(main);

fn main(radio: Radio) {
    loop {
        radio.clear();
        radio.text(0, 0, Font::Normal, b"Hello", true);
        radio.present();
        if radio.key() == Some(Key::Exit) {
            return; // back to the Apps menu
        }
        radio.delay_ms(20);
    }
}
```

`tools/build_apps.sh` builds every app, packages it with `tools/pack_app.py` and writes `simulator/web/apps/catalog.json`, which the Lab installs from.

| Call | What it does |
| --- | --- |
| `key`, `now_ms`, `delay_ms` | Debounced key presses, time and waiting |
| `clear`, `fill`, `text`, `present` | Draw on the 128 × 64 screen, then show it |
| `tune`, `rssi`, `speaker` | Receive from 1.8 to 1300 MHz in FM, AM or USB, read signal strength, play audio |
| `audio_open`, `audio_sample`, `audio_close` | Sample received audio (12 bits, centred on 2048) for decoders. Use decoder_input for silent FM or wide discriminator audio |
| `asset_read` | Read up to 4 KB of packaged data |
| `load`, `save` | 32 bytes of settings, written safely like a channel edit |
| `frequency` | The radio's frequency when the app started |

There is no transmit call. Limits: 4092 bytes of code, no static variables (keep state on the stack or in the settings), 64 physical slots of 8 KiB. A panic shows *App stopped* and the radio needs a restart.

### Format

A package (`.cwa`) is a 64-byte header, the assets, then the code, exactly as the Lab streams it. The header holds `CWA1`, the API level, code and asset lengths and CRC-32s, the entry point, the link address `0x20000000`, a 16-byte name, an 8-byte version and its own CRC-32. The radio copies the code into the first 4 KB of RAM and calls the entry point with the API table. `firmware/core/src/app.rs` defines both, and the SDK compiles that same file, so they cannot drift apart.

The read-only inventory request `0x7C13` takes a start index. Reply `0x7C94` contains the count, usable capacity, start index and page length followed by up to seven 16-byte titles.

After confirmation in Lab, `0x7C10` offers the header. The radio sends `0x7C90` and, if accepted, `0x7C91` when it has prepared the slot. Each `0x7C11` frame carries up to 128 bytes at a stream offset. The radio replies with `0x7C92` and the next offset. The final request is `0x7C12` (reply `0x7C93`).

Starting with beta.7, the radio checks each erased sector and reads back each programmed block before advancing the offset. If a data block fails, the radio replies with status 6 and the unchanged offset, then stops without retrying. For example, a failed second 128-byte block leaves the offset at 128. The header stays blank. An update can lose the old copy as soon as the slot is erased.

The read-only slot map `0x7C15` takes a start slot; reply `0x7C96` contains the start slot and page length followed by up to seven records of a kind byte (0 blank, 1 ClearWave, 2 previous firmware, 3 unrecognized, 4 unreadable) and a 16-byte title. For an unrecognized slot the 16 bytes are its first raw bytes instead of a title. Removal `0x7C14` sends a slot and its 16-byte title; `0x7C16` with the count of previous-firmware apps asks to remove them all, `0x7C18` with that count and the count of unrecognized slots frees both, and `0x7C97` then also carries how many slots were erased. `0x7C19` with a slot and a 16-bit offset reads 128 bytes of that slot (reply `0x7C99`). Reply `0x7C95` says whether the radio accepted (0), is busy or locked (1) or found no matching app (10). After erasing, `0x7C97` reports removed (9) or failed (6).
