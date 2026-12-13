# ClearWave app runner

Test an installable ClearWave app (`.cwa`) with `cargo test` on a PC. The
runner loads the package into the same ARMv6-M interpreter as the browser
simulator (`simulator/src/app.rs`, included unchanged), so you can press keys,
advance time and check the 128×64 screen without a radio.

It models what the simulator models: the `Api` table, GPIO, SysTick and a
BK1080 broadcast FM receiver with four stations (88.2, 94.6, 101.5 and
106.0 MHz), plus a station on 145.525 MHz. It is not cycle-accurate and it
never transmits. Passing here does not replace a test on a radio.

## Use

Add it as a dev-dependency of a host-side test crate (app crates themselves
build only for `thumbv6m-none-eabi`):

```toml
[dev-dependencies]
clearwave-app-runner = { path = "../clearwave/simulator/runner" }
```

```rust
use clearwave_app_runner::{Key, Runner, Status};

#[test]
fn opens_and_exits() {
    let package = std::fs::read("target/app-candidates/my-app.cwa").unwrap();
    let mut app = Runner::load(&package).unwrap();
    app.run_ms(500);                    // let the app draw its first screen
    assert_eq!(app.status(), Status::Running);
    assert!(app.pixel(0, 0));           // or app.ink(x, y, w, h) > 0
    println!("{}", app.screen_ascii()); // 64 lines of `#` and `.`

    app.press(Key::Up);
    app.run_ms(100);
    app.assert_snapshot("tests/snapshots/after-up.pbm");

    app.press(Key::Exit);
    app.run_ms(500);
    assert_eq!(app.status(), Status::Finished);
}
```

| Call | Does |
| --- | --- |
| `Runner::load(bytes)` / `load_tuned(bytes, freq_10hz)` | Check the header and checksums as the radio does, then start the app (default 145.525 MHz). |
| `press(Key)` / `press_all(&[Key], gap_ms)` | Queue key presses (up to eight between `Api::key` reads). |
| `run_ms(n)` | Advance host time by `n` ms; stops early if the app returns or faults. |
| `set_signal(0..=8)` | Simulated signal strength. Default 5. |
| `status()` | `Running`, `Finished` (`main` returned) or `Stopped` (fault). |
| `pixel(x, y)`, `ink(x, y, w, h)`, `ink_total()` | Read the screen. |
| `screen_ascii()`, `screen_pbm()`, `framebuffer()` | Whole screen as text, P4 PBM (the `preview.pbm` format) or ST7565 pages. |
| `assert_snapshot(path)` | Compare with a PBM file; writes it when missing or when `CLEARWAVE_BLESS=1`. |
| `frames_presented()` | How many times the app called `Api::present`. |

`Key` is `Menu`, `Exit`, `Up`, `Down`, `Star`, `F`, `Side1`, `Side2` or
`Digit(0..=9)`; `Key::code()` gives the `Api::key` code.

## Tests in this repository

```sh
tools/build_apps.sh
cd simulator/runner
CARGO_TARGET_DIR=../../target/app-runner cargo test --offline
```

The FM Radio tests use `target/clearwave-simulator/apps/fm-radio.cwa` from a
site build and skip themselves when it is absent.

The scanner test uses the local starter package from `tools/build_apps.sh`.
It checks the time to the first visible peak, cursor movement, listening,
spacing changes and exit. The runner defaults to 74% battery with no
transmit region selected.
