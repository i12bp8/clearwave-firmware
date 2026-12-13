// SPDX-License-Identifier: Apache-2.0
use clearwave_app_runner::{Key, Runner};

#[test]
fn pulse_round_trip() {
    let read = |name| std::fs::read(format!("../../target/app-candidates/{name}.cwa")).unwrap();
    let mut r = Runner::load(&read("pulse-scope")).unwrap();
    assert_eq!(r.add_package(&read("pulse-log")).unwrap(), 1);
    assert!(r.add_package(&read("pulse-log")).is_err());
    r.run_ms(500);
    assert!(r.is_running() && r.frames_presented() > 0 && r.profile()[1] > 0);
    r.press_all(&[Key::Digit(1), Key::Menu], 350);
    assert_eq!(r.slot(), 1);
    r.press_all(&[Key::Menu, Key::Digit(1), Key::Digit(2)], 350);
    assert_eq!(r.slot(), 0);
    r.press_all(&[Key::Exit], 300);
    assert!(!r.is_running());
}
