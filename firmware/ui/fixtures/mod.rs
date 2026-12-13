// SPDX-License-Identifier: Apache-2.0
use clearwave_ui::{Channel, DisplaySettings, Key, Modulation, RadioControls, RadioView, Ui, Vfo};

pub const CHANNELS: &[Channel<'static>] = &[
    Channel {
        id: 12,
        name: b"RIDGE",
        frequency_10hz: 14_552_500,
    },
    Channel {
        id: 20,
        name: b"LOOKOUT",
        frequency_10hz: 43_392_000,
    },
    Channel {
        id: 43,
        name: b"RIVER",
        frequency_10hz: 14_625_000,
    },
    Channel {
        id: 61,
        name: b"NORTH",
        frequency_10hz: 43_750_000,
    },
];

pub const CONTROLS: RadioControls = RadioControls {
    squelch: 3,
    step_10hz: 1250,
    narrow: false,
    modulation: Modulation::Fm,
};

pub const RADIO: RadioView<'static> = RadioView {
    vfo_a: Vfo {
        repeater: clearwave_ui::repeater::Repeater::NONE,
        frequency_10hz: CHANNELS[0].frequency_10hz,
        name: CHANNELS[0].name,
        modulation: Modulation::Fm,
        receiving: true,
        signal_segments: 5,
    },
    vfo_b: Some(Vfo {
        repeater: clearwave_ui::repeater::Repeater::NONE,
        frequency_10hz: CHANNELS[1].frequency_10hz,
        name: CHANNELS[1].name,
        modulation: Modulation::Fm,
        receiving: false,
        signal_segments: 0,
    }),
    active_b: false,
    battery_percent: 74,
    controls: CONTROLS,
};

pub const VIEWS: &[(&str, &[Key])] = &[
    ("apps_empty", &[Key::Menu, Key::Digit(5)]),
    ("banks", &[Key::Menu, Key::Digit(6)]),
    ("radio", &[]),
    ("launcher", &[Key::Menu]),
    ("channels", &[Key::Menu, Key::Menu, Key::Down, Key::Down]),
    ("controls", &[Key::Menu, Key::Down, Key::Menu, Key::Down]),
    ("settings", &[Key::Menu, Key::Digit(3)]),
    (
        "keypad",
        &[Key::Digit(1), Key::Digit(4), Key::Digit(5), Key::Digit(5)],
    ),
    (
        "dual",
        &[Key::Menu, Key::Digit(3), Key::Menu, Key::Up, Key::Menu, Key::Exit, Key::Exit],
    ),
];

pub fn view(keys: &[Key]) -> Ui {
    let mut ui = Ui::new(DisplaySettings::default());
    for &key in keys {
        assert_eq!(ui.press(key, CONTROLS, CHANNELS), None);
    }
    ui
}
