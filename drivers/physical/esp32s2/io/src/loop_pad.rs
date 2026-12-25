// SPDX-License-Identifier: Apache-2.0
//! Temporary GPIO matrix route for a single-pad peripheral loopback.
use super::{read, reset, write, BusError, BusResult, Pin, GPIO};

const CLK: usize = 0x3f4c0040;
const RST: usize = 0x3f4c0048;
pub(super) struct LoopPad {
    regs: [usize; 4],
    saved: [u32; 4],
    enable: usize,
    mask: u32,
    enabled: bool,
    bit: u32,
    clock: u32,
    rst: u32,
}
impl LoopPad {
    /// # Safety
    /// Caller owns the peripheral, its reset and clock, the input route and
    /// the unloaded digital pad. The peripheral will be reset on both edges.
    pub(super) unsafe fn new(number: u8, bit: u32, tx: u16, rx: u8) -> BusResult<Self> {
        let pin = Pin::new(number)?;
        if number == 46 || tx >= 256 {
            return Err(BusError::InvalidConfig);
        }
        let p = pin.0;
        let regs = [
            GPIO + 0x74 + p * 4,
            0x3f409004 + p * 4,
            GPIO + 0x554 + p * 4,
            GPIO + 0x154 + usize::from(rx) * 4,
        ];
        let enable = GPIO + 0x20 + 12 * (p / 32);
        let mask = pin.mask();
        let handle = Self {
            regs,
            saved: regs.map(read),
            enable,
            mask,
            enabled: read(enable) & mask != 0,
            bit,
            clock: read(CLK) & bit,
            rst: read(RST) & bit,
        };
        reset(bit);
        pin.route(Some(tx), false, false)?;
        pin.connect_input(rx);
        Ok(handle)
    }
}
impl Drop for LoopPad {
    fn drop(&mut self) {
        write(self.enable + 8, self.mask);
        write(RST, read(RST) | self.bit);
        for (addr, v) in self.regs.into_iter().zip(self.saved).rev() {
            write(addr, v);
        }
        write(RST, (read(RST) & !self.bit) | self.rst);
        write(CLK, (read(CLK) & !self.bit) | self.clock);
        if self.enabled {
            write(self.enable + 4, self.mask);
        }
    }
}
