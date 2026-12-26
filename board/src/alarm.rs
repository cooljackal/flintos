// SPDX-License-Identifier: Apache-2.0

//! Compare timer selection. Classic ESP32 uses TG0 LAC, independent of
//! the four general timers used by the clock and peripheral tests.

#[cfg(feature = "esp32-drivers")]
pub use esp32::EspAlarmTimer as AlarmTimer;

#[cfg(feature = "board-esp32s2")]
pub use soc_esp32s2::alarm::AlarmTimer;

/// Level-one CPU input reserved for the Xtensa radio timer.
/// Other boards never route an interrupt when claim returns None.
pub const ALARM_CPU_INT: u8 = 9;

#[cfg(feature = "esp32-drivers")]
mod esp32 {
    use esp32_timg::lact::{Lact, TG0_LACT_INTR_SOURCE, TICKS_PER_US};
    use esp32_timg::Group;
    use hal::timer::CompareTimer;

    /// Wraps the LAC timer so it speaks the portable seam.
    pub struct EspAlarmTimer(Lact);

    impl CompareTimer for EspAlarmTimer {
        unsafe fn claim() -> Option<Self> {
            // APB in MHz from the one authority; the LAC divider needs it. There
            // is no dynamic frequency scaling on this chip (#38), so it is fixed.
            let apb_mhz = <soc_esp32::Esp32 as hal::soc::SystemOnChip>::APB_HZ / 1_000_000;
            unsafe { Lact::new(Group::Timg0, apb_mhz) }.map(EspAlarmTimer)
        }

        fn interrupt_source(&self) -> u8 {
            TG0_LACT_INTR_SOURCE
        }

        fn enable_interrupt(&self) {
            self.0.enable_interrupt();
        }

        fn set_after_us(&self, after_us: u64) {
            // Absolute deadline in ticks, exactly as before the seam: sample the
            // counter and add the delay converted to the LAC's ticks.
            let now = self.0.now_ticks();
            self.0.set_alarm(now + after_us * TICKS_PER_US);
        }

        // `clear_alarm` and `clear_interrupt` run from the IRAM-safe `on_alarm`
        // handler while a flash op has the cache off, so they must be in RAM
        // rather than a flash-resident forwarder. `#[inline]` folds them into
        // the IRAM caller; the `.iram1.alarm` section is belt-and-suspenders in
        // case the inliner declines, since this path only materialises once the
        // Wi-Fi blob arms a timer and cannot be checked in a probe build. The
        // LAC methods underneath are already in `.iram1.lact`.
        #[inline]
        #[cfg_attr(target_os = "none", link_section = ".iram1.alarm")]
        fn clear_alarm(&self) {
            self.0.clear_alarm();
        }

        #[inline]
        #[cfg_attr(target_os = "none", link_section = ".iram1.alarm")]
        fn clear_interrupt(&self) {
            self.0.clear_interrupt();
        }
    }
}

/// No compare timer allocated on this board. The uninhabited type prevents
/// any register access, even if a caller attempts to initialize the alarm.
#[cfg(not(any(feature = "esp32-drivers", feature = "board-esp32s2")))]
pub enum AlarmTimer {}

#[cfg(not(any(feature = "esp32-drivers", feature = "board-esp32s2")))]
impl hal::timer::CompareTimer for AlarmTimer {
    unsafe fn claim() -> Option<Self> {
        None
    }
    fn interrupt_source(&self) -> u8 {
        match *self {}
    }
    fn enable_interrupt(&self) {
        match *self {}
    }
    fn set_after_us(&self, _: u64) {
        match *self {}
    }
    fn clear_alarm(&self) {
        match *self {}
    }
    fn clear_interrupt(&self) {
        match *self {}
    }
}

#[cfg(test)]
mod tests {
    use super::AlarmTimer;
    use hal::timer::CompareTimer;
    #[test]
    fn board_selects_a_compare_timer_or_declines_the_claim() {
        fn check<T: CompareTimer>() {}
        check::<AlarmTimer>();
        #[cfg(not(any(feature = "esp32-drivers", feature = "board-esp32s2")))]
        assert!(unsafe { AlarmTimer::claim() }.is_none());
    }
}
