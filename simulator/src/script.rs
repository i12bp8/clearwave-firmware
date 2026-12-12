// SPDX-License-Identifier: Apache-2.0
#[path = "../../radio-apps/script/src/engine.rs"]
mod engine;
use clearwave_ui::{Framebuffer, draw_text, fill_rect};
use engine::{Device, Machine};

struct Preview {
    program: [u8; 4000],
    frame: Framebuffer,
    frequency: u32,
    signal: u32,
    speaker: bool,
}

impl Device for Preview {
    fn fetch(&self, offset: u16, out: &mut [u8; 32]) -> bool {
        let start = usize::from(offset);
        out.copy_from_slice(&self.program[start..start + 32]);
        true
    }
    fn clear(&mut self) {
        self.frame = Framebuffer::new();
    }
    fn text(&mut self, x: u8, y: u8, s: &[u8]) {
        draw_text(&mut self.frame, x.into(), y.into(), 1, s, true);
    }
    fn bar(&mut self, x: u8, y: u8, width: u8) {
        fill_rect(&mut self.frame, x.into(), y.into(), width.into(), 4, true);
    }
    fn tune(&mut self, f: u32) -> bool {
        self.frequency = f;
        self.speaker = false;
        true
    }
    fn strength(&self) -> u32 {
        self.signal
    }
    fn sound(&mut self, on: bool) {
        self.speaker = on;
    }
}

// The browser calls these synchronously on one thread. Keep app previews
// separate from both the front panel simulator and the live serial stream.
static mut PREVIEW: Preview = Preview {
    program: [0; 4000],
    frame: Framebuffer::new(),
    frequency: 0,
    signal: 0,
    speaker: false,
};
static mut VM: Machine = Machine::new(0);

#[unsafe(no_mangle)]
pub extern "C" fn script_reset() -> *mut u8 {
    // SAFETY: single-threaded, the host fills this area before the next call.
    unsafe {
        let p = &mut *core::ptr::addr_of_mut!(PREVIEW);
        p.clear();
        p.tune(14_552_500);
        p.program.fill(0);
        VM = Machine::new(p.frequency);
        p.program.as_mut_ptr()
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn script_run(key: u8, strength: u32) -> u32 {
    // SAFETY: no callbacks or concurrent access while the frame runs.
    unsafe {
        let p = &mut *core::ptr::addr_of_mut!(PREVIEW);
        p.signal = strength;
        (&mut *core::ptr::addr_of_mut!(VM)).run(p, key)
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn script_frame() -> *const u8 {
    // SAFETY: read only between runs.
    unsafe { (&*core::ptr::addr_of!(PREVIEW)).frame.pages().as_ptr() }
}
#[unsafe(no_mangle)]
pub extern "C" fn script_radio() -> u32 {
    // SAFETY: read only between runs.
    unsafe { PREVIEW.frequency | (u32::from(PREVIEW.speaker) << 31) }
}
