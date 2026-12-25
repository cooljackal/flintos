// SPDX-License-Identifier: Apache-2.0
//! S2 RTC slow RAM, periodic ULP execution and deep sleep wake.
//! See ESP-IDF ulp/ulp.c, esp32s2 rtc_cntl_reg.h and rtc_sleep.c.
const RTC: usize = 0x3f408000;
const MEM: usize = 0x50000000;
const TIMER: usize = 0xf8;
const CTRL: usize = 0xfc;
const CPU: usize = 0x100;
const ENABLE: u32 = 1 << 31;
const FSM: u32 = 1 << 23;
const DONE_FORCE: u32 = 1 << 24;
const INTERRUPTS: u32 = (1 << 17) | (1 << 13) | (1 << 5);
pub const RISCV_WAKE: u32 = 1 << 11;
pub const FSM_WAKE: u32 = 1 << 9;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Image,
    Period,
    SleepFailed,
}

fn validate(len: usize, cycles: u32) -> Result<(), Error> {
    if !(1..=2048).contains(&len) {
        return Err(Error::Image);
    }
    if !(1..=0xffffff).contains(&cycles) {
        return Err(Error::Period);
    }
    Ok(())
}
fn get(reg: usize) -> u32 {
    unsafe { ((RTC + reg) as *const u32).read_volatile() }
}
fn put(reg: usize, n: u32) {
    unsafe { ((RTC + reg) as *mut u32).write_volatile(n) }
}
fn change(reg: usize, clear: u32, set: u32) {
    put(reg, (get(reg) & !clear) | set)
}
fn delay() {
    let t = crate::micros();
    while crate::micros().wrapping_sub(t) < 25 {
        core::hint::spin_loop()
    }
}

/// # Safety
/// Own this RTC slow RAM word and coordinate with any running program.
pub unsafe fn read(index: usize) -> Option<u32> {
    (index < 2048).then(|| ((MEM + 4 * index) as *const u32).read_volatile())
}
/// Stop future launches. A currently running program must halt on its own.
/// # Safety
/// Own both ULP engines and their timer. The SoC microsecond clock must run.
pub unsafe fn stop() {
    change(TIMER, ENABLE, 0);
    delay();
}

/// Run a trusted FSM image from word zero, with idle interval in RTC slow ticks.
/// # Safety
/// Own the idle ULP, RTC slow RAM and controller. Supply a terminating image
/// and initialize the SoC microsecond clock before use.
pub unsafe fn start(program: &[u32], cycles: u32) -> Result<(), Error> {
    launch(program, cycles, false)
}
/// Launch an S2 RV32 ULP image at address zero.
/// # Safety
/// Same ownership and clock requirements as [`start`]. The RV32 program must
/// clear DONE on entry and request shutdown before the next scheduled run.
pub unsafe fn start_riscv(program: &[u32], cycles: u32) -> Result<(), Error> {
    launch(program, cycles, true)
}
unsafe fn launch(program: &[u32], cycles: u32, riscv: bool) -> Result<(), Error> {
    validate(program.len(), cycles)?;
    stop();
    for (i, &word) in program.iter().enumerate() {
        ((MEM + i * 4) as *mut u32).write_volatile(word);
    }
    put(TIMER, 0);
    if riscv {
        // ESP-IDF ulp_riscv.c resets the coprocessor before selecting it.
        change(CPU, 0, 1 << 22);
        delay();
        change(CPU, (1 << 22) | FSM, DONE_FORCE | 1);
    } else {
        change(CPU, DONE_FORCE | 1, FSM);
    }
    change(CTRL, 1 << 30, 1 << 28);
    change(0x130, 0xffffff00, cycles << 8);
    put(0x4c, INTERRUPTS);
    put(TIMER, ENABLE);
    Ok(())
}

/// A deep sleep reset with no matching ULP bit means the backup woke us.
/// # Safety
/// Read only after reset, before sleep configuration changes.
pub unsafe fn wake_cause() -> Option<u32> {
    (get(0x38) & 63 == 5).then(|| get(0x12c) & 0x1ffff)
}

fn wake_mask(cpu: u32) -> u32 {
    let source = if cpu & FSM != 0 {
        FSM_WAKE
    } else {
        RISCV_WAKE | FSM_WAKE
    };
    (source | 8) << 15
}
/// Power down the digital domain until the ULP or backup RTC alarm wakes it.
/// Success reboots the CPU. Alarm interval is in RTC slow ticks.
/// # Safety
/// Call with exclusive RTC ownership after starting a trusted wake program.
/// Quiesce other work and finish flash writes before sleep.
pub unsafe fn deep_sleep(backup: u32) -> Result<(), Error> {
    if backup == 0 {
        return Err(Error::Period);
    }
    let saved = [0x88, 0x8c, 0x90, 0x3c, 0x68, 4, 8].map(get);
    put(0xc, ENABLE);
    delay();
    let now = ((get(0x14) as u64) << 32) | get(0x10) as u64;
    let alarm = now + u64::from(backup);
    put(8, 0);
    put(4, alarm as u32);
    put(0x4c, (1 << 10) | 3);
    put(8, ((alarm >> 32) as u32 & 0xffff) | (1 << 16));
    change(0x88, (1 << 17) | (1 << 9), 1 << 16);
    change(0x8c, 1 << 20, 1 << 31);
    change(0x90, 1 << 31, 0);
    put(0x3c, wake_mask(get(CPU)));
    put(0x68, 0);
    change(0x18, 0, 1 << 31);
    for _ in 0..5000000 {
        if get(0x44) & 3 != 0 {
            break;
        }
    }
    change(0x18, 1 << 31, 0);
    stop();
    put(8, 0);
    for (reg, value) in [0x88, 0x8c, 0x90, 0x3c, 0x68, 4, 8].into_iter().zip(saved) {
        put(reg, value)
    }
    Err(Error::SleepFailed)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn select_wake_sources() {
        assert_eq!(wake_mask(FSM) >> 15, 0x208);
        assert_eq!(wake_mask(DONE_FORCE) >> 15, 0xa08);
    }
    #[test]
    fn bounds_before_mmio() {
        for len in [0, 2049] {
            assert_eq!(validate(len, 1), Err(Error::Image));
        }
        for cycles in [0, 0x1000000] {
            assert_eq!(validate(1, cycles), Err(Error::Period));
        }
        assert_eq!(validate(2048, 0xffffff), Ok(()));
        assert_eq!(unsafe { read(2048) }, None);
        assert_eq!(unsafe { deep_sleep(0) }, Err(Error::Period));
    }
}
