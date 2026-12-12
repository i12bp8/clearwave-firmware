// SPDX-License-Identifier: Apache-2.0
use clearwave_ui::{DisplaySettings, Framebuffer, Key, RadioRequest, Screen, Ui};

#[path = "../fixtures/mod.rs"]
mod fixtures;

use fixtures::{CHANNELS, CONTROLS};

#[test]
fn launcher_wraps_and_exit_returns_one_screen() {
    let mut ui = fixtures::view(&[Key::Menu, Key::Up, Key::Menu]);
    assert_eq!(ui.screen(), Screen::Edit);
    assert_eq!(ui.press(Key::Exit, CONTROLS, CHANNELS), None);
    assert_eq!(ui.screen(), Screen::Launcher);
    assert_eq!(ui.press(Key::Exit, CONTROLS, CHANNELS), None);
    assert_eq!(ui.screen(), Screen::Radio);
    assert_eq!(ui.press(Key::Ptt, CONTROLS, CHANNELS), None);
    assert_eq!(ui.screen(), Screen::Radio);
}

#[test]
fn channel_selection_tunes_by_id_and_handles_a_changed_list() {
    let keys = [Key::Menu, Key::Menu, Key::Up];
    let mut ui = fixtures::view(&keys);
    assert_eq!(ui.screen(), Screen::Channels);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneChannel { id: CHANNELS[3].id })
    );
    assert_eq!(ui.screen(), Screen::Radio);

    let mut ui = fixtures::view(&keys);
    assert_eq!(ui.press(Key::Menu, CONTROLS, &[]), None);
    assert_eq!(ui.screen(), Screen::Channels);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, &CHANNELS[..1]),
        Some(RadioRequest::TuneChannel { id: CHANNELS[0].id })
    );
}

#[test]
fn keypad_supports_both_widths_and_cancels_incomplete_entry() {
    let mut ui = Ui::new(DisplaySettings::default());
    ui.press(Key::Digit(1), CONTROLS, CHANNELS);
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), None);
    assert_eq!(ui.screen(), Screen::Radio);
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    ui.press(Key::Menu, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Launcher);
    ui.press(Key::Exit, CONTROLS, CHANNELS);

    for (number, expected) in [
        (b"145525".as_slice(), 14_552_500),
        (b"1296500", 129_650_000),
    ] {
        for &digit in number {
            ui.press(Key::Digit(digit - b'0'), CONTROLS, CHANNELS);
        }
        assert_eq!(
            ui.press(Key::Menu, CONTROLS, CHANNELS),
            Some(RadioRequest::TuneFrequency {
                frequency_10hz: expected
            })
        );
    }

    for _ in 0..8 {
        ui.press(Key::Digit(0), CONTROLS, CHANNELS);
    }
    ui.press(Key::Digit(12), CONTROLS, CHANNELS);
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), None);
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), None);
    assert_eq!(ui.screen(), Screen::Launcher);
}

#[test]
fn display_settings_control_layout_and_invert_the_actual_pixels() {
    // Watch opens the editor (Up: Single to Dual, M applies); Screen switches.
    let ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(3),
        Key::Menu,
        Key::Up,
        Key::Menu,
        Key::Down,
        Key::Menu,
    ]);
    let settings = ui.display_settings();
    assert!(settings.dual_watch_layout);
    assert!(settings.inverted);

    // Reopen the radio with identical settings except output polarity.
    let mut normal = Framebuffer::new();
    let mut inverted = Framebuffer::new();
    Ui::new(settings).render(&mut inverted, fixtures::RADIO, CHANNELS);
    Ui::new(DisplaySettings {
        inverted: false,
        ..settings
    })
    .render(&mut normal, fixtures::RADIO, CHANNELS);
    assert!(
        normal
            .pages()
            .iter()
            .zip(inverted.pages())
            .all(|(&a, &b)| a == !b)
    );
}

