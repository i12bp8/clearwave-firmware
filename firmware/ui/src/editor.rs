// SPDX-License-Identifier: Apache-2.0
//! The Edit channel page (M 9) and its name entry. The host performs the
//! write through [`RadioRequest`] and reports the current channel with
//! [`Ui::set_edit_target`].
use super::{Key, RadioRequest, Screen, Ui};

/// Multi-tap letters for each digit, phone style.
const TAPS: [&[u8]; 10] = [
    b" 0", b"1.-/", b"ABC2", b"DEF3", b"GHI4", b"JKL5", b"MNO6", b"PQRS7", b"TUV8", b"WXYZ9",
];
/// The ▲▼ alphabet for one-handed entry.
const ALPHABET: &[u8] = b" ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-./";
pub const NAME_MAX: usize = 10;
pub(super) const ROWS: usize = 4;
const TAP_MS: u32 = 1_000;

/// The channel the active side is on, as the host knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EditTarget {
    pub id: u16,
    pub list: u8,
    pub name: [u8; NAME_MAX],
    pub len: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    List,
    Name { saving: bool },
    ScanList(u8),
    ConfirmDelete,
}

pub(super) struct Editor {
    pub row: usize,
    pub mode: Mode,
    pub target: Option<EditTarget>,
    pub name: [u8; NAME_MAX],
    pub len: usize,
    last_tap: Option<(u8, u32)>,
    /// Set by the host after a write: true when it worked.
    pub result: Option<bool>,
}

impl Editor {
    pub const fn new() -> Self {
        Self {
            row: 0,
            mode: Mode::List,
            target: None,
            name: [b' '; NAME_MAX],
            len: 0,
            last_tap: None,
            result: None,
        }
    }

    fn start_name(&mut self, from: Option<EditTarget>, saving: bool) {
        self.len = 0;
        if let Some(t) = from {
            self.name[..t.len].copy_from_slice(&t.name[..t.len]);
            self.len = t.len;
        }
        self.last_tap = None;
        self.mode = Mode::Name { saving };
    }

    fn tap(&mut self, digit: u8, now: u32) {
        let letters = TAPS[usize::from(digit)];
        match self.last_tap {
            Some((d, at)) if d == digit && now.wrapping_sub(at) < TAP_MS && self.len > 0 => {
                let current = self.name[self.len - 1];
                let i = letters.iter().position(|&c| c == current).unwrap_or(0);
                self.name[self.len - 1] = letters[(i + 1) % letters.len()];
            }
            _ if self.len < NAME_MAX => {
                self.name[self.len] = letters[0];
                self.len += 1;
            }
            _ => {}
        }
        self.last_tap = Some((digit, now));
    }

    fn step_letter(&mut self, up: bool) {
        if self.len == 0 {
            self.name[0] = b'A';
            self.len = 1;
            return;
        }
        let current = self.name[self.len - 1];
        let i = ALPHABET.iter().position(|&c| c == current).unwrap_or(0);
        let n = ALPHABET.len();
        self.name[self.len - 1] = ALPHABET[if up { (i + 1) % n } else { (i + n - 1) % n }];
        self.last_tap = None;
    }

    pub(super) fn trimmed(&self) -> &[u8] {
        let mut end = self.len;
        while end > 0 && self.name[end - 1] == b' ' {
            end -= 1;
        }
        &self.name[..end]
    }
}

impl Ui {
    /// Tell the editor which channel the active side is on (`None` for a
    /// typed frequency). Call before each key press.
    pub fn set_edit_target(&mut self, target: Option<EditTarget>) {
        self.editor.target = target;
    }

    /// The host reports whether the last edit was written.
    pub fn edit_result(&mut self, ok: bool) {
        self.editor.result = Some(ok);
    }

    pub(super) fn editor_key(&mut self, key: Key) -> Option<RadioRequest> {
        let now = self.now;
        let e = &mut self.editor;
        match e.mode {
            Mode::Name { saving } => match key {
                Key::Digit(d) => e.tap(d, now),
                Key::Up | Key::Down => e.step_letter(key == Key::Up),
                Key::Star => {
                    e.len = e.len.saturating_sub(1);
                    e.last_tap = None;
                }
                Key::Menu => {
                    e.mode = Mode::List;
                    let mut name = [0u8; NAME_MAX];
                    let text = e.trimmed();
                    name[..text.len()].copy_from_slice(text);
                    let len = text.len();
                    return Some(if saving {
                        RadioRequest::SaveChannel { name, len }
                    } else {
                        RadioRequest::RenameChannel { name, len }
                    });
                }
                Key::Exit => e.mode = Mode::List,
                Key::Function => {
                    e.mode = Mode::List;
                    self.screen = Screen::Radio;
                }
                _ => {}
            },
            Mode::ScanList(list) => match key {
                Key::Up => e.mode = Mode::ScanList((list + 1) % 26),
                Key::Down => e.mode = Mode::ScanList((list + 25) % 26),
                Key::Menu => {
                    e.mode = Mode::List;
                    return Some(RadioRequest::SetScanList(list));
                }
                Key::Exit => e.mode = Mode::List,
                Key::Function => {
                    e.mode = Mode::List;
                    self.screen = Screen::Radio;
                }
                _ => {}
            },
            Mode::ConfirmDelete => {
                e.mode = Mode::List;
                if key == Key::Menu {
                    return Some(RadioRequest::DeleteChannel);
                }
            }
            Mode::List => {
                let has_channel = e.target.is_some();
                match key {
                    Key::Up | Key::Down => e.row = super::move_selection(e.row, ROWS, key),
                    Key::Digit(n @ 1..=4) => e.row = usize::from(n - 1),
                    Key::Menu => {
                        e.result = None;
                        match e.row {
                            0 => e.start_name(None, true),
                            1 if has_channel => e.start_name(e.target, false),
                            2 if has_channel => {
                                e.mode = Mode::ScanList(e.target.map_or(0, |t| t.list.min(25)))
                            }
                            3 if has_channel => e.mode = Mode::ConfirmDelete,
                            _ => e.result = Some(false),
                        }
                    }
                    Key::Exit => self.screen = Screen::Launcher,
                    Key::Function => self.screen = Screen::Radio,
                    _ => {}
                }
            }
        }
        None
    }
}
