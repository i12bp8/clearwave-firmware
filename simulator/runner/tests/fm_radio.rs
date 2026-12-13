// SPDX-License-Identifier: Apache-2.0
//! Uses only the public API, as an app developer's test would.
use clearwave_app_runner::{Key, Runner, Status};

#[test]
fn fm_radio_opens_and_leaves_on_exit() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/clearwave-simulator/apps/fm-radio.cwa"
    );
    let Ok(package) = std::fs::read(path) else {
        eprintln!("skipped: {path} not built");
        return;
    };
    let mut app = Runner::load(&package).unwrap();
    app.run_ms(1_000);
    assert_eq!(app.status(), Status::Running);
    let screen = app.screen_ascii();
    assert_eq!(screen.lines().count(), 64);
    assert!(screen.lines().all(|l| l.len() == 128));
    assert!(screen.contains('#'), "blank screen:\n{screen}");
    // Tuning down redraws the screen.
    let before = app.screen_pbm();
    app.press_all(&[Key::Down, Key::Down], 200);
    assert_eq!(app.status(), Status::Running);
    assert_ne!(app.screen_pbm(), before, "Down did not change the screen");
    app.press(Key::Exit);
    app.run_ms(1_000);
    assert_eq!(app.status(), Status::Finished);
}
