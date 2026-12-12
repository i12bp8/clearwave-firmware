// SPDX-License-Identifier: Apache-2.0
//! Installed apps: the list the host reports, and the progress of an install
//! Radio Lab confirmed. A stalled install gives up after five seconds; EXIT
//! cancels it. Either way the slot stays blank, since the header goes last.
use super::{Key, RadioRequest, Screen, Ui};

pub const MAX_INSTALLED: usize = clearwave_core::app::SLOTS as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage {
    Review,
    Receiving { done: u32, total: u32 },
    Finished(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Install,
    /// Replaces an installed app with the same name.
    Update,
}

#[derive(Clone, Copy)]
pub(super) struct Offer {
    pub name: [u8; 16],
    pub bytes: u32,
    pub action: Action,
    pub stage: Stage,
}

pub(super) struct Installed {
    pub apps: [u8; MAX_INSTALLED],
    pub len: usize,
    pub first: usize,
    pub labels: [[u8; 16]; 3],
    pub offer: Option<Offer>,
    /// The screen to return to after an install, and when it last moved.
    pub back: Screen,
    pub at: u32,
}

/// No data for this long abandons an install.
pub const STALL_MS: u32 = 5_000;
/// The result stays on screen this long.
const RESULT_MS: u32 = 1_500;

impl Installed {
    pub const fn new() -> Self {
        Self {
            back: Screen::Apps,
            at: 0,
            apps: [0; MAX_INSTALLED],
            first: 0,
            labels: [[0; 16]; 3],
            len: 0,
            offer: None,
        }
    }
}

pub(super) fn trimmed(b: &[u8]) -> &[u8] {
    &b[..b.iter().position(|&c| c == 0).unwrap_or(b.len())]
}

impl Ui {
    /// Scan directly into the menu to avoid a second copy on the MCU stack.
    pub fn refresh_installed(
        &mut self,
        scan: impl FnOnce(&mut [u8; MAX_INSTALLED]) -> (usize, usize),
    ) -> usize {
        let (count, capacity) = scan(&mut self.installed.apps);
        self.installed.len = count.min(MAX_INSTALLED);
        capacity.min(MAX_INSTALLED)
    }

    pub fn installed(&self) -> &[u8] {
        &self.installed.apps[..self.installed.len]
    }

    /// Keep a byte per app plus only the three visible titles in RAM.
    pub fn load_app_labels(&mut self, mut read: impl FnMut(u8) -> Option<[u8; 16]>) {
        let (start, count, offset) = self.app_window();
        self.installed.first = start + offset;
        for row in 0..count.min(3) {
            let pos = self.installed.first + row;
            if let Some(i) = pos.checked_sub(super::APP_COUNT) {
                self.installed.labels[row] = read(self.installed.apps[i]).unwrap_or([0; 16]);
            }
        }
    }

    pub(super) fn app_window(&self) -> (usize, usize, usize) {
        let pos = super::app_position(self.app_index);
        if let super::AppInput::First(d) = self.app_input {
            let matches = super::matching_apps(d, self.app_total());
            let offset = pos.saturating_sub(matches.start).min(matches.len().saturating_sub(3));
            (matches.start, matches.len(), offset)
        } else {
            let group = super::app_group(pos);
            let start = super::GROUP_START[group];
            let end = super::GROUP_START.get(group + 1).copied().unwrap_or(self.app_total());
            let count = end - start;
            let offset = (pos - start).saturating_sub(1).min(count.saturating_sub(3));
            (start, count, offset)
        }
    }

    /// A linked Lab offers an app. Shows the review screen; nothing is written
    /// until the owner presses M. Returns false when the radio cannot accept now.
    pub fn install_offer(&mut self, name: [u8; 16], _version: [u8; 8], bytes: u32, update: bool) -> bool {
        if !self.lab_linked() || self.locked() {
            return false;
        }
        self.installed.offer = Some(super::installed::Offer {
            name,
            bytes,
            action: if update { Action::Update } else { Action::Install },
            stage: Stage::Review,
        });
        if self.screen != Screen::Install {
            self.installed.back = self.screen;
        }
        self.installed.at = self.now;
        self.screen = Screen::Install;
        true
    }


    pub fn install_progress(&mut self, done: u32, total: u32) {
        if let Some(o) = self.installed.offer.as_mut() {
            o.stage = Stage::Receiving { done, total };
        }
        self.installed.at = self.now;
    }

    pub fn install_finished(&mut self, ok: bool) {
        if let Some(o) = self.installed.offer.as_mut() {
            o.stage = Stage::Finished(ok);
        }
        self.installed.at = self.now;
    }

    /// Called every tick: give up on a stalled install, and leave the result
    /// screen on its own. Returns true when the screen changed.
    pub(super) fn install_tick(&mut self, now: u32) -> bool {
        let elapsed = now.wrapping_sub(self.installed.at);
        match self.installed.offer.map(|o| o.stage) {
            Some(Stage::Receiving { .. }) if elapsed >= STALL_MS => {
                self.install_finished(false);
                true
            }
            Some(Stage::Finished(_)) if self.screen == Screen::Install && elapsed >= RESULT_MS => {
                self.installed.offer = None;
                self.screen = self.installed.back;
                true
            }
            _ => false,
        }
    }

    /// True once the last install finished; its result screen can be replaced.
    pub fn install_done(&self) -> bool {
        matches!(self.installed.offer.map(|o| o.stage), Some(Stage::Finished(_)))
    }

    /// True while an approved install is receiving data.
    pub fn installing(&self) -> bool {
        matches!(self.installed.offer.map(|o| o.stage), Some(Stage::Receiving { .. }))
    }

    pub(super) fn install_key(&mut self, key: Key) -> Option<RadioRequest> {
        let offer = self.installed.offer?;
        match (offer.stage, key) {
            (Stage::Review, Key::Menu) => {
                self.installed.offer = Some(Offer {
                    stage: Stage::Receiving { done: 0, total: offer.bytes },
                    ..offer
                });
                Some(RadioRequest::InstallApp(true))
            }
            (Stage::Review, Key::Exit | Key::Function) => {
                self.installed.offer = None;
                self.screen = Screen::Apps;
                Some(RadioRequest::InstallApp(false))
            }
            // EXIT stops an install in progress; the slot stays blank.
            (Stage::Receiving { .. }, Key::Exit) => {
                self.install_finished(false);
                None
            }
            (Stage::Finished(_), _) => {
                self.installed.offer = None;
                self.screen = self.installed.back;
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stalled_or_cancelled_install_gives_up_and_the_result_leaves_on_its_own() {
        let mut ui = Ui::new(Default::default());
        ui.screen = Screen::Channels;
        assert!(ui.install_offer(*b"Meter\0\0\0\0\0\0\0\0\0\0\0", [0; 8], 100, false));
        ui.install_progress(0, 100);
        ui.tick(1_000);
        ui.install_progress(50, 100);
        assert!(ui.installing());
        ui.tick(1_000 + STALL_MS - 1);
        assert!(ui.installing(), "gave up while data was still arriving");
        ui.tick(1_000 + STALL_MS);
        assert!(!ui.installing() && ui.install_done(), "a stalled install kept waiting");
        ui.tick(1_000 + STALL_MS + RESULT_MS);
        assert_eq!(ui.screen, Screen::Channels, "did not return to the previous screen");
        // EXIT on the radio cancels a transfer in progress.
        assert!(ui.install_offer(*b"Meter\0\0\0\0\0\0\0\0\0\0\0", [0; 8], 100, false));
        ui.install_progress(10, 100);
        assert_eq!(ui.install_key(Key::Exit), None);
        assert!(!ui.installing() && ui.install_done());
    }
}