#[test]
fn screenshots_match_the_reviewed_firmware_pixels() {
    use clearwave_ui::{HEIGHT, WIDTH};

    let expected: &[(&str, &[u8])] = &[
        ("radio", include_bytes!("snapshots/radio.pbm")),
        ("launcher", include_bytes!("snapshots/launcher.pbm")),
        ("channels", include_bytes!("snapshots/channels.pbm")),
        ("controls", include_bytes!("snapshots/controls.pbm")),
        ("settings", include_bytes!("snapshots/settings.pbm")),
        ("keypad", include_bytes!("snapshots/keypad.pbm")),
        ("dual", include_bytes!("snapshots/dual.pbm")),
    ];
    let mut frame = Framebuffer::new();
    assert_eq!(expected.len(), fixtures::VIEWS.len());
    for (&(name, keys), &(expected_name, pbm)) in fixtures::VIEWS.iter().zip(expected) {
        assert_eq!(name, expected_name);
        let bitmap = pbm.strip_prefix(b"P4\n128 64\n").unwrap();
        assert_eq!(bitmap.len(), WIDTH * HEIGHT / 8);
        fixtures::view(keys).render(&mut frame, fixtures::RADIO, CHANNELS);
        // CW_BLESS=1 rewrites the reviewed snapshots after an intended change.
        if std::env::var_os("CW_BLESS").is_some() {
            let mut out = b"P4\n128 64\n".to_vec();
            for y in 0..HEIGHT {
                for byte in 0..WIDTH / 8 {
                    out.push((0..8).fold(0u8, |b, bit| {
                        b << 1 | u8::from(frame.pixel(byte * 8 + bit, y))
                    }));
                }
            }
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/snapshots/");
            std::fs::write(format!("{path}{name}.pbm"), out).unwrap();
            continue;
        }
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let ink = bitmap[y * (WIDTH / 8) + x / 8] & (0x80 >> (x % 8)) != 0;
                assert_eq!(frame.pixel(x, y), ink, "{name} at ({x}, {y})");
            }
        }
    }
}

#[test]
fn radio_arrows_step_and_controls_request_the_next_value() {
    use clearwave_ui::{Modulation, STEPS_10HZ};

    let mut ui = Ui::new(DisplaySettings::default());
    assert_eq!(
        ui.press(Key::Up, CONTROLS, CHANNELS),
        Some(RadioRequest::Step { up: true })
    );
    assert_eq!(
        ui.press(Key::Down, CONTROLS, CHANNELS),
        Some(RadioRequest::Step { up: false })
    );
    // Arrows do nothing while a frequency is being typed.
    ui.press(Key::Digit(1), CONTROLS, CHANNELS);
    assert_eq!(ui.press(Key::Up, CONTROLS, CHANNELS), None);
    ui.press(Key::Exit, CONTROLS, CHANNELS);

    let mut ui = fixtures::view(&[Key::Menu, Key::Down, Key::Menu]);
    assert_eq!(ui.screen(), Screen::Controls);
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), None);
    assert_eq!(ui.press(Key::Up, CONTROLS, CHANNELS), None);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetSquelch { level: 4 })
    );
    let maximum = clearwave_ui::RadioControls {
        squelch: 9,
        ..CONTROLS
    };
    assert_eq!(ui.press(Key::Menu, maximum, CHANNELS), None);
    assert_eq!(ui.press(Key::Up, maximum, CHANNELS), None);
    assert_eq!(
        ui.press(Key::Menu, maximum, CHANNELS),
        Some(RadioRequest::SetSquelch { level: 9 })
    );
    assert_eq!(
        ui.press(Key::Digit(7), CONTROLS, CHANNELS),
        Some(RadioRequest::SetSquelch { level: 7 })
    );

    ui.press(Key::Down, CONTROLS, CHANNELS);
    assert_eq!(ui.press(Key::Digit(7), CONTROLS, CHANNELS), None);
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), None);
    assert_eq!(ui.press(Key::Up, CONTROLS, CHANNELS), None);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetStep { step_10hz: 1500 })
    );
    let widest = clearwave_ui::RadioControls {
        step_10hz: *STEPS_10HZ.last().unwrap(),
        ..CONTROLS
    };
    assert_eq!(ui.press(Key::Menu, widest, CHANNELS), None);
    assert_eq!(ui.press(Key::Up, widest, CHANNELS), None);
    assert_eq!(
        ui.press(Key::Menu, widest, CHANNELS),
        Some(RadioRequest::SetStep {
            step_10hz: STEPS_10HZ[0]
        })
    );

    ui.press(Key::Down, CONTROLS, CHANNELS);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetBandwidth { narrow: true })
    );
    ui.press(Key::Down, CONTROLS, CHANNELS);
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), None);
    assert_eq!(ui.press(Key::Up, CONTROLS, CHANNELS), None);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetModulation {
            modulation: Modulation::Am
        })
    );
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Launcher);
}

