// SPDX-License-Identifier: Apache-2.0
//! ClearSDK source interface for trusted, built-in foreground tools.
#![no_std]
#![forbid(unsafe_code)]

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Select,
    Up,
    Down,
    Digit(u8),
    Star,
    Elapsed(u32),
}

/// The host draws the header, readout, caption and footer.
pub struct View {
    pub digits: [u8; 10],
    pub caption: &'static [u8],
    pub hint: &'static [u8],
}

pub trait App {
    /// Return true only if visible content has changed.
    fn event(&mut self, event: Event) -> bool;
    fn view(&self) -> View;
    /// Short visual notification while minimized. The host owns delivery.
    fn alert(&self) -> Option<&'static [u8]> {
        None
    }
}
