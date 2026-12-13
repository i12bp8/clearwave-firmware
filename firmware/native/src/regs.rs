// SPDX-License-Identifier: Apache-2.0
//! PY32F071 register addresses used by ClearWave. Addresses and bit positions are
//! facts from the Puya device header (BSD-3-Clause) shipped with Fusion v7.0.0.

use core::ptr::{read_volatile, write_volatile};

pub const SCB_VTOR: usize = 0xE000_ED08;
pub const SCB_AIRCR: usize = 0xE000_ED0C;
pub const SYST_CSR: usize = 0xE000_E010;
pub const SYST_RVR: usize = 0xE000_E014;
pub const SYST_CVR: usize = 0xE000_E018;

pub const RCC: usize = 0x4002_1000;
pub const RCC_CR: usize = RCC;
pub const RCC_IOPENR: usize = RCC + 0x34;
pub const RCC_APBENR1: usize = RCC + 0x3C;
pub const RCC_APBENR2: usize = RCC + 0x40;

pub const GPIOA: usize = 0x5000_0000;
pub const GPIOB: usize = 0x5000_0400;
pub const GPIOC: usize = 0x5000_0800;
pub const GPIOF: usize = 0x5000_1400;
pub const MODER: usize = 0x00;
pub const OSPEEDR: usize = 0x08;
pub const PUPDR: usize = 0x0C;
pub const IDR: usize = 0x10;
pub const BSRR: usize = 0x18;
pub const BRR: usize = 0x28;

pub const SPI1: usize = 0x4001_3000;
pub const SPI2: usize = 0x4000_3800;
pub const AFRL: usize = 0x20;
pub const SPI_CR1: usize = 0x00;
pub const SPI_SR: usize = 0x08;
pub const SPI_DR: usize = 0x0C;

pub const ADC1: usize = 0x4001_2400;
pub const ADC_SR: usize = 0x00;
pub const ADC_CR2: usize = 0x08;
pub const ADC_SMPR3: usize = 0x14;
pub const ADC_SQR1: usize = 0x30;
pub const ADC_SQR3: usize = 0x38;
pub const ADC_DR: usize = 0x50;

#[inline(always)]
pub fn read(address: usize) -> u32 {
    // SAFETY: callers pass documented, word-aligned PY32F071 register addresses.
    unsafe { read_volatile(address as *const u32) }
}

#[inline(always)]
pub fn write(address: usize, value: u32) {
    // SAFETY: callers pass documented, word-aligned PY32F071 register addresses.
    unsafe { write_volatile(address as *mut u32, value) }
}

#[inline(always)]
pub fn modify(address: usize, clear: u32, set: u32) {
    write(address, (read(address) & !clear) | set);
}

/// 8-bit data register access: a 32-bit write to a FIFO SPI sends two frames.
#[inline(always)]
pub fn write8(address: usize, value: u8) {
    // SAFETY: as above, for a byte-addressable data register.
    unsafe { write_volatile(address as *mut u8, value) }
}

#[inline(always)]
pub fn read8(address: usize) -> u8 {
    // SAFETY: as above, for a byte-addressable data register.
    unsafe { read_volatile(address as *const u8) }
}
