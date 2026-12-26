// SPDX-License-Identifier: Apache-2.0
//! TG0 timer 1, separate from the monotonic clock on timer 0.
//! ESP-IDF esp32s2 timer_group_reg.h and interrupt_reg.h.
use hal::timer::CompareTimer;
pub struct AlarmTimer(());
const BASE: *mut u32 = 0x3f41f000 as *mut u32;
const RUN: u32 = (3 << 30) | (80 << 13) | (1 << 11);
const ARM: u32 = 1 << 10;
impl CompareTimer for AlarmTimer {
    unsafe fn claim() -> Option<Self> {
        BASE.add(9).write_volatile(0);
        BASE.add(15).write_volatile(0);
        BASE.add(16).write_volatile(0);
        BASE.add(17).write_volatile(1);
        BASE.add(9).write_volatile(RUN);
        Some(Self(()))
    }
    fn interrupt_source(&self) -> u8 {
        16
    }
    fn enable_interrupt(&self) {
        self.clear_interrupt();
        unsafe {
            let ena = BASE.add(0x98 / 4);
            ena.write_volatile(ena.read_volatile() | 2);
        }
    }
    fn set_after_us(&self, delay: u64) {
        unsafe {
            BASE.add(9).write_volatile(RUN);
            BASE.add(12).write_volatile(1 << 31);
            let now = u64::from(BASE.add(10).read_volatile())
                | (u64::from(BASE.add(11).read_volatile()) << 32);
            let deadline = now.wrapping_add(delay.max(2));
            BASE.add(13).write_volatile(deadline as u32);
            BASE.add(14).write_volatile((deadline >> 32) as u32);
            BASE.add(9).write_volatile(RUN | ARM);
        }
    }
    #[inline]
    #[cfg_attr(target_os = "none", link_section = ".iram1.alarm")]
    fn clear_alarm(&self) {
        unsafe { BASE.add(9).write_volatile(RUN) }
    }
    #[inline]
    #[cfg_attr(target_os = "none", link_section = ".iram1.alarm")]
    fn clear_interrupt(&self) {
        unsafe { BASE.add(0xa4 / 4).write_volatile(2) }
    }
}
