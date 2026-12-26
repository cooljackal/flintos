// SPDX-License-Identifier: Apache-2.0
#![no_std]
pub mod alarm;
pub mod clock;
pub mod dma;
#[cfg(any(test, target_arch = "xtensa"))]
pub mod efuse;

// ESP-IDF hal/esp32s2/brownout_hal.c and esp_system/port/brownout.c.
// Keep the analog voltage threshold selected by the bootloader.
const BROWNOUT: *mut u32 = 0x3f4080e4 as *mut u32;
const RESET_POLICY: u32 = (1 << 30) | (1 << 27) | (1 << 26) | (0x3ff << 16)
    | (3 << 14) | (2 << 4) | 1;

/// Check the detector, hardware reset, RF and flash shutdown and wait fields.
#[cfg(target_arch = "xtensa")]
pub fn brownout_armed() -> bool {
    unsafe { BROWNOUT.read_volatile() & 0x4fff_fff1 == RESET_POLICY }
}
pub mod ulp;

#[cfg(target_arch = "xtensa")]
#[path = "../../esp32/src/app_desc.rs"]
pub mod app_desc;

use hal::soc::{SocCapabilities, SystemOnChip};
pub struct Esp32s2;

impl hal::dma::DmaReach for Esp32s2 {
    fn reachable(&self, addr: u32, len: u32) -> bool {
        hal::dma::range_within(addr, len, 0x3ffb0000, 0x40000000)
    }
}

impl SystemOnChip for Esp32s2 {
    type Dma = Self;
    const DMA: Self = Self;
    const DEFAULT_CPU_HZ: u32 = 80_000_000;
    const APB_HZ: u32 = 80_000_000;
    const CAPABILITIES: SocCapabilities = SocCapabilities {
        cores: 1,
        interrupt_matrix: true,
        cache_off_execution: true,
        hardware_rng: true,
    };
    const PERIPHERAL_WINDOW: (u32, u32) = (0x3f400000, 0x3f4fffff);
    const MAX_GPIO: u8 = 46;
    unsafe fn configure_cpu_clock() {
        BROWNOUT.write_volatile(RESET_POLICY);
        // ESP-IDF esp32s2 rtc_clk_cpu_freq_to_pll_mhz uses the same bias
        // for 80 and 160 MHz. Only change the CPU divider on a running PLL.
        #[cfg(all(target_os = "none", feature = "radio-clock"))]
        {
            let source = (0x3f4c008c as *const u32).read_volatile();
            let cpu = 0x3f4c0018 as *mut u32;
            let conf = cpu.read_volatile();
            if (source >> 10) & 3 == 1 && conf & 3 == 0 {
                cpu.write_volatile(conf | 1);
                extern "C" { fn ets_update_cpu_frequency(mhz: u32); }
                ets_update_cpu_frequency(160);
            }
        }
    }
    unsafe fn reset_cause() -> u32 {
        (0x3f408038 as *const u32).read_volatile() & 0x3f
    }
    fn reset_cause_name(cause: u32) -> &'static str {
        match cause {
            1 => "power on",
            3 => "software reset",
            7 => "timer group 0 watchdog",
            8 => "timer group 1 watchdog",
            9 => "RTC watchdog",
            12 => "CPU reset",
            15 => "brownout",
            _ => "unknown",
        }
    }
    fn measure_cpu_hz(counter: fn() -> Option<u32>) -> Option<u32> {
        let start = micros();
        let c = counter()?;
        for _ in 0..500_000 {
            let elapsed = micros().wrapping_sub(start);
            if elapsed >= 2000 {
                let mhz = (counter()?.wrapping_sub(c) + elapsed as u32 / 2) / elapsed as u32;
                return mhz.checked_mul(1_000_000).filter(|f| *f >= 1_000_000);
            }
        }
        None
    }
}

// ESP-IDF esp32s2 timer_group_reg.h. TIMG0/T0 counts upwards at APB/80.
const TIMER: *mut u32 = 0x3f41f000 as *mut u32;
/// # Safety
/// Call once before enabling interrupts, with exclusive ownership of TIMG0/T0.
pub unsafe fn init_clock() {
    TIMER.write_volatile(0);
    TIMER.add(6).write_volatile(0);
    TIMER.add(7).write_volatile(0);
    TIMER.add(8).write_volatile(1);
    TIMER.write_volatile((3 << 30) | (80 << 13));
}

pub fn micros() -> u64 {
    #[cfg(not(target_arch = "xtensa"))]
    return 0;
    #[cfg(target_arch = "xtensa")]
    unsafe {
        TIMER.add(3).write_volatile(1 << 31);
        loop {
            let hi = TIMER.add(2).read_volatile();
            let lo = TIMER.add(1).read_volatile();
            if TIMER.add(2).read_volatile() == hi {
                return (u64::from(hi) << 32) | u64::from(lo);
            }
        }
    }
}

pub mod intr_map {
    // esp32s2 core-isa.h level 1 external inputs, excluding timer 6 and SW 7.
    pub fn can_serve_peripheral(input: u8) -> bool {
        matches!(input, 0..=5 | 8..=9 | 12..=13 | 17..=18)
    }
    /// # Safety
    /// Caller owns this peripheral interrupt and has installed the handler.
    pub unsafe fn route(source: u8, input: u8) -> bool {
        if source > 94 || !can_serve_peripheral(input) {
            return false;
        }
        (0x3f4c2000 as *mut u32)
            .add(source as usize)
            .write_volatile(input.into());
        true
    }
}

pub mod watchdog;

impl hal::reset::PanicRecovery for Esp32s2 {
    unsafe fn arm_panic_recovery(timeout_ms: u32) -> bool {
        unsafe { watchdog::Group::Tick.arm(timeout_ms) };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn brownout_enables_reset_and_shutdown_without_counter_clear() {
        assert_eq!(RESET_POLICY, 0x4fff_c021);
    }
    use hal::dma::DmaReach;
    #[test]
    fn s2_memory_and_interrupt_limits() {
        assert!(Esp32s2::DMA.reachable(0x3ffb0000, 0x50000));
        assert!(!Esp32s2::DMA.reachable(0x3fffffff, 2));
        assert!(!Esp32s2::DMA.reachable(0x40028000, 4));
        for n in 0..32 {
            assert_eq!(
                intr_map::can_serve_peripheral(n),
                (0x637ff & !0x4c0) & (1 << n) != 0
            );
        }
    }
}
