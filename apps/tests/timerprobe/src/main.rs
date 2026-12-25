// SPDX-License-Identifier: Apache-2.0
//! Run without a radio stack. The service task normally owns the alarm.
#![no_std]
#![no_main]

use api::prelude::*;
use kernel::alarm;

kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("timerprobe", run).stack(4096).spawn().unwrap();
}

fn run() {
    // This probe is the only user of the board's compare timer.
    let available = unsafe { alarm::init() };
    assert_eq!(available, alarm::is_available());
    if !available {
        log_info!("No alarm available");
        return;
    }
    alarm::set_after_us(20_000);
    alarm::cancel();
    assert!(!alarm::wait(40));
    for _ in 0..8 {
        alarm::set_after_us(250_000);
        alarm::set_after_us(10_000);
        assert!(alarm::wait(100));
    }
    assert!(!alarm::wait(30));
    log_info!("PASS alarm cancel, replacement and eight one-shot interrupts");
}
