// SPDX-License-Identifier: Apache-2.0
//! Change only the S2 CPU divider. APB and the independent microsecond
//! counter stay at their boot rates. See ESP-IDF esp32s2 rtc_clk.c.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum Frequency {
    Mhz80 = 0,
    Mhz160 = 1,
    Mhz240 = 2,
}

impl Frequency {
    pub const fn mhz(self) -> u32 {
        (self as u32 + 1) * 80
    }
}
#[cfg(any(test, target_arch = "xtensa"))]
fn divider(source: u32, conf: u32, rate: Frequency) -> Option<u32> {
    // PLL selected, no predivider, PLL already running at 480 MHz.
    // Switching the PLL source itself needs a separate radio-aware sequence.
    (source & 0xfff == 1 << 10 && conf & 4 != 0 && conf & 3 != 3)
        .then_some((conf & !3) | rate as u32)
}

#[cfg(target_arch = "xtensa")]
mod hw {
    use super::*;
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static BASE_BIAS: AtomicU32 = AtomicU32::new(u32::MAX);
    const CPU: *mut u32 = 0x3f4c0018 as *mut u32;
    const RTC: *mut u32 = 0x3f408084 as *mut u32;
    const BIAS: u32 = 7 << 11;
    extern "C" {
        fn ets_update_cpu_frequency(mhz: u32);
    }

    /// Set the CPU divider and update ROM delays. Returns false without
    /// changing registers if the bootloader left an incompatible clock tree.
    ///
    /// # Safety
    /// Own clock and regulator settings on the S2, mask interrupts, and
    /// update the scheduler compare period before restoring interrupts.
    /// Invoke before radio startup or while the radio is quiescent.
    pub unsafe fn switch(rate: Frequency) -> bool {
        let source = (0x3f4c008c as *const u32).read_volatile();
        let current = CPU.read_volatile();
        let Some(next) = divider(source, current, rate) else {
            return false;
        };
        let bias = RTC.read_volatile();
        if BASE_BIAS.load(Relaxed) == u32::MAX {
            BASE_BIAS.store(bias & BIAS, Relaxed);
        }
        if rate == Frequency::Mhz240 {
            // Raise before speeding up. Keep the bootloader's bias floor at low
            // speeds because 80 MHz flash can also require the higher bias.
            RTC.write_volatile(bias | BIAS);
            let start = crate::micros();
            while crate::micros().wrapping_sub(start) < 10 {
                core::hint::spin_loop();
            }
        }
        CPU.write_volatile(next);
        ets_update_cpu_frequency(rate.mhz());
        if rate != Frequency::Mhz240 {
            RTC.write_volatile((bias & !BIAS) | BASE_BIAS.load(Relaxed));
        }
        true
    }
}
#[cfg(target_arch = "xtensa")]
pub use hw::switch;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_cpu_divider_changes() {
        for (rate, code) in [
            (Frequency::Mhz80, 0),
            (Frequency::Mhz160, 1),
            (Frequency::Mhz240, 2),
        ] {
            assert_eq!(divider(0x400, 0xa5, rate), Some(0xa4 | code));
            assert_eq!(rate.mhz(), 80 * (code + 1));
            for (src, conf) in [(0, 4), (0x401, 4), (0x400, 0), (0x400, 7)] {
                assert_eq!(divider(src, conf, rate), None);
            }
        }
    }
}
