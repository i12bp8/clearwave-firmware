// SPDX-License-Identifier: Apache-2.0
//! Reference LCD pages for the emulator. Empty stdin selects the storage error.
//! Decode the logical backup directly, independently of the SPI storage reader.
use clearwave_ui::{Channel, DisplaySettings, Framebuffer, Key, Ui};
use std::io::{self, Read, Write};

#[allow(dead_code)]
#[path = "../../ui/fixtures/mod.rs"]
mod fixtures;

fn main() {
    let mut data = Vec::new();
    io::stdin().read_to_end(&mut data).unwrap();
    let mut ui = Ui::new(DisplaySettings::default());
    let mut radio = fixtures::RADIO;
    let mut channels = Vec::new();
    if data.is_empty() {
        radio.vfo_a.name = b"NO STORAGE";
        radio.vfo_a.frequency_10hz = 14_550_000;
        radio.vfo_a.receiving = false;
        radio.vfo_a.signal_segments = 0;
    } else {
        assert_eq!(data.len(), 0xb000);
        for id in 0..1024 {
            if data[0x8000 + id * 2] & 7 == 7 {
                continue;
            }
            let at = id * 16;
            let name = &data[0x4000 + at..0x400a + at];
            let end = name
                .iter()
                .position(|c| !(32..=127).contains(c))
                .unwrap_or(10);
            let len = name[..end]
                .iter()
                .rposition(|&c| c != b' ')
                .map_or(0, |i| i + 1);
            channels.push(Channel {
                id: id as u16,
                frequency_10hz: u32::from_le_bytes(data[at..at + 4].try_into().unwrap()),
                name: &name[..len],
            });
        }
        assert!(!channels.is_empty(), "backup has no channels");
        let at = if data[0xa0c3] == 1 { 0xa016 } else { 0xa010 };
        let active = u16::from_le_bytes([data[at], data[at + 1]]);
        ui.follow_channel(channels.iter().position(|row| {
            row.id == active && (1_800_000..=130_000_000).contains(&row.frequency_10hz)
        }));
        for key in [Key::Menu, Key::Menu] {
            ui.press(key, radio.controls, &channels);
        }
    }
    let mut frame = Framebuffer::new();
    ui.render(&mut frame, radio, &channels);
    io::stdout().write_all(frame.pages()).unwrap();
}
