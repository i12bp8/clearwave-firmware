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

### Draw a live instrument

Choose **Signal Trail** and change the signal slider. Each call to `plot 30 B` adds a reading to a shared 64-sample history, drawn 16 pixels high from y = 30. Use `mhz 3 13 A` for a tuning value in 10 Hz units, `tiny 3 2 SIGNAL` for a label and `box 0 25 128 1` for a horizontal line. Use the insert buttons to edit your draft. Ctrl or Command with Enter restarts the preview.

**Morse preview** and **Chat preview** use a virtual receiver in the browser. Press M for a Morse example, or use the arrows for two preset chat messages. Change the text after `morse` or `message` to try your own. Use up to 24 ASCII characters and one event per frame. Morse accepts letters, digits and spaces. These commands exercise local message composition and display only. They do not model a radio link or produce RF. You can save the source. Packaging and installation are disabled for these prototypes.

## Test a local app

Open **Apps → Test a local app** in Lab and choose one trusted `.cwa` file. Lab checks the size, format and checksums locally. You can inspect the name, version and SHA-256 without a cable. **Clear** forgets the selection. Neither selection nor installation adds it to the catalog.

**Install for testing** writes to a connected radio after confirmation. A matching name replaces the previous package. Native code has full device access. Keep the affected radio off if a cable connection has caused transmission.

## Use the Rust SDK

Download the SDK from Create. From its root, run `python3 tools/clearapp.py new Laps --github YOUR_LOGIN`. This creates a private project under `radio-apps/laps`. Run `cargo generate-lockfile --offline` inside `radio-apps`, then `bash tools/build_apps.sh` from the root with the pinned Rust toolchain, the thumbv6m-none-eabi target and Arm binutils. The following example can replace the generated main file.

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

Packages and their candidate list go to `target/app-candidates/`. The site includes only entries in its separately reviewed catalog. A change to a reviewed package invalidates the digest and stops staging.

| Call | What it does |
| --- | --- |
| `key`, `now_ms`, `delay_ms` | Debounced key presses, time and waiting |
| `clear`, `fill`, `text`, `present` | Draw on the 128 × 64 screen, then show it |
| `tune`, `rssi`, `speaker` | Receive from 18 to 1300 MHz in FM, AM or USB, read signal strength, play audio |
| `audio_open`, `audio_sample`, `audio_close` | Sample received audio (12 bits, centred on 2048) for decoders. Use decoder_input for silent FM or wide discriminator audio |
| `asset_read` | Read up to 4 KB of packaged data |
| `load`, `save` | 32 bytes of settings, written safely like a channel edit |
| `frequency` | The radio's frequency when the app started |
| `activity` | Read a recent receive frequency by index |
| `broadcast`, `broadcast_locked` | Tune the FM broadcast chip and check station lock |
| `review_import` | Request the channel import prompt. Only M on the radio can grant access |

The SDK targets API level 2.

There is no transmit call. Limits: 4092 bytes of code, no static variables (keep state on the stack or in the settings), 64 physical slots of 8 KiB. A panic shows *App stopped* and the radio needs a restart.

### Share with the community

Test the exact package in **Apps → Test a local app**. Add a short description, a 128 × 64 screenshot and a button guide to help people use it. See [the FM Radio manifest](https://github.com/i12bp8/clearwave-apps/blob/main/radio-apps/fm-radio/Cargo.toml) for the button metadata. Follow the [submission guide](https://github.com/i12bp8/clearwave-apps/blob/main/CONTRIBUTING.md) to request a review. A local test never publishes your app.
