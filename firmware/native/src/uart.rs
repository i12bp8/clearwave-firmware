// SPDX-License-Identifier: Apache-2.0
//! USART1 on PA9 (TX) and PA10 (RX), 38400 baud, as Fusion v7.0.0 wires the
//! K-plug serial port (`App/driver/uart.c`). DMA1 channel 2 copies received
//! bytes into a 256-byte ring so none are lost while the main loop is busy.
//! Register facts are from the Puya device header shipped with Fusion.
use crate::regs::*;

const USART1: usize = 0x4001_3800;
const SR: usize = 0x00;
const DR: usize = 0x04;
const BRR: usize = 0x08;
const CR1: usize = 0x0C;
const CR3: usize = 0x14;
const DMA1_CH2: usize = 0x4002_001C;
const SYSCFG_CFGR3: usize = 0x4001_0008;
const RCC_AHBENR: usize = RCC + 0x38;
const AFRH: usize = 0x24;
pub const RING: usize = 256;

#[unsafe(no_mangle)]
pub static mut CW_UART_RING: [u8; RING] = [0; RING];

pub struct Uart {
    read: usize,
}

impl Uart {
    pub fn open() -> Self {
        modify(RCC_AHBENR, 0, 1); // DMA1
        modify(RCC_APBENR2, 0, 1 | 1 << 14); // SYSCFG, USART1
        // PA9, PA10: alternate function 1, pull-up, very high speed.
        modify(GPIOA + AFRH, 0xFF << 4, 0x11 << 4);
        for pin in [9, 10] {
            modify(GPIOA + PUPDR, 0b11 << (pin * 2), 0b01 << (pin * 2));
            modify(GPIOA + OSPEEDR, 0b11 << (pin * 2), 0b11 << (pin * 2));
            modify(GPIOA + MODER, 0b11 << (pin * 2), 0b10 << (pin * 2));
        }
        // DMA1 channel 2 serves USART1 receive (map value 7 in CFGR3 bits 8-13).
        modify(SYSCFG_CFGR3, 0x3F << 8, 7 << 8);
        write(DMA1_CH2, 0);
        write(DMA1_CH2 + 0x04, RING as u32);
        write(DMA1_CH2 + 0x08, (USART1 + DR) as u32);
        write(DMA1_CH2 + 0x0C, core::ptr::addr_of!(CW_UART_RING) as u32);
        // High priority, memory increment, circular, enabled; byte sizes.
        write(DMA1_CH2, 0b10 << 12 | 1 << 7 | 1 << 5 | 1);
        write(USART1 + BRR, 48_000_000 / 38_400);
        write(USART1 + CR3, 1 << 6); // receive through DMA
        write(USART1 + CR1, 1 << 13 | 1 << 3 | 1 << 2); // enable, TX, RX
        Self { read: 0 }
    }

    /// Check for activity without consuming the byte. The main loop can
    /// then stop an active transmission before servicing the first request.
    pub fn pending(&self) -> bool {
        let written = RING - (read(DMA1_CH2 + 0x04) as usize % (RING + 1));
        self.read != written % RING
    }

    /// The next received byte, if any.
    pub fn byte(&mut self) -> Option<u8> {
        if !self.pending() {
            return None;
        }
        // SAFETY: DMA writes other slots; this one was completed before CNDTR moved.
        let byte = unsafe { core::ptr::read_volatile(core::ptr::addr_of!(CW_UART_RING[self.read])) };
        self.read = (self.read + 1) % RING;
        Some(byte)
    }

    /// Change the line speed after everything queued has left. The radio
    /// starts at 38400 and returns there on its own (see `link`).
    pub fn set_baud(&mut self, baud: u32) {
        while read(USART1 + SR) & 1 << 6 == 0 {}
        write(USART1 + BRR, 48_000_000 / baud);
    }

    pub fn send(&mut self, bytes: &[u8]) {
        for &b in bytes {
            while read(USART1 + SR) & 1 << 7 == 0 {}
            write(USART1 + DR, u32::from(b));
        }
        while read(USART1 + SR) & 1 << 6 == 0 {}
    }
}