#[test]
fn shortcuts_return_home_and_star_repairs_a_frequency() {
    for (n, screen) in [
        (1, Screen::Channels),
        (2, Screen::Controls),
        (3, Screen::Settings),
    ] {
        let mut ui = fixtures::view(&[Key::Menu, Key::Digit(n)]);
        assert_eq!(ui.screen(), screen);
        ui.press(Key::Function, CONTROLS, CHANNELS);
        assert_eq!(ui.screen(), Screen::Radio);
    }
    for (key, screen) in [
        (Key::Star, Screen::Channels),
        (Key::Function, Screen::Controls),
    ] {
        let mut ui = fixtures::view(&[key]);
        assert_eq!(ui.screen(), screen);
        ui.press(Key::Exit, CONTROLS, CHANNELS);
        assert_eq!(ui.screen(), Screen::Radio);
    }
    let mut ui = Ui::new(DisplaySettings::default());
    for d in [1, 4, 5, 5, 2, 9] {
        ui.press(Key::Digit(d), CONTROLS, CHANNELS);
    }
    ui.press(Key::Star, CONTROLS, CHANNELS);
    ui.press(Key::Digit(5), CONTROLS, CHANNELS);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneFrequency {
            frequency_10hz: 14_552_500
        })
    );
}

#[test]
fn edit_down_previews_until_confirmed_and_exit_discards() {
    let mut ui = fixtures::view(&[Key::Function]);
    for key in [Key::Menu, Key::Down, Key::Exit] {
        assert_eq!(ui.press(key, CONTROLS, CHANNELS), None);
    }
    assert_eq!(ui.screen(), Screen::Controls);
    for key in [Key::Menu, Key::Down] {
        assert_eq!(ui.press(key, CONTROLS, CHANNELS), None);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetSquelch { level: 2 })
    );
    for key in [Key::Down, Key::Menu, Key::Down] {
        assert_eq!(ui.press(key, CONTROLS, CHANNELS), None);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetStep { step_10hz: 1000 })
    );
    for key in [Key::Down, Key::Down, Key::Menu, Key::Down] {
        assert_eq!(ui.press(key, CONTROLS, CHANNELS), None);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::SetModulation {
            modulation: clearwave_ui::Modulation::Usb
        })
    );
}

#[test]
fn glyphs_clear_selection_edges_and_status_icons() {
    let mut frame = Framebuffer::new();
    let mut radio = fixtures::RADIO;
    radio.vfo_a.name = b"WWWWWWWWWWWWWWWW";
    radio.vfo_a.frequency_10hz = 129_999_999;
    fixtures::view(&[]).render(&mut frame, radio, CHANNELS);
    for y in 0..10 {
        assert!((100..104).all(|x| !frame.pixel(x, y)));
    }
    for y in 16..31 {
        assert!(!frame.pixel(0, y) && !frame.pixel(127, y));
    }
    let channels = [clearwave_ui::Channel {
        id: 8,
        name: b"gypsy ridge",
        frequency_10hz: 129_999_999,
    }];
    for keys in [
        &[Key::Star][..],
        &[Key::Menu, Key::Digit(3)],
        &[Key::Function],
    ] {
        fixtures::view(keys).render(&mut frame, radio, &channels);
        for y in [12, 22] {
            assert!((4..124).all(|x| frame.pixel(x, y)), "row border at {y}");
        }
    }
}

#[test]
fn menu_icons_and_labels_invert_together() {
    let mut a = Framebuffer::new();
    let mut b = Framebuffer::new();
    fixtures::view(&[Key::Menu]).render(&mut a, fixtures::RADIO, CHANNELS);
    fixtures::view(&[Key::Menu, Key::Down]).render(&mut b, fixtures::RADIO, CHANNELS);
    for y in 0..55 {
        for x in 4..123 {
            let changed = (11..24).contains(&y) || (25..38).contains(&y);
            assert_eq!(a.pixel(x, y) != b.pixel(x, y), changed, "({x},{y})");
        }
    }
}

#[test]
fn custom_range_rejects_reversed_limits_and_wraps_in_both_directions() {
    let mut ui = fixtures::view(&[Key::Scan, Key::Up, Key::Menu]);
    let mut key = |k| ui.press(k, CONTROLS, CHANNELS);
    for value in [b"145500", b"145000"] {
        for &digit in value {
            key(Key::Digit(digit - b'0'));
        }
        assert_eq!(key(Key::Menu), None);
    }
    for _ in 0..6 {
        key(Key::Star);
    }
    for &digit in b"145525" {
        key(Key::Digit(digit - b'0'));
    }
    assert_eq!(key(Key::Menu), None);
    let at = |frequency_10hz| Some(RadioRequest::TuneFrequency { frequency_10hz });
    assert_eq!(key(Key::Menu), at(14_550_000));
    assert_eq!(key(Key::Down), at(14_552_500));
    assert_eq!(key(Key::Up), at(14_550_000));
    assert_eq!(key(Key::Up), at(14_551_250));
}

