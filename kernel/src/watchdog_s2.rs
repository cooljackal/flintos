// SPDX-License-Identifier: Apache-2.0
//! Independent S2 timer-group watchdogs for kernel and idle progress.
use portable_atomic::{AtomicBool, Ordering};
use soc_esp32s2::watchdog::Group;

pub const KERNEL_TIMEOUT_MS: u32 = 5000;
pub const IDLE_TIMEOUT_MS: u32 = 10000;
static ARMED: AtomicBool = AtomicBool::new(false);

/// # Safety
/// Opts into hardware reset if interrupts or the idle task stop running.
pub unsafe fn arm() {
    crate::arch::cs_with(|| unsafe {
        Group::Tick.arm(KERNEL_TIMEOUT_MS);
        Group::Idle.arm(IDLE_TIMEOUT_MS);
        ARMED.store(true, Ordering::Release);
    });
}

/// # Safety
/// The caller accepts that a hung board will no longer recover.
pub unsafe fn disarm() {
    crate::arch::cs_with(|| unsafe {
        ARMED.store(false, Ordering::Release);
        Group::Tick.disarm();
        Group::Idle.disarm();
    });
}

pub fn is_armed() -> bool {
    ARMED.load(Ordering::Acquire)
}

pub(crate) fn feed_from_tick() {
    if is_armed() {
        unsafe { Group::Tick.feed() }
    }
}

pub(crate) fn feed_from_idle() {
    if is_armed() {
        unsafe { Group::Idle.feed() }
    }
}
