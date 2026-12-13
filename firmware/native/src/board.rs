// SPDX-License-Identifier: Apache-2.0
//! Board bring-up for the UV-K5(8) V3: pins in a safe state, a millisecond
//! timebase, SPI1 for the LCD, and the battery ADC. Pin roles follow Fusion
//! v7.0.0 (App/board.c, App/driver/*.c); the code is ClearWave's own.

use crate::regs::*;

const fn pin(n: u32) -> u32 {
    1 << n
}

fn mode(port: usize, pin: u32, mode: u32) {
    modify(port + MODER, 0b11 << (pin * 2), mode << (pin * 2));
}

fn pull_up(port: usize, pin: u32) {
    modify(port + PUPDR, 0b11 << (pin * 2), 0b01 << (pin * 2));
}

fn fast(port: usize, pin: u32) {
    modify(port + OSPEEDR, 0b11 << (pin * 2), 0b11 << (pin * 2));
}

#[inline(always)]
pub fn set(port: usize, pins: u32) {
    write(port + BSRR, pins);
}

#[inline(always)]
pub fn clear(port: usize, pins: u32) {
    write(port + BRR, pins);
}

const INPUT: u32 = 0b00;
const OUTPUT: u32 = 0b01;
const ALTERNATE: u32 = 0b10;
const ANALOG: u32 = 0b11;

/// Put every pin ClearWave uses into a known, quiet state. Outputs get their idle
/// level before they become outputs, so nothing glitches: backlight, flashlight
/// and the speaker amplifier off; LCD, SPI flash and RF chip selects released.
/// The SWD pins (PA13, PA14) are left alone.
pub fn init() {
    // GPIO A, B, C and F clocks.
    modify(RCC_IOPENR, 0, pin(0) | pin(1) | pin(2) | pin(5));

    clear(GPIOF, pin(8)); // backlight off
    mode(GPIOF, 8, OUTPUT);
    clear(GPIOC, pin(13)); // flashlight off
    mode(GPIOC, 13, OUTPUT);
    clear(GPIOA, pin(8)); // speaker amplifier off
    mode(GPIOA, 8, OUTPUT);

    set(GPIOA, pin(3)); // SPI flash chip select released
    mode(GPIOA, 3, OUTPUT);
    set(GPIOF, pin(9)); // RF chip select released
    mode(GPIOF, 9, OUTPUT);
    clear(GPIOB, pin(8) | pin(9)); // RF clock and data idle
    mode(GPIOB, 8, OUTPUT);
    mode(GPIOB, 9, OUTPUT);

    // Keypad rows and PTT: inputs with pull-ups.
    for pin in [12, 13, 14, 15, 10] {
        pull_up(GPIOB, pin);
        mode(GPIOB, pin, INPUT);
    }
    // Keypad columns: outputs, idle high.
    set(GPIOB, pin(3) | pin(4) | pin(5) | pin(6));
    for pin in [3, 4, 5, 6] {
        mode(GPIOB, pin, OUTPUT);
    }

    // LCD: A0 (PA6) and chip select (PB2) idle high; SPI1 on PA5 (clock) and PA7 (data).
    set(GPIOA, pin(6));
    mode(GPIOA, 6, OUTPUT);
    set(GPIOB, pin(2));
    mode(GPIOB, 2, OUTPUT);
    for pin in [5, 7] {
        fast(GPIOA, pin);
        mode(GPIOA, pin, ALTERNATE); // AF0 is SPI1, the reset value of AFRL
    }
    pull_up(GPIOA, 5);
    spi1_init();
    timer_init();
    adc_init();
}

/// Restart through the system reset request, as after the first-start setup.
pub fn restart() -> ! {
    write(SCB_AIRCR, 0x05FA_0004);
    loop {}
}

pub fn backlight(on: bool) {
    set_brightness(if on { 10 } else { 0 });
}

// ---- backlight dimming: TIM7 paces DMA1 channel 7 writing PF8's BSRR -------
// As Fusion v7.0.0 dims it (`App/driver/backlight.c`): a 4 kHz, 32-step
// software PWM with no CPU involvement. Register facts from the Puya header.

