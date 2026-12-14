# Building a ClearWave app

Write a Rust app on your computer, test it in the simulator, then install it on a compatible radio. Native apps have full access to the hardware. Only install code you trust.

## From idea to radio

1. **Get the SDK.** Download it from [Create](https://i12bp8.github.io/clearwave-site/lab/#create). You need the pinned Rust toolchain with the `thumbv6m-none-eabi` target and GNU Arm binutils.
2. **Start a project.** From the SDK root, run `python3 tools/clearapp.py new Laps --github YOUR_LOGIN`. This creates `radio-apps/laps` with a working starter.
3. **Build.** Run `cargo generate-lockfile --offline` inside `radio-apps`, then `bash tools/build_apps.sh` from the root. Packages land in `target/app-candidates/`.
4. **Run it in the browser.** In Radio Lab, open **Apps → Test a local app**, choose your `.cwa` and select **Run in simulator**. The simulator runs the exact package on an emulated Cortex-M0+ with the same API. No cable or radio needed.
5. **Try it on your radio.** Connect a radio running ClearWave and select **Install for testing**. Confirm on the keypad. A matching name replaces the earlier version.
6. **Share it.** Open a pull request on [clearwave-apps](https://github.com/i12bp8/clearwave-apps). Merged apps appear in Lab and the simulator after a successful site build. The Tested label applies to an exact package reviewed after hardware testing.

## API 5

**Check compatibility first.** The current beta installer supports API levels 1 through 5. Level 3 adds drawing, radio and transmit requests. Level 4 adds big apps. Level 5 adds flash-backed packages.

Declare `api = 5` under `[package.metadata.clearwave]`. The [runtime guide](https://github.com/i12bp8/clearwave-apps/blob/main/radio-apps/sdk/RUNTIME.md) includes timing, storage and cleanup rules.

| Task | API 5 calls | Limit |
| --- | --- | --- |
| Switch modules | `next_module`, `mount`, `read_mount` | One big module runs at a time. Return from main after scheduling a sibling. |
| Measure a tone | `stream`, `tone_power` | 32 samples per half-buffer, 8 to 38.4 kHz |
| Share data | `post`, `take` | One volatile 24-byte message shared by all apps |
| Wait for events | `timer`, `watch`, `wait_ready` | One timer and one signal peak latch, polled cooperatively |
| Save a file | `save_named`, `load_named`, `delete_named` | 104 bytes per named file when space permits. Updating the app erases files. |
| Inspect performance | `profile` | Sampled stack margin, calls, cycles, delays and overruns. Browser timing is modeled. |

## From idea to radio

1. **Get the SDK.** Download it from [Create](https://i12bp8.github.io/clearwave-site/lab/#create). You need the pinned Rust toolchain with the `thumbv6m-none-eabi` target and GNU Arm binutils.
2. **Start a project.** From the SDK root, run `python3 tools/clearapp.py new Laps --github YOUR_LOGIN`. This creates `radio-apps/laps` with a working starter.
3. **Build.** Run `cargo generate-lockfile --offline` inside `radio-apps`, then `bash tools/build_apps.sh` from the root. Packages land in `target/app-candidates/`.
4. **Run it in the browser.** In Radio Lab, open **Apps → Test a local app**, choose your `.cwa` and select **Run in simulator**. The simulator runs the exact package on an emulated Cortex-M0+ with the same API. No cable or radio needed.
5. **Try it on your radio.** Connect a radio running ClearWave and select **Install for testing**. Confirm on the keypad. A matching name replaces the earlier version.
6. **Share it.** Open a pull request on [clearwave-apps](https://github.com/i12bp8/clearwave-apps). Reviewed apps join the catalog and the simulator.

## Your first app

```rust
#![no_std]
#![no_main]
use clearwave_app::{Font, Key, Modulation, Radio};

clearwave_app::entry!(main);

fn main(r: Radio) {
    r.tune(r.frequency(), Modulation::Fm);
    loop {
        let level = r.rssi(); // 0–511, about half a dB per step
        r.clear();
        r.text(2, 2, Font::Normal, b"Signal", true);
        r.fill(2, 24, (level / 4) as u8, 10, true);
        r.present();
        if r.key() == Some(Key::Exit) {
            return; // back to the Apps menu
        }
        r.delay_ms(50);
    }
}
```

`main` runs until it returns. The radio then shows the Apps menu and retunes its own receiver.

## API reference

Every call lives on `Radio`, which `entry!` hands to `main`. The development SDK supports levels 1 through 5. Level 3 calls check the radio's level themselves, so an app that uses them still runs on older firmware: drawing does nothing, `event` falls back to `key` presses and `transmit` reports `Unavailable`. Set `api = 3` under `[package.metadata.clearwave]` when the app needs level 3 to be useful; level 2 apps need nothing.

### Time and keys

| Call | Notes |
| --- | --- |
| `now_ms() -> u32` | Milliseconds since power-on. Wraps after about 49 days. |
| `delay_ms(ms: u32)` | Waits up to 10 s per call. Keep loops at 10–50 ms so keys feel instant. |
| `key() -> Option<Key>` | The next debounced press. Up and Down repeat while held. `Key` is `Menu`, `Exit`, `Up`, `Down`, `Star`, `F`, `Side1`, `Side2` or `Digit(0..=9)`. |

### Display

| Call | Notes |
| --- | --- |
| `clear()` | Clears the frame to white. |
| `fill(x, y, w, h, ink)` | Filled rectangle. `ink` true draws black. One-pixel lines are rectangles. |
| `text(x, y, font, bytes, ink) -> u8` | ASCII text. Returns the x after the last glyph. `Font::Tiny` (small uppercase), `Font::Normal`, `Font::Big` (digits, point and minus only). |
| `present()` | Sends the changed parts of the frame to the LCD. Draw everything, then present once per loop. |

The screen is 128 × 64 pixels, origin at the top left.

### Receiver

| Call | Notes |
| --- | --- |
| `tune(frequency_10hz, Modulation) -> bool` | 18–1300 MHz in 10 Hz units: 14552500 is 145.525 MHz. `Fm`, `Am`, `Usb`, plus `FmAudio` and `Discriminator`, which route audio to the sampler with the speaker off. Returns false when refused. |
| `rssi() -> u16` | Raw strength 0–511. `panel::dbm(raw)` converts to approximate dBm, `panel::level(raw)` to a 0–120 bar. |
| `speaker(on)` | Plays received audio while tuned. |
| `frequency() -> u32` | Where the radio was tuned when the app started. |
| `activity(index) -> u32` | Recent receive frequencies, newest first. Zero ends the list. |
| `decoder_input(frequency, mode) -> bool` | Prefers a silent audio route. If the radio has none, asks the owner before using the speaker. |

### Audio sampling

| Call | Notes |
| --- | --- |
| `audio_open()`, `audio_close()` | Start and stop capture of received audio. Always close before returning. |
| `audio_sample() -> u16` | One 12-bit sample centred on 2048. |
| `Sampler::<PERIOD>` | Takes samples at a fixed rate from the 48 MHz clock. `Sampler::<6000>` gives 8 kHz. |

The `dsp` module has `power` (a Goertzel detector for one tone) and `pitch` (the frequency of a clean single tone). Together they cover CTCSS-style tones, Morse, DTMF pairs and simple AFSK.

### Broadcast FM

| Call | Notes |
| --- | --- |
| `broadcast(tenths, audible)` | Tunes 87.5–108.0 MHz in 100 kHz steps (875–1080) and optionally plays it. |
| `broadcast_locked() -> bool` | True when the FM chip reports a station. |

### Storage and assets

| Call | Notes |
| --- | --- |
| `load() -> [u8; 32]` | This app's settings. All 0xFF before the first save. |
| `save(&[u8; 32]) -> bool` | A flash write, staged so a power cut cannot damage the app. Save on exit or on request, never in a loop. |
| `asset_read(offset, buffer) -> usize` | Reads data packaged with the app: fonts, tables, maps or images, up to about 4 KB. |
| `review_import()` | Asks the radio to show its channel import prompt after the app returns. Only M on the radio grants access. |

### Level 3: events, drawing and the chip

| Call | Notes |
| --- | --- |
| `event(timeout_ms) -> Option<Event>` | `Press`, `Release` and `Long` (held 600 ms) for every key, plus `PttDown` and `PttUp`. Waits up to `timeout_ms`; 0 polls. Use it for games, keyers and anything that tracks held keys. |
| `pixel`, `line`, `invert` | Single pixels, lines and inverted boxes with `Ink::Set`, `Clear` or `Invert`. |
| `blit(x, y, w, h, bits, ink)` | A 1-bit image, rows top to bottom, most significant bit first. Keep images in assets. |
| `text_width(font, text) -> u8` | Measure before drawing, to centre or right-align. |
| `frame() -> Option<&mut [u8; 1024]>` | The display memory itself, 8 pixels per byte in ST7565 pages. The fastest way to draw scopes and waterfalls. |
| `bk_read`, `bk_write` | Raw BK4819 registers for anything the API does not cover. Writes that would key or retune the transmitter are refused. |
| `sweep(start, step, out, settle_us) -> usize` | Measures many channels in firmware, far faster than tuning from the app: 128 channels in under 100 ms at 350 µs each. Stops early on a key press. |
| `beep(hz, ms)` | A local tone from the speaker. Never transmitted. |
| `battery() -> Option<Battery>` | Percent and millivolts. |
| `backlight(Some(0..=10))`, `backlight(None)` | Your own brightness, or back to the owner's. |
| `random()`, `cycles()`, `stack_free()` | A seeded random number, a 48 MHz cycle counter for precise timing, and the stack left for you. |

### Level 3: transmitting

`transmit(frequency_10hz, Power) -> Result<Transmission, TxError>` keys up FM. The radio asks the owner once per run, keeps the app inside the owner's band profile, power, battery and time limit, and refuses on the receive-only image. See [transmitting apps](transmit.md).

```rust
let tx = r.transmit(r.frequency(), Power::Owner)?;
for &d in b"1234" {
    tx.dtmf(Some(d));
    r.delay_ms(100);
    tx.dtmf(None);
    r.delay_ms(80);
}
// Dropping `tx` unkeys, even on an early return.
```

`Transmission` has `tone(Some(hz))`, `dtmf(Some(symbol))`, `on_air()` and `end()`. Automatic apps such as beacons are allowed: The DTMF Beacon example sends an ID at a fixed interval.

### Layout helpers

`panel` draws a consistent instrument screen: `begin(r, title, status)` for the title bar, `hint(r, keys)` for the key bar (it also presents), `tiny`, `number` and `frequency` for labels and values.

## How the radio works

- **Processor.** A PY32F071 Cortex-M0+ at 48 MHz. No hardware divide and no floating point. Integer maths and shifts keep apps fast and small.
- **Receiver.** A BK4819 covers 18–1300 MHz. Retuning takes a few milliseconds. For a sweep, tune, wait about 10 ms, then read `rssi`.
- **Audio.** The sampler reads the receiver's audio output through a 12-bit ADC. `FmAudio` and `Discriminator` give a silent path for decoders. `Discriminator` is wide enough for 9600 bit/s data.
- **Broadcast FM.** A separate BK1080 chip. It shares the speaker with the main receiver, so the API switches between them for you.
- **Display.** A 128 × 64 ST7565 LCD driven in 8-pixel-high pages. Only changed pages are sent, so small updates are cheap.

## Big apps

Add `big = true` under `[package.metadata.clearwave]` and the app becomes a big app (API level 4). When you open it, the radio saves your settings and restarts into **app mode**: a lean start that restores your settings and gives the app most of the radio's RAM, then restarts back to the home screen when the app returns. The return takes well under a second.

| | Classic app | Big app |
| --- | --- | --- |
| Code, constants and initialised data | 4092 bytes | up to about 8 KB, stored in the same 8 KB slot as the assets |
| Whole RAM image, including static variables | 4 KB, no static variables | up to 9 KB, static variables allowed |
| Stack | about 2–4 KB | what the image leaves, at least 2 KB |
| Starts | at once | after a quick restart |

Static variables work as in any Rust program, so a big app can keep a waterfall history, a decoder state machine or a game level in memory. See [Spectrum](https://github.com/i12bp8/clearwave-apps/tree/main/radio-apps/spectrum) for a working big app. The radio checks the image against the stack it has and shows *App Damaged* rather than start an app that would not fit.

## Fitting in 4 KB

A classic app has 4092 bytes for code and constants and runs from RAM. It cannot have static variables: keep state on the stack or in the 32-byte store, or make it a big app. These keep any app small:

- Avoid `core::fmt`, `format!` and panics with messages. Use `panel::number` and byte strings.
- Avoid `/` and `%` on variables in hot paths. Multiply and shift instead. The FM Radio app divides by ten with `(x * 52429) >> 19`.
- Put tables and images in assets and read them with `asset_read`, then draw them with `blit`.
- Let the firmware do heavy work: `sweep` for scans, `frame` for bulk drawing, `line` and `text_width` instead of your own routines.
- Build in release mode. The workspace profile already uses `opt-level = "z"`, LTO and abort on panic.

A panic shows *App stopped*. On a radio this needs a restart. In the simulator, EXIT returns to Apps.

## Share with the community

Test the exact package in **Apps → Test a local app**, in the simulator and on your radio. Add a short description, a 128 × 64 screenshot and a button guide. See [the FM Radio manifest](https://github.com/i12bp8/clearwave-apps/blob/main/radio-apps/fm-radio/Cargo.toml) for the button metadata. Follow the [submission guide](https://github.com/i12bp8/clearwave-apps/blob/main/CONTRIBUTING.md) to request a review. A local test never publishes your app.

Apps are trusted native code with full access to the radio. Install only apps you trust.
