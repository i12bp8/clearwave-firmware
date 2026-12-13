// SPDX-License-Identifier: Apache-2.0
use clearwave_app_runner::{Key, Runner, Status};

#[test]
fn scanner_finds_a_peak_and_resumes_after_listening() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/app-candidates/starter-scanner.cwa"
    );
    let package = std::fs::read(path).expect("run tools/build_apps.sh first");
    // Put the simulator's 145.525 MHz station eight bars above center.
    let mut app = Runner::load_tuned(&package, 14_542_500).unwrap();
    app.set_signal(8);
    let mut elapsed = 0;
    while elapsed < 1500 && app.ink(96, 25, 3, 25) < 30 {
        app.run_ms(10);
        elapsed += 10;
    }
    println!("Peak visible at {elapsed} ms");
    assert!(elapsed <= 100);
    app.press_all(&[Key::Star], 100);
    assert_eq!(app.ink(96, 53, 3, 2), 6);
    app.press_all(&[Key::Menu, Key::Down], 100);
    assert_eq!(app.ink(92, 53, 3, 2), 6);
    app.press_all(&[Key::Menu, Key::Digit(1), Key::Star], 250);
    assert_eq!(app.ink(80, 53, 3, 2), 6);
    app.press_all(&[Key::Exit], 200);
    assert_eq!(app.status(), Status::Finished);
}
