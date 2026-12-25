// SPDX-License-Identifier: Apache-2.0
//! ESP32-S2 static 8-bit outputs. See ESP-IDF dac_ll.h and rtc_io_reg.h.
use super::{read, write, BusError, BusResult};
const GATE: usize = 0x3f408944;
const CTRL: usize = 0x3f40891c;
const WAVE: usize = CTRL + 4;

fn route(pin: u8) -> BusResult<(usize, u32)> {
    match pin {
        17 => Ok((0x3f4084c8, 1 << 24)),
        18 => Ok((0x3f4084cc, 1 << 25)),
        _ => Err(BusError::InvalidConfig),
    }
}
fn output(pad: u32, value: u8) -> u32 {
    (pad & !(255 << 3)) | (u32::from(value) << 3)
}
/// Owns the DAC block until drop. The original output and mux are restored.
pub struct Dac {
    regs: [usize; 4],
    saved: [u32; 4],
}
impl Dac {
    /// # Safety
    /// Own both DACs, the RTC IO gate and the selected pad. The pad must be
    /// safe to drive. A synchronous ADC read on that pad is permitted.
    pub unsafe fn new(pin: u8, value: u8) -> BusResult<Self> {
        let (pad, cw) = route(pin)?;
        let regs = [GATE, CTRL, WAVE, pad];
        let gate = read(GATE);
        write(GATE, gate | 1 << 31);
        let saved = [gate, read(CTRL), read(WAVE), read(pad)];
        if read(0x3f40840c) & (1 << (10 + pin)) != 0 || saved[1] & (1 << 22) != 0 {
            write(GATE, gate);
            return Err(BusError::Busy);
        }
        write(CTRL, saved[1] | 1 << 27);
        write(WAVE, saved[2] & !cw);
        let config = (saved[3] & !((3 << 27) | (7 << 17) | (1 << 13))) | (1 << 19) | (3 << 11);
        write(pad, output(config, value));
        Ok(Self { regs, saved })
    }
    pub fn set(&mut self, value: u8) {
        let pad = self.regs[3];
        write(pad, output(read(pad), value));
    }
}
impl Drop for Dac {
    fn drop(&mut self) {
        for (addr, value) in self.regs.into_iter().zip(self.saved).rev() {
            write(addr, value);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_dac_value_changes() {
        assert!(route(16).is_err() && route(19).is_err());
        assert_eq!(route(17).unwrap(), (0x3f4084c8, 1 << 24));
        assert_eq!(route(18).unwrap(), (0x3f4084cc, 1 << 25));
        for v in 0..=255 {
            assert_eq!(output(0, v), u32::from(v) << 3);
            assert_eq!(output(u32::MAX, v) & !(255 << 3), !(255 << 3));
        }
    }
}