const TIM7: usize = 0x4000_1400;
const DMA1_CH7: usize = 0x4002_0080;
const SYSCFG_CFGR4: usize = 0x4001_000C;
const RCC_AHBENR: usize = RCC + 0x38;
const STEPS: usize = 32;
/// Fusion's brightness table for steps 0 (off) to 10 (full), out of 255.
const LEVELS: [u32; 11] = [0, 8, 16, 24, 32, 48, 72, 104, 150, 200, 255];

#[unsafe(no_mangle)]
pub static mut CW_BACKLIGHT_DUTY: [u32; STEPS] = [0; STEPS];

fn pwm_stop() {
    modify(TIM7, 1, 0);
    modify(DMA1_CH7, 1, 0);
}

/// Backlight at step 0 (off) to 10 (full).
pub fn set_brightness(step: u8) {
    let on = (LEVELS[usize::from(step.min(10))] * STEPS as u32 / 255) as usize;
    if on == 0 || on >= STEPS {
        pwm_stop();
        if on == 0 {
            clear(GPIOF, pin(8));
        } else {
            set(GPIOF, pin(8));
        }
        return;
    }
    pwm_stop();
    // SAFETY: the DMA channel is stopped, so nothing else reads the table now.
    let duty = unsafe { &mut *core::ptr::addr_of_mut!(CW_BACKLIGHT_DUTY) };
    for (i, word) in duty.iter_mut().enumerate() {
        *word = if i < on { pin(8) } else { pin(8) << 16 };
    }
    modify(RCC_APBENR1, 0, 1 << 5); // TIM7
    modify(RCC_AHBENR, 0, 1); // DMA1
    modify(RCC_APBENR2, 0, 1); // SYSCFG
    modify(SYSCFG_CFGR4, 0x3F << 16, 0x27 << 16); // channel 7 serves TIM7 update
    write(TIM7 + 0x28, 0); // prescaler
    write(TIM7 + 0x2C, (48_000_000 / 4_000 / STEPS) as u32 - 1);
    write(TIM7 + 0x0C, 1 << 8); // DMA request on update
    write(DMA1_CH7 + 0x04, STEPS as u32);
    write(DMA1_CH7 + 0x08, (GPIOF + BSRR) as u32);
    write(DMA1_CH7 + 0x0C, duty.as_ptr() as u32);
    // High priority, word sizes, memory increment, circular, memory to peripheral.
    write(
        DMA1_CH7,
        0b10 << 12 | 0b10 << 10 | 0b10 << 8 | 1 << 7 | 1 << 5 | 1 << 4 | 1,
    );
    write(TIM7, 1 << 7 | 1); // auto-reload preload, counter on
}

// ---- timebase: free-running SysTick at 48 MHz, polled ------------------------

const CYCLES_PER_MS: u32 = 48_000;
static mut LAST: u32 = 0;
static mut CYCLES: u32 = 0;
static mut MILLIS: u32 = 0;

fn timer_init() {
    write(SYST_RVR, 0x00FF_FFFF); // 24-bit wrap every ~349 ms
    write(SYST_CVR, 0);
    write(SYST_CSR, 0b101); // processor clock, enabled, no interrupt
    // SAFETY: single-threaded main loop; no interrupt touches the timebase.
    unsafe { LAST = read(SYST_CVR) & 0x00FF_FFFF };
}

/// Milliseconds since boot. Exact as long as it is called at least every ~349 ms.
pub fn millis() -> u32 {
    // SAFETY: single-threaded main loop; no interrupt touches the timebase.
    unsafe {
        let now = read(SYST_CVR) & 0x00FF_FFFF;
        CYCLES += LAST.wrapping_sub(now) & 0x00FF_FFFF; // the counter counts down
        LAST = now;
        // The M0+ has no divide instruction. Most calls are within a tick.
        if CYCLES >= CYCLES_PER_MS {
            let elapsed = CYCLES / CYCLES_PER_MS;
            MILLIS = MILLIS.wrapping_add(elapsed);
            CYCLES -= elapsed * CYCLES_PER_MS;
        }
        MILLIS
    }
}

/// 48 MHz cycles since boot, wrapping. Exact while `millis` keeps up.
pub fn cycles() -> u32 {
    let ms = millis();
    // SAFETY: single-threaded main loop; no interrupt touches the timebase.
    ms.wrapping_mul(CYCLES_PER_MS)
        .wrapping_add(unsafe { CYCLES })
}