#[test]
fn settings_apply_and_cancel_and_scan_waits_for_quiet() {
    let mut ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(3),
        Key::Down,
        Key::Down,
        Key::Menu,
        Key::Up,
        Key::Exit,
    ]);
    assert_eq!(ui.backlight_ms(), 10000);
    for key in [Key::Menu, Key::Up, Key::Menu, Key::Function, Key::Scan] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(ui.backlight_ms(), 15000);
    ui.tick(u32::MAX - 300);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 12 })
    );
    assert_eq!(ui.scan_poll(true, CHANNELS), None);
    ui.tick(698);
    assert_eq!(ui.scan_poll(false, CHANNELS), None);
    ui.tick(699);
    assert_eq!(
        ui.scan_poll(false, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 20 })
    );
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert!(!ui.scanning());
    ui.press(Key::Scan, CONTROLS, &[]);
    assert_eq!(ui.press(Key::Menu, CONTROLS, &[]), None);
    assert!(!ui.scanning());
}

#[test]
fn apps_cannot_consume_exit_function_or_ptt() {
    let mut ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(8),
        Key::Menu,
    ]);
    assert_eq!(ui.screen(), Screen::App);
    assert_eq!(ui.press(Key::Ptt, CONTROLS, CHANNELS), None);
    assert!(ui.tick(100));
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Apps);
    assert!(!ui.tick(500));
    ui.press(Key::Digit(1), CONTROLS, CHANNELS);
    ui.press(Key::Digit(0), CONTROLS, CHANNELS);
    ui.press(Key::Function, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Radio);
}

#[test]
fn memory_number_is_one_based_and_sparse() {
    let mut ui = fixtures::view(&[Key::Star, Key::Digit(4), Key::Digit(3), Key::Menu]);
    assert_eq!(ui.screen(), Screen::Channels);
    ui.press(Key::Star, CONTROLS, CHANNELS);
    ui.press(Key::Digit(4), CONTROLS, CHANNELS);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 43 })
    );
}

#[test]
fn skip_is_scoped_to_one_scan_and_preserves_a_last_channel() {
    let channels = &CHANNELS[..2];
    let mut ui = Ui::new(DisplaySettings::default());
    let mut key = |k| ui.press(k, CONTROLS, channels);
    key(Key::Scan);
    let at = |id| Some(RadioRequest::TuneChannel { id });
    assert_eq!(key(Key::Menu), at(12));
    assert_eq!(key(Key::Star), at(20));
    assert_eq!(key(Key::Star), None);
    assert_eq!(key(Key::Up), at(20));
    key(Key::Exit);
    key(Key::Scan);
    assert_eq!(key(Key::Menu), at(12));
}

#[test]
fn number_shortcuts_and_side_scan_take_one_press_to_leave() {
    for number in 1..=5 {
        let ui = fixtures::view(&[Key::Menu, Key::Digit(number), Key::Exit]);
        assert_eq!(ui.screen(), Screen::Radio);
    }
    let mut ui = fixtures::view(&[Key::Scan]);
    assert!(ui.press(Key::Scan, CONTROLS, CHANNELS).is_some());
    assert!(ui.scanning());
    ui.press(Key::Scan, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Radio);
}

#[test]
fn quick_tuning_always_starts_at_squelch() {
    let mut ui = fixtures::view(&[Key::Function, Key::Down, Key::Function, Key::Function]);
    assert_eq!(
        ui.press(Key::Digit(0), CONTROLS, CHANNELS),
        Some(RadioRequest::SetSquelch { level: 0 })
    );
}

#[test]
fn recent_channels_are_unique_bounded_and_do_not_replace_digit_backspace() {
    use clearwave_ui::Channel;
    let channels: Vec<_> = (0..10)
        .map(|id| Channel {
            id: id * 7,
            name: b"TEST",
            frequency_10hz: 14_550_000,
        })
        .collect();
    let mut ui = Ui::new(DisplaySettings::default());
    for rank in (0..10).chain([7, 9, 9]) {
        ui.follow_channel(Some(rank));
    }
    let mut press = |key| ui.press(key, CONTROLS, &channels);
    for key in [Key::Star, Key::Star, Key::Digit(1), Key::Star] {
        press(key);
    }
    assert_eq!(press(Key::Menu), Some(RadioRequest::TuneChannel { id: 49 }));
    ui.follow_channel(Some(9));
    for key in [Key::Star, Key::Star, Key::Up, Key::Up] {
        ui.press(key, CONTROLS, &channels);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, &channels),
        Some(RadioRequest::TuneChannel { id: 14 })
    );
}

