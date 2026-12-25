// SPDX-License-Identifier: Apache-2.0
//! LEDC timer 0, channel 0, ten-bit resolution, matrix output 79.
use super::{read, reset, write, BusError, BusResult};
const BASE: usize = 0x3f419000;
/// 80 MHz APB with eight fractional and ten counter bits.
pub fn divider_for(hz: u32) -> Option<u32> {
    let div = (20_000_000 + hz / 2).checked_div(hz)?;
    (256..=0x3ffff).contains(&div).then_some(div)
}
pub struct Pwm(());
impl Pwm {
    /// # Safety
    /// Caller exclusively owns LEDC and serialises clock changes.
    pub unsafe fn start(hz: u32) -> BusResult<Self> {
        let div = divider_for(hz).ok_or(BusError::InvalidConfig)?;
        reset(1 << 11);
        write(BASE + 0xd0, 1);
        write(BASE + 0xa0, (1 << 25) | (div << 4) | 10);
        write(BASE + 4, 0);
        let mut pwm = Self(());
        pwm.set(0)?;
        Ok(pwm)
    }
    pub fn set(&mut self, ticks: u32) -> BusResult<()> {
        if ticks > 1024 {
            return Err(BusError::InvalidConfig);
        }
        write(BASE + 8, ticks << 4);
        write(BASE + 12, (1 << 31) | (1 << 20) | (1 << 10));
        write(BASE, 0x14);
        Ok(())
    }
    pub fn duty(&self) -> u32 {
        read(BASE + 16) >> 4
    }
    pub fn count(&self) -> u32 {
        read(BASE + 0xa4) & 1023
    }
}
