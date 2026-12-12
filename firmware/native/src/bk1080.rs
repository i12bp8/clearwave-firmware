// SPDX-License-Identifier: Apache-2.0
//! BK1080 FM broadcast receiver on a bit-banged I2C bus: PF5 clock, PF6 data.
//! Register table and sequence from Fusion v7.0.0 `App/driver/bk1080.c` and
//! `App/driver/i2c.c`; the code is ClearWave's own. The data
//! line is released to the chip for each acknowledge bit.
use crate::board::{clear, delay_ms, delay_us, set};
use crate::regs::*;

const SCL: u32 = 1 << 5;
const SDA: u32 = 1 << 6;
const ADDRESS: u8 = 0x80;

/// Fusion's power-on register values, registers 0 to 33.
const TABLE: [u16; 34] = [
    0x0008, 0x1080, 0x0201, 0x0000, 0x40C0, 0x0A1F, 0x002E, 0x02FF, 0x5B11, 0x0000, 0x411E, 0x0000,
    0xCE00, 0x0000, 0x0000, 0x1000, 0x3197, 0x0000, 0x13FF, 0x9852, 0x0000, 0x0000, 0x0008, 0x0000,
    0x51E1, 0xA8BC, 0x2645, 0x00E4, 0x1CD8, 0x3A50, 0xEAE0, 0x3000, 0x0200, 0x0000,
];
/// Band 0: 87.5–108 MHz in 100 kHz units.
pub const LOW: u16 = 875;
pub const HIGH: u16 = 1080;

fn sda_output(output: bool) {
    modify(
        GPIOF + MODER,
        0b11 << 12,
        if output { 0b01 << 12 } else { 0 },
    );
}

fn start() {
    set(GPIOF, SDA);
    delay_us(1);
    set(GPIOF, SCL);
    delay_us(1);
    clear(GPIOF, SDA);
    delay_us(1);
    clear(GPIOF, SCL);
    delay_us(1);
}

fn stop() {
    clear(GPIOF, SDA);
    delay_us(1);
    clear(GPIOF, SCL);
    delay_us(1);
    set(GPIOF, SCL);
    delay_us(1);
    set(GPIOF, SDA);
    delay_us(1);
}

fn byte(mut value: u8) {
    clear(GPIOF, SCL);
    delay_us(1);
    for _ in 0..8 {
        if value & 0x80 == 0 {
            clear(GPIOF, SDA);
        } else {
            set(GPIOF, SDA);
        }
        value <<= 1;
        delay_us(1);
        set(GPIOF, SCL);
        delay_us(1);
        clear(GPIOF, SCL);
        delay_us(1);
    }
    // Acknowledge clock with the data line released to the chip.
    sda_output(false);
    set(GPIOF, SDA);
    delay_us(1);
    set(GPIOF, SCL);
    delay_us(2);
    clear(GPIOF, SCL);
    delay_us(1);
    sda_output(true);
}

fn write(register: u8, value: u16) {
    start();
    byte(ADDRESS);
    byte(register << 1);
    byte((value >> 8) as u8);
    byte(value as u8);
    stop();
}

/// Power the FM receiver up on `tenths` (100 kHz units, 875–1080).
pub fn on(tenths: u16) {
    for pin in [5, 6] {
        modify(GPIOF + MODER, 0b11 << (pin * 2), 0b01 << (pin * 2));
    }
    set(GPIOF, SCL | SDA);
    for (register, &value) in TABLE.iter().enumerate() {
        write(register as u8, value);
    }
    delay_ms(250);
    write(25, 0xA83C);
    write(25, 0xA8BC);
    delay_ms(60);
    tune(tenths);
}

/// Tune within band 0. Out-of-range values are clamped.
pub fn tune(tenths: u16) {
    let channel = tenths.clamp(LOW, HIGH) - LOW;
    write(5, 0x0A1F); // band 0, volume, spacing as Fusion
    write(3, channel);
    delay_ms(10);
    write(3, channel | 0x8000); // start the tune
}

/// Power the FM receiver down.
pub fn off() {
    write(2, 0x0241);
}

/// The BK1080 puts the direction bit in the register byte. Read MSB first,
/// acknowledge the first byte and release SDA for the final NACK.
fn status(register: u8) -> u16 {
    start();
    byte(ADDRESS);
    byte(register << 1 | 1);
    let mut value = 0;
    for last in [false, true] {
        sda_output(false);
        for _ in 0..8 {
            delay_us(1);
            set(GPIOF, SCL);
            delay_us(2);
            value = (value << 1) | u16::from(read(GPIOF + IDR) & SDA != 0);
            clear(GPIOF, SCL);
            delay_us(1);
        }
        if !last {
            clear(GPIOF, SDA);
            sda_output(true);
        }
        delay_us(1);
        set(GPIOF, SCL);
        delay_us(2);
        clear(GPIOF, SCL);
        delay_us(1);
    }
    clear(GPIOF, SDA);
    sda_output(true);
    stop();
    value
}

/// Signal quality thresholds from Fusion 7's FM_CheckFrequencyLock.
/// Both a floating bus and a stuck-low bus must fail the check.
pub fn locked() -> bool {
    let quality = status(7);
    let deviation = (quality as i16) >> 4;
    let signal = status(10);
    quality & 15 > 2
        && (-279..280).contains(&deviation)
        && signal & 0x1000 == 0
        && signal & 255 >= 10
}