#[test]
fn sweep_measures_each_bin_then_tunes_the_peak_or_restores() {
    for center in [1_800_000, 14_552_500, 129_999_999, 130_000_000] {
        let mut ui = Ui::new(DisplaySettings::default());
        ui.set_center(center);
        for key in [Key::Menu, Key::Digit(5), Key::Digit(0), Key::Digit(1)] {
            assert_eq!(ui.press(key, CONTROLS, CHANNELS), None);
        }
        assert_eq!(ui.spectrum_probe(), Some(center));
        let mut seen = Vec::new();
        for n in 0..31 {
            let f = ui.spectrum_probe().unwrap();
            assert!((1_800_000..=130_000_000).contains(&f));
            assert!(!seen.contains(&f));
            seen.push(f);
            ui.spectrum_sample(if n == 4 { 8 } else { 1 });
        }
        assert_eq!(ui.spectrum_probe(), Some(center));
        ui.press(Key::Star, CONTROLS, CHANNELS);
        assert!(ui.spectrum_probe().is_none());
        assert_eq!(
            ui.press(Key::Menu, CONTROLS, CHANNELS),
            Some(RadioRequest::TuneFrequency {
                frequency_10hz: seen[4]
            })
        );
        assert_eq!(ui.screen(), Screen::Radio);
    }
}

#[test]
fn heard_merges_close_events_across_clock_wrap_and_ignores_browsing() {
    let mut ui = Ui::new(DisplaySettings::default());
    ui.tick(u32::MAX - 300);
    ui.observe(14_552_500, Some(12), 5);
    ui.tick(200);
    ui.observe(14_552_500, Some(12), 6);
    ui.tick(2000);
    ui.observe(43_392_000, None, 4);
    for key in [
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(3),
        Key::Up,
    ] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(ui.screen(), Screen::Heard);
    ui.observe(14_625_000, Some(43), 8);
    ui.press(Key::Down, CONTROLS, CHANNELS);
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneFrequency {
            frequency_10hz: 43_392_000
        })
    );
    for key in [
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(3),
        Key::Down,
    ] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 12 })
    );
}

#[test]
fn favorites_are_scannable_and_undo_restores_the_skipped_station() {
    let mut ui = Ui::new(DisplaySettings::default());
    let mut key = |k| ui.press(k, CONTROLS, CHANNELS);
    for k in [
        Key::Star,
        Key::Scan,
        Key::Down,
        Key::Down,
        Key::Scan,
        Key::Exit,
        Key::Scan,
        Key::Star,
        Key::Up,
        Key::Up,
        Key::Menu,
    ] {
        assert_eq!(key(k), None);
    }
    let at = |id| Some(RadioRequest::TuneChannel { id });
    assert_eq!(key(Key::Menu), at(12));
    assert_eq!(key(Key::Star), at(43));
    assert_eq!(key(Key::Up), at(43));
    assert_eq!(key(Key::Digit(0)), None);
    assert_eq!(key(Key::Up), at(12));
    assert_eq!(key(Key::Digit(1)), at(12));
    assert_eq!(key(Key::Up), at(20));
}

#[test]
fn priority_checks_alternate_without_losing_range_or_interrupting_calls() {
    let mut ui = Ui::new(DisplaySettings::default());
    for k in [
        Key::Star,
        Key::Scan,
        Key::Down,
        Key::Scan,
        Key::Exit,
        Key::Scan,
        Key::Down,
        Key::Digit(2),
        Key::Digit(2),
    ] {
        ui.press(k, CONTROLS, CHANNELS);
    }
    let freq = |i| {
        Some(RadioRequest::TuneFrequency {
            frequency_10hz: 14_400_000 + i * CONTROLS.step_10hz,
        })
    };
    assert_eq!(ui.press(Key::Menu, CONTROLS, CHANNELS), freq(0));
    for i in 1..4 {
        ui.tick(i * 150);
        assert_eq!(ui.scan_poll(false, CHANNELS), freq(i));
    }
    ui.tick(600);
    assert_eq!(
        ui.scan_poll(false, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 12 })
    );
    ui.tick(900);
    assert_eq!(ui.scan_poll(true, CHANNELS), None);
    ui.tick(1899);
    assert_eq!(ui.scan_poll(false, CHANNELS), None);
    for i in 4..8 {
        ui.tick(1900 + (i - 4) * 150);
        assert_eq!(ui.scan_poll(false, CHANNELS), freq(i));
    }
    ui.tick(2500);
    assert_eq!(
        ui.scan_poll(false, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 20 })
    );
    assert_eq!(ui.press(Key::Star, CONTROLS, CHANNELS), freq(8));
    for i in 9..12 {
        ui.tick(2500 + (i - 8) * 150);
        assert_eq!(ui.scan_poll(false, CHANNELS), freq(i));
    }
    ui.tick(3100);
    assert_eq!(
        ui.scan_poll(false, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 12 })
    );
    assert_eq!(ui.press(Key::Star, CONTROLS, CHANNELS), freq(12));
    for i in 13..18 {
        ui.tick(3100 + (i - 12) * 150);
        assert_eq!(ui.scan_poll(false, CHANNELS), freq(i));
    }
}

