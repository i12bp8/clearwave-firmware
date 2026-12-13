// SPDX-License-Identifier: Apache-2.0
//! Cortex-M0+ startup: vector table, reset handler and fault handlers.
//! The factory bootloader has already set the 48 MHz clock when it jumps here.

use core::ptr::{addr_of, addr_of_mut, read_volatile, write_volatile};

use crate::regs::SCB_VTOR;

// Share compact EABI routines across aligned and unaligned compiler calls.
core::arch::global_asm!(include_str!("memory.s"), options(raw));

unsafe extern "C" {
    static mut _sdata: u32;
    static mut _edata: u32;
    static _sidata: u32;
    static mut _sbss: u32;
    static mut _ebss: u32;
}

type Handler = unsafe extern "C" fn();

/// Entries 1..48 of the vector table; entry 0 (the initial stack) comes from link.x.
#[unsafe(link_section = ".vector_table.handlers")]
#[unsafe(no_mangle)]
#[used]
pub static CW_VECTORS: [Option<Handler>; 47] = {
    let mut table: [Option<Handler>; 47] = [Some(default_handler); 47];
    table[0] = Some(cw_reset); // Reset
    table[2] = Some(hard_fault); // HardFault
    let mut reserved = 3;
    while reserved <= 9 {
        table[reserved] = None; // Reserved entries 4..10
        reserved += 1;
    }
    table[11] = None; // Reserved
    table[12] = None; // Reserved
    table
};

/// Copy initialized statics, clear the rest, point VTOR at our table, run main.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn cw_reset() {
    // SAFETY: runs once before any Rust static is used; the linker symbols bound
    // word-aligned regions inside RAM and flash.
    unsafe {
        let mut src = addr_of!(_sidata);
        let mut dst = addr_of_mut!(_sdata);
        while dst < addr_of_mut!(_edata) {
            write_volatile(dst, read_volatile(src));
            dst = dst.add(1);
            src = src.add(1);
        }
        let mut dst = addr_of_mut!(_sbss);
        while dst < addr_of_mut!(_ebss) {
            write_volatile(dst, 0);
            dst = dst.add(1);
        }
        write_volatile(SCB_VTOR as *mut u32, 0x0800_2800);
    }
    crate::main_loop()
}

unsafe extern "C" fn default_handler() {
    loop {
        core::hint::spin_loop();
    }
}

/// A fault turns the backlight off and stops: the radio stays silent and the factory
/// bootloader remains available for recovery.
unsafe extern "C" fn hard_fault() {
    crate::board::backlight(false);
    loop {
        core::hint::spin_loop();
    }
}

// Panics halt in clearwave-core's handler (a spin loop); the factory bootloader
// remains available for recovery.
