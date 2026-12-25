// SPDX-License-Identifier: Apache-2.0
//! ESP32-S2 timer-group reset machinery, including terminal panic recovery.
//! ESP-IDF esp32s2 timer_group_reg.h and hal/mwdt_ll.h.

#[derive(Clone, Copy)]
pub enum Group {
    Tick,
    Idle,
}

impl Group {
    fn base(self) -> *mut u32 {
        match self {
            Self::Tick => 0x3f41f000 as *mut u32,
            Self::Idle => 0x3f420000 as *mut u32,
        }
    }

    unsafe fn unlocked(self, f: impl FnOnce(*mut u32)) {
        let base = self.base();
        unsafe { base.add(0x64 / 4).write_volatile(0x50D83AA1) };
        f(base);
        unsafe { base.add(0x64 / 4).write_volatile(0) };
    }

    /// # Safety
    /// Exclusive access to the selected watchdog. Expiration resets the system.
    pub unsafe fn arm(self, ms: u32) {
        unsafe {
            self.unlocked(|base| {
                base.add(0x48 / 4).write_volatile(0);
                // APB 80 MHz / 40000 = two counts per millisecond.
                base.add(0x4c / 4).write_volatile(40000 << 16);
                base.add(0x50 / 4)
                    .write_volatile(ms.saturating_mul(2).max(1));
                base.add(0x60 / 4).write_volatile(1);
                // Stage zero resets the digital system, maximum reset pulse.
                base.add(0x48 / 4)
                    .write_volatile((1 << 31) | (3 << 29) | (7 << 18) | (7 << 15));
            })
        };
    }

    /// # Safety
    /// Only the assigned liveness source may feed this watchdog.
    pub unsafe fn feed(self) {
        unsafe { self.unlocked(|base| base.add(0x60 / 4).write_volatile(1)) };
    }

    /// # Safety
    /// Caller owns the selected watchdog and accepts loss of reset protection.
    pub unsafe fn disarm(self) {
        unsafe { self.unlocked(|base| base.add(0x48 / 4).write_volatile(0)) };
    }
}