#[test]
fn every_resume_delay_and_timer_obeys_its_deadline_across_clock_wrap() {
    for index in 0..=105 {
        let mut ui = Ui::new(DisplaySettings::default());
        // 5 selects Scan resume; 0 in its editor jumps to the first value.
        for k in [
            Key::Menu,
            Key::Digit(3),
            Key::Digit(5),
            Key::Menu,
            Key::Digit(0),
        ] {
            ui.press(k, CONTROLS, CHANNELS);
        }
        for _ in 0..index {
            ui.press(Key::Up, CONTROLS, CHANNELS);
        }
        let mut frame = Framebuffer::new();
        ui.render(&mut frame, fixtures::RADIO, CHANNELS);
        for k in [Key::Menu, Key::Function, Key::Scan, Key::Menu] {
            ui.press(k, CONTROLS, CHANNELS);
        }
        let start = u32::MAX - 100;
        ui.tick(start);
        assert_eq!(ui.scan_poll(true, CHANNELS), None);
        if index == 105 {
            assert_eq!(ui.screen(), Screen::Radio);
            continue;
        }
        assert!(ui.scan_held());
        ui.tick(start.wrapping_add(50));
        assert_eq!(ui.scan_poll(true, CHANNELS), None);
        let timed = index > 80;
        let wait = if timed {
            (index - 80) * 5000
        } else {
            index * 250 + 50
        };
        ui.tick(start.wrapping_add(wait - 1));
        assert_eq!(ui.scan_poll(timed || index == 0, CHANNELS), None);
        ui.tick(start.wrapping_add(wait));
        assert_eq!(
            ui.scan_poll(timed, CHANNELS),
            Some(RadioRequest::TuneChannel { id: 20 }),
            "index {index}"
        );
    }
}

#[test]
fn lock_blocks_tuning_and_only_accepts_a_fresh_unlock_sequence() {
    let mut ui = fixtures::view(&[Key::Menu, Key::Star]);
    assert!(ui.locked());
    for k in [
        Key::Up,
        Key::Down,
        Key::Function,
        Key::Exit,
        Key::Digit(2),
        Key::LowerSide,
        Key::Scan,
        Key::Star,
    ] {
        assert_eq!(ui.press(k, CONTROLS, CHANNELS), None);
        assert_eq!(ui.screen(), Screen::Radio);
        assert!(!ui.entering_digits());
    }
    ui.tick(u32::MAX - 1000);
    ui.press(Key::Menu, CONTROLS, CHANNELS);
    assert!(ui.unlock_pending());
    assert!(ui.tick(1499));
    ui.press(Key::Star, CONTROLS, CHANNELS);
    assert!(ui.locked());
    ui.press(Key::Menu, CONTROLS, CHANNELS);
    ui.press(Key::Star, CONTROLS, CHANNELS);
    assert!(!ui.locked());
    assert_eq!(
        ui.press(Key::Down, CONTROLS, CHANNELS),
        Some(RadioRequest::Step { up: false })
    );
}

#[test]
fn automatic_lock_respects_idle_deadline_and_does_not_interrupt_entry() {
    let mut ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(3),
        Key::Star,
        Key::Menu,
        Key::Up,
        Key::Menu,
        Key::Function,
    ]);
    ui.tick(14999);
    assert!(!ui.locked());
    ui.press(Key::Digit(4), CONTROLS, CHANNELS);
    ui.tick(50000);
    assert!(!ui.locked());
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    ui.tick(64999);
    assert!(!ui.locked());
    assert!(ui.tick(65000));
    assert!(ui.locked());
}
#[test]
fn side_shortcuts_are_independent_and_cancel_discards_an_edit() {
    let mut ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(3),
        Key::Star,
        Key::Down,
        Key::Menu,
        // Down wraps to Reverse, the last action; once more reaches Lock.
        Key::Down,
        Key::Down,
        Key::Menu,
        Key::Down,
        Key::Menu,
        Key::Up,
        Key::Exit,
        Key::Function,
    ]);
    ui.press(Key::LowerSide, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Controls);
    ui.press(Key::Function, CONTROLS, CHANNELS);
    ui.press(Key::Scan, CONTROLS, CHANNELS);
    assert!(ui.locked());
}

