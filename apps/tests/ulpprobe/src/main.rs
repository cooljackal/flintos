// SPDX-License-Identifier: Apache-2.0
//! Three ULP timer runs while both main cores sleep. RTC timer fallback
//! is a failure. Regenerate instructions using
//! `python tools/ulp-words.py apps/tests/ulpprobe/counter.s`.
#![no_std]
#![no_main]

use api::prelude::*;
use soc_esp32::ulp;

kernel::flint_app!(main, abi = 2);

// The ten instructions in counter.s followed by padding and a zero counter.
const IMAGE: [u32; 17] = [
    0x72800101, 0xd0000004, 0x72000010, 0x68000004, 0x820a0003, 0x29cc0030, 0x82060001, 0x1c600006,
    0x90000001, 0xb0000000, 0, 0, 0, 0, 0, 0, 0,
];

fn main() {
    Task::new("ulp", run).stack(4096).spawn().unwrap();
}

fn run() {
    // This probe exclusively owns the ULP, its timer and RTC slow memory.
    unsafe {
        ulp::stop();
        if soc_esp32::reset::cause() == 5 {
            let counter = ulp::read(16).unwrap();
            let wake = ulp::woke_from_ulp();
            log_info!("ULP wake={} counter={}", wake, counter);
            assert!(wake && counter == 3);
            log_info!("PASS ULP deep sleep");
            return;
        }
        log_info!("Starting ULP, 3 periods and 5 s backup");
        sleep_ms(300);
        ulp::deep_sleep(&IMAGE, 0, 45_000, 5_000_000).unwrap();
        panic!("deep sleep returned");
    }
}