pub fn delay_ms(ms: u32) {
    let start = millis();
    while millis().wrapping_sub(start) < ms {}
}

/// Roughly `us` microseconds at 48 MHz.
pub fn delay_us(us: u32) {
    for _ in 0..us * 12 {
        // SAFETY: a no-op instruction with no operands or side effects.
        unsafe { core::arch::asm!("nop", options(nomem, nostack, preserves_flags)) };
    }
}

// ---- SPI1 for the LCD ----------------------------------------------------------

fn spi1_init() {
    modify(RCC_APBENR2, 0, pin(12));
    // Master, clock idle high, second edge, software chip select, 48 MHz / 64.
    let cr1 = pin(0) | pin(1) | pin(2) | (0b101 << 3) | pin(8) | pin(9);
    write(SPI1 + SPI_CR1, cr1);
    write(SPI1 + SPI_CR1, cr1 | pin(6));
}

/// Send one byte and wait for it to finish, so A0 may change safely afterwards.
pub fn spi1_transfer(byte: u8) -> u8 {
    while read(SPI1 + SPI_SR) & pin(1) == 0 {}
    write8(SPI1 + SPI_DR, byte);
    while read(SPI1 + SPI_SR) & pin(0) == 0 {}
    read8(SPI1 + SPI_DR)
}

// ---- battery -------------------------------------------------------------------

fn adc_init() {
    mode(GPIOB, 0, ANALOG);
    modify(RCC_APBENR2, 0, pin(9));
    modify(RCC_CR, 0b111 << 21, 0b001 << 21); // ADC clock = PCLK / 4
    modify(ADC1 + ADC_SMPR3, 0b111 << 24, 0b101 << 24); // channel 8: 41.5 cycles
    write(ADC1 + ADC_SQR1, 0);
    write(ADC1 + ADC_SQR3, 8);
    modify(ADC1 + ADC_CR2, 0b111 << 17, 0b111 << 17); // software trigger
    modify(ADC1 + ADC_CR2, 0, pin(2)); // calibrate
    let start = millis();
    while read(ADC1 + ADC_CR2) & pin(2) != 0 && millis().wrapping_sub(start) < 50 {}
    modify(ADC1 + ADC_CR2, 0, pin(0)); // on
}

/// One battery conversion, raw 12-bit.
pub fn battery_raw() -> u16 {
    adc_read().unwrap_or(0)
}

fn adc_read() -> Option<u16> {
    write(ADC1 + ADC_SR, 0);
    modify(ADC1 + ADC_CR2, 0, pin(22) | pin(20));
    let start = millis();
    while read(ADC1 + ADC_SR) & pin(1) == 0 {
        if millis().wrapping_sub(start) > 20 {
            return None;
        }
    }
    Some((read(ADC1 + ADC_DR) & 0xFFF) as u16)
}

/// Battery voltage in 10 mV units. `calibration` is the raw reading at 7.60 V from
/// the radio's calibration sector (see `clearwave_storage::Storage::battery_calibration`).
pub fn battery_10mv(raw: u16, calibration: u16) -> u32 {
    u32::from(raw) * 760 / u32::from(calibration.max(1))
}

/// The receiver's audio on PA4, sampled by ADC channel 4 while the DAC holds
/// the AC-coupled pin at mid-scale (as Fusion's API level 3 capture does).
/// `close` restores the pin, clocks, DAC and the battery channel exactly.
pub struct AudioTap {
    mode: u32,
    clocks: u32,
    dac: (u32, u32),
    adc: (u32, u32),
}

const DAC: usize = 0x4000_7400;

impl AudioTap {
    pub fn open() -> Self {
        let tap = Self {
            mode: read(GPIOA + MODER),
            clocks: read(RCC_APBENR1),
            dac: (read(DAC), read(DAC + 8)),
            adc: (read(ADC1 + ADC_SQR3), read(ADC1 + ADC_SMPR3)),
        };
        modify(RCC_APBENR1, 0, 1 << 29);
        mode(GPIOA, 4, ANALOG);
        write(DAC, 63);
        write(DAC + 8, 2048);
        write(DAC + 4, 1);
        modify(ADC1 + ADC_SMPR3, 7 << 12, 5 << 12);
        write(ADC1 + ADC_SQR3, 4);
        tap
    }

