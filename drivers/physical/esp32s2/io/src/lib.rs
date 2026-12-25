// SPDX-License-Identifier: Apache-2.0
#![no_std]
pub mod adc;
pub mod dac;
pub mod i2c;
pub mod i2s;
mod loop_pad;
pub mod twai;
pub mod pwm;
pub mod rmt;
pub mod spi;
pub mod usb;
use hal::bus::{BusError, BusResult};

fn read(addr: usize) -> u32 {
    unsafe { (addr as *const u32).read_volatile() }
}
fn write(addr: usize, value: u32) {
    unsafe { (addr as *mut u32).write_volatile(value) }
}
fn reset(bit: u32) {
    let clk = 0x3f4c0040;
    let rst = 0x3f4c0048;
    write(clk, read(clk) | bit);
    write(rst, read(rst) | bit);
    write(rst, read(rst) & !bit);
}
const GPIO: usize = 0x3f404000;
pub struct Pin(usize);
impl Pin {
    /// Exclude the flash/PSRAM bus and holes in the S2 pin map.
    pub fn new(number: u8) -> BusResult<Self> {
        match number {
            0..=21 | 33..=46 => Ok(Self(number as usize)),
            _ => Err(BusError::InvalidConfig),
        }
    }
    fn mask(&self) -> u32 {
        1 << (self.0 % 32)
    }
    pub fn high(&self) -> bool {
        read(GPIO + 0x3c + 4 * (self.0 / 32)) & self.mask() != 0
    }
    pub fn set(&self, high: bool) -> BusResult<()> {
        if self.0 == 46 {
            return Err(BusError::InvalidConfig);
        }
        write(
            GPIO + 8 + 12 * (self.0 / 32) + if high { 0 } else { 4 },
            self.mask(),
        );
        Ok(())
    }
    /// Select GPIO or a matrix output and enable pad readback.
    /// None selects input only. Signal 256 selects software output.
    ///
    /// # Safety
    /// Caller owns the pad and must check wiring and RTC mux state.
    pub unsafe fn route(
        &self,
        signal: Option<u16>,
        open_drain: bool,
        pull_up: bool,
    ) -> BusResult<()> {
        let p = self.0;
        if signal.is_some_and(|s| s > 256 || p == 46) {
            return Err(BusError::InvalidConfig);
        }
        let enable = GPIO + 0x24 + 12 * (p / 32);
        write(enable + 4, self.mask());
        let cfg = GPIO + 0x74 + p * 4;
        write(cfg, (read(cfg) & !4) | (u32::from(open_drain) << 2));
        let mux = 0x3f409004 + p * 4;
        write(
            mux,
            (read(mux) & !0x7380) | 0x1200 | (u32::from(pull_up) << 8),
        );
        write(GPIO + 0x554 + p * 4, u32::from(signal.unwrap_or(256)));
        if signal.is_some() {
            write(enable, self.mask())
        }
        Ok(())
    }
    /// # Safety
    /// Caller owns the peripheral input signal.
    pub unsafe fn connect_input(&self, signal: u8) {
        write(GPIO + 0x154 + usize::from(signal) * 4, 0x80 | self.0 as u32)
    }
}
