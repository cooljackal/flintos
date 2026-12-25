// SPDX-License-Identifier: Apache-2.0
//! Classic ESP32 ULP FSM. Program addresses and retained data offsets are
//! 32-bit words in the 8 KiB RTC slow memory. ULP stores update the low
//! halfword and put instruction metadata in the high half.
//!
//! Register sequence from ESP-IDF components/ulp/ulp.c (ulp_run) and
//! hal/esp32/include/hal/rtc_cntl_ll.h. This is not the S2 RISC-V ULP.

use crate::{addr::RTC_CNTL_BASE as RTC, reg, sleep};

const SENS: u32 = 0x3ff4_8800;
const MEM: u32 = 0x5000_0000;
const WORDS: usize = 2048;
const TIMER: u32 = 1 << 24;
const ULP_TRIGGER: u32 = 1 << 9;
const WAKE_FORCE: u32 = 1 << 21;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidProgram,
    InvalidPeriod,
    Sleep(sleep::SleepError),
}

fn validate(words: usize, entry: usize, cycles: u32) -> Result<(), Error> {
    if words > WORDS || entry >= words {
        return Err(Error::InvalidProgram);
    }
    if cycles == 0 {
        return Err(Error::InvalidPeriod);
    }
    Ok(())
}

/// Disable periodic launches. An already running program must halt before
/// its code or data can be replaced.
///
/// # Safety
/// Caller owns the ULP timer and RTC controller.
pub unsafe fn stop() {
    unsafe {
        reg::clear(reg::at(RTC, 0x18), TIMER);
        crate::cpu_clk::delay_us(10);
    }
}

/// Load words at address zero and enable periodic execution at `entry`.
/// `cycles` is the idle interval in slow-clock ticks, excluding FSM overhead.
///
/// # Safety
/// Own RTC slow RAM and the idle ULP exclusively. Supply trusted, terminating
/// instructions that access only resources reserved for this program.
pub unsafe fn start(program: &[u32], entry: usize, cycles: u32) -> Result<(), Error> {
    validate(program.len(), entry, cycles)?;
    unsafe {
        stop();
        for (i, &word) in program.iter().enumerate() {
            reg::write(reg::at(MEM, i as u32 * 4), word);
        }
        reg::modify(
            reg::at(SENS, 0x2c),
            (0x7ff << 11) | (1 << 8),
            (entry as u32) << 11,
        );
        reg::write(reg::at(SENS, 0x18), cycles);
        reg::modify(reg::at(RTC, 0x2c), 0xff << 8, 2 << 8);
        reg::set(reg::at(RTC, 0), (1 << 20) | (1 << 17) | (1 << 14));
        reg::set(reg::at(RTC, 0x18), TIMER);
    }
    Ok(())
}

/// Read the data half of one RTC slow memory word.
/// # Safety
/// Caller owns this word and has coordinated access with the ULP.
pub unsafe fn read(index: usize) -> Option<u16> {
    (index < WORDS).then(|| unsafe { reg::read(reg::at(MEM, index as u32 * 4)) as u16 })
}

/// Whether the ULP requested wake on the most recent deep sleep reset.
/// # Safety
/// Reads RTC controller registers.
pub unsafe fn woke_from_ulp() -> bool {
    unsafe { crate::reset::cause() == 5 && reg::read(reg::at(RTC, 0x38)) & ULP_TRIGGER != 0 }
}

/// Run a program during deep sleep, with an independent RTC timer fallback.
/// Successful sleep resets the main CPU. On failure stop periodic execution
/// and restore the previous RTC power and wake settings.
///
/// # Safety
/// Same requirements as [`start`] and [`sleep::deep_sleep`]. The program
/// must issue WAKE only when the RTC controller is ready to wake.
pub unsafe fn deep_sleep(
    program: &[u32],
    entry: usize,
    cycles: u32,
    backup_us: u64,
) -> Result<(), Error> {
    if backup_us == 0 {
        return Err(Error::InvalidPeriod);
    }
    unsafe {
        start(program, entry, cycles)?;
        let pwc = reg::at(RTC, 0x80);
        let state = reg::at(RTC, 0x18);
        let mask = (1 << 17) | (1 << 16) | (1 << 9);
        let saved = reg::read(pwc) & mask;
        let force = reg::read(state) & WAKE_FORCE;
        reg::modify(pwc, mask, 1 << 16);
        reg::set(state, WAKE_FORCE);
        let result = sleep::deep_sleep_with(backup_us, ULP_TRIGGER);
        stop();
        reg::modify(pwc, mask, saved);
        reg::modify(state, WAKE_FORCE, force);
        result.map_err(Error::Sleep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_bad_images_before_touching_rtc() {
        for (n, entry) in [(0, 0), (1, 1), (2049, 0)] {
            assert_eq!(validate(n, entry, 1), Err(Error::InvalidProgram));
        }
        assert_eq!(validate(2048, 2047, 1), Ok(()));
        assert_eq!(validate(1, 0, 0), Err(Error::InvalidPeriod));
        assert_eq!(unsafe { read(2048) }, None);
    }
}