    /// One 12-bit conversion, about 5 µs; mid-scale is 2048.
    pub fn sample(&self) -> Option<u16> {
        adc_read()
    }

    pub fn close(self) {
        write(ADC1 + ADC_SQR3, self.adc.0);
        write(ADC1 + ADC_SMPR3, self.adc.1);
        write(DAC, self.dac.0);
        write(DAC + 8, self.dac.1);
        write(RCC_APBENR1, self.clocks);
        write(GPIOA + MODER, self.mode);
    }
}

// PY32F071: TIM3 update TRGO -> ADC1 regular channel 4 -> DMA1 channel 1.
// Map and trigger facts from the pinned Puya LL ADC, DMA and CMSIS headers.
const TIM3: usize = 0x4000_0400;
const DMA: usize = 0x4002_0000;
const CH1: usize = DMA + 8;
const MAP: usize = 0x4001_0008;
const HALF: usize = 32;
static mut PCM: [u16; 2 * HALF] = [0; 2 * HALF];

pub struct Stream {
    cr2: u32,
    map: u32,
    over: u32,
}
impl Stream {
    pub fn start(rate: u32) -> Option<Self> {
        if !matches!(rate, 8000 | 9600 | 12000 | 16000 | 19200 | 24000 | 38400) {
            return None;
        }
        modify(RCC_AHBENR, 0, 1);
        modify(RCC_APBENR2, 0, 1);
        if read(CH1) & 1 != 0 || read(RCC_APBENR1) & 2 != 0 || read(ADC1 + ADC_SQR3) != 4 {
            return None;
        }
        let stream = Self {
            cr2: read(ADC1 + ADC_CR2) & !(1 << 22),
            map: read(MAP) & 63,
            over: 0,
        };
        modify(RCC_APBENR1, 0, 2);
        write(TIM3, 0);
        write(TIM3 + 4, 0);
        write(TIM3 + 0x28, 0);
        write(TIM3 + 0x2c, 48_000_000 / rate - 1);
        write(TIM3 + 0x14, 1);
        write(TIM3 + 4, 2 << 4);
        modify(MAP, 63, 0);
        write(DMA + 4, 15);
        write(CH1 + 4, (2 * HALF) as u32);
        write(CH1 + 8, (ADC1 + ADC_DR) as u32);
        write(CH1 + 12, core::ptr::addr_of_mut!(PCM) as u32);
        write(CH1, 1 << 12 | 1 << 10 | 1 << 8 | 1 << 7 | 1 << 5 | 1);
        write(ADC1 + ADC_SR, 0);
        write(
            ADC1 + ADC_CR2,
            (stream.cr2 & !(7 << 17 | 2)) | 4 << 17 | 1 << 20 | 1 << 8,
        );
        write(TIM3, 1);
        Some(stream)
    }
    pub fn ready(&self) -> bool {
        read(DMA) & 14 != 0
    }
    pub fn overruns(&self) -> u32 {
        self.over
    }
    pub fn take(&mut self, out: &mut [u8]) -> u32 {
        if out.len() < HALF * 2 {
            return 0;
        }
        let flags = read(DMA) & 14;
        if flags == 0 {
            return 0;
        }
        if flags & 8 != 0 || flags == 6 {
            self.over = self.over.saturating_add(1);
            write(DMA + 4, 15);
            return 0;
        }
        let start = if flags == 4 { 0 } else { HALF };
        write(DMA + 4, flags);
        for i in 0..HALF {
            // SAFETY: only the half just completed is read. Discard the
            // copy below if DMA crossed the next boundary during the copy.
            let raw = unsafe {
                core::ptr::read_volatile(core::ptr::addr_of!(PCM).cast::<u16>().add(start + i))
            };
            out[2 * i..2 * i + 2].copy_from_slice(&((raw & 4095) as i16 - 2048).to_le_bytes());
        }
        if self.ready() {
            self.over = self.over.saturating_add(1);
            return 0;
        }
        HALF as u32
    }
    pub fn stop(self) {
        write(TIM3, 0);
        write(ADC1 + ADC_CR2, self.cr2 & !(1 << 20));
        write(CH1, 0);
        write(DMA + 4, 15);
        modify(MAP, 63, self.map);
        modify(RCC_APBENR1, 2, 0);
        delay_us(8);
        write(ADC1 + ADC_CR2, self.cr2);
    }
}