#[test]
fn imported_timers_include_off_always_and_every_lock_interval() {
    for code in 0..=61 {
        let mut ui = Ui::new(DisplaySettings::default());
        ui.load_timers(code, 0, 4);
        assert_eq!(
            ui.backlight_ms(),
            if code == 61 {
                u32::MAX
            } else {
                u32::from(code) * 5000
            }
        );
    }
    for code in 0..=40 {
        let mut ui = Ui::new(DisplaySettings::default());
        ui.load_timers(2, code, 4);
        let limit = if code == 0 {
            u32::MAX
        } else {
            u32::from(code) * 15000
        };
        ui.tick(limit - 1);
        assert!(!ui.locked());
        ui.tick(limit);
        assert_eq!(ui.locked(), code != 0);
    }
}

#[test]
fn battery_modes_cancel_and_apply_without_retuning_or_changing_the_station() {
    let mut ui = Ui::new(DisplaySettings::default());
    ui.voltage(760);
    let render = |ui: &Ui| {
        let mut f = Framebuffer::new();
        ui.render(&mut f, fixtures::RADIO, CHANNELS);
        *f.pages()
    };
    let home = render(&ui);
    for k in [
        Key::Menu,
        Key::Digit(7),
        Key::Star,
        Key::Menu,
        Key::Up,
        Key::Exit,
        Key::Exit,
    ] {
        assert_eq!(ui.press(k, CONTROLS, CHANNELS), None);
    }
    assert!(ui.light_on_receive());
    assert_eq!(home, render(&ui));
    let mut previous = home;
    for _ in 0..3 {
        for k in [
            Key::Menu,
            Key::Digit(7),
            Key::Menu,
            Key::Up,
            Key::Menu,
            Key::Exit,
        ] {
            assert_eq!(ui.press(k, CONTROLS, CHANNELS), None);
        }
        let current = render(&ui);
        assert_ne!(previous, current);
        assert_eq!(&current[128..], &home[128..]);
        previous = current;
    }
    assert_eq!(previous, home);
}

#[test]
fn minimized_tools_tick_across_wrap_without_repainting_home_until_completion() {
    let mut ui = Ui::new(DisplaySettings::default());
    ui.tick(u32::MAX - 499);
    for k in [
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(9),
        Key::Digit(1),
        Key::Menu,
        Key::Function,
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(8),
        Key::Menu,
        Key::Function,
    ] {
        assert_eq!(ui.press(k, CONTROLS, CHANNELS), None);
    }
    assert_eq!(ui.screen(), Screen::Radio);
    assert!(!ui.tick(499));
    assert!(ui.tick(500));
    assert!(ui.alert().is_some());
    assert!(!ui.tick(800));
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert!(ui.alert().is_none());
    for k in [Key::Menu, Key::Digit(5), Key::Digit(0), Key::Digit(8)] {
        ui.press(k, CONTROLS, CHANNELS);
    }
    assert!(ui.tick(900), "stopwatch should still be running");
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert!(!ui.tick(2000));
}

#[test]
fn transmit_settings_start_receive_only_and_edit_like_other_screens() {
    use clearwave_ui::bandplan::Region;
    use clearwave_ui::txpower::Level;
    let mut ui = fixtures::view(&[Key::Menu, Key::Digit(8)]);
    assert_eq!(ui.screen(), Screen::Transmit);
    let plan = ui.tx_plan();
    assert_eq!(
        (plan.region, plan.level, plan.timeout_ms),
        (Region::None, Level::Mid, 60_000)
    );
    // 1 selects Band, M opens the editor, Up twice passes Wide to USA ham; EXIT discards.
    for key in [Key::Digit(1), Key::Menu, Key::Up, Key::Up, Key::Exit] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(ui.tx_plan().region, Region::None);
    for key in [Key::Menu, Key::Up, Key::Up, Key::Menu] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(ui.tx_plan().region, Region::UnitedStates);
    // Power: Down from Mid is Low 5. Time limit: Up from 1 min is 2 min.
    // Legal limits switches in place.
    for key in [
        Key::Down,
        Key::Menu,
        Key::Down,
        Key::Menu,
        Key::Digit(3),
        Key::Menu,
        Key::Up,
        Key::Menu,
    ] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert!(ui.tx_plan().legal_limits);
    ui.press(Key::Digit(4), CONTROLS, CHANNELS);
    ui.press(Key::Menu, CONTROLS, CHANNELS);
    assert!(!ui.tx_plan().legal_limits);
    let plan = ui.tx_plan();
    assert_eq!((plan.level, plan.timeout_ms), (Level::Low5, 120_000));
    // Opened from the menu shortcut, EXIT returns home.
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Radio);
}

#[test]
fn a_side_key_can_toggle_repeater_reverse() {
    let mut ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(3),
        Key::Star,
        Key::Down,
        Key::Menu,
        Key::Down,
        Key::Menu,
        Key::Exit,
        Key::Function,
    ]);
    assert_eq!(
        ui.press(Key::Scan, CONTROLS, CHANNELS),
        Some(RadioRequest::ToggleReverse)
    );
}

#[test]
fn settings_links_open_every_page_and_exit_returns_to_settings() {
    for (digit, screen) in [
        (7, Screen::Sound),
        (9, Screen::Power),
        (0, Screen::Transmit),
    ] {
        let mut ui = fixtures::view(&[Key::Menu, Key::Digit(3), Key::Digit(digit), Key::Menu]);
        assert_eq!(ui.screen(), screen, "row {digit}");
        ui.press(Key::Exit, CONTROLS, CHANNELS);
        assert_eq!(ui.screen(), Screen::Settings, "back from row {digit}");
    }
    // Keys opens from its row too, and EXIT lands back on that row.
    // Channel bank is the last row, one below Transmit.
    let mut ui = fixtures::view(&[
        Key::Menu,
        Key::Digit(3),
        Key::Digit(0),
        Key::Down,
        Key::Menu,
    ]);
    assert_eq!(ui.screen(), Screen::Banks);
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Settings);
    let mut ui = fixtures::view(&[Key::Menu, Key::Digit(3), Key::Digit(8), Key::Menu]);
    assert!(ui.key_settings());
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    assert!(!ui.key_settings());
    assert_eq!(ui.screen(), Screen::Settings);
}

#[test]
fn app_groups_share_numeric_shortcuts_and_require_local_cable_confirmation() {
    let mut ui = fixtures::view(&[Key::Menu, Key::Digit(5), Key::Menu]);
    assert_eq!(ui.screen(), Screen::Spectrum);
    for k in [Key::Exit, Key::Star, Key::Menu] {
        ui.press(k, CONTROLS, CHANNELS);
    }
    assert_eq!(ui.screen(), Screen::Instrument);
    assert!(ui.listening_app());
    for k in [Key::Exit, Key::Digit(1), Key::Digit(1)] {
        ui.press(k, CONTROLS, CHANNELS);
    }
    assert_eq!(ui.screen(), Screen::Cable);
    assert!(!ui.cable_open());
    ui.press(Key::Menu, CONTROLS, CHANNELS);
    assert!(ui.cable_open());
    ui.tick(60_000);
    assert!(!ui.cable_open());
    ui.press(Key::Exit, CONTROLS, CHANNELS);
    ui.press(Key::Digit(0), CONTROLS, CHANNELS);
    ui.press(Key::Digit(3), CONTROLS, CHANNELS);
    assert_eq!(ui.screen(), Screen::Heard);
}

#[test]
fn activity_filters_cannot_recall_an_invisible_station() {
    let mut ui = fixtures::view(&[]);
    ui.observe(14_552_500, Some(12), 6);
    ui.observe(43_392_000, None, 2);
    for key in [
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(3),
        Key::Star,
    ] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneChannel { id: 12 })
    );
    for key in [
        Key::Menu,
        Key::Digit(5),
        Key::Digit(0),
        Key::Digit(3),
        Key::Star,
        Key::Star,
    ] {
        ui.press(key, CONTROLS, CHANNELS);
    }
    assert_eq!(
        ui.press(Key::Menu, CONTROLS, CHANNELS),
        Some(RadioRequest::TuneFrequency {
            frequency_10hz: 43_392_000
        })
    );
}

#[test]
fn app_codes_match_browsing_across_groups_and_wait_for_both_digits() {
    for code in 1..=12 {
        let mut direct = fixtures::view(&[Key::Menu, Key::Digit(5), Key::Star]);
        for digit in [0, 0, 9, 9, 1] {
            direct.press(Key::Digit(digit), CONTROLS, CHANNELS);
            assert_eq!(direct.screen(), Screen::Apps);
        }
        direct.press(Key::Exit, CONTROLS, CHANNELS);
        direct.press(Key::Digit(code / 10), CONTROLS, CHANNELS);
        direct.tick(5000);
        assert_eq!(direct.screen(), Screen::Apps);
        let mut arrows = fixtures::view(&[Key::Menu, Key::Digit(5)]);
        for _ in 1..code {
            arrows.press(Key::Down, CONTROLS, CHANNELS);
        }
        assert_eq!(
            direct.press(Key::Digit(code % 10), CONTROLS, CHANNELS),
            arrows.press(Key::Menu, CONTROLS, CHANNELS)
        );
        assert_ne!(direct.screen(), Screen::Apps);
        assert_eq!(direct.screen(), arrows.screen());
        let mut a = Framebuffer::new();
        let mut b = Framebuffer::new();
        direct.render(&mut a, fixtures::RADIO, CHANNELS);
        arrows.render(&mut b, fixtures::RADIO, CHANNELS);
        assert_eq!(a.pages(), b.pages());
    }
}
