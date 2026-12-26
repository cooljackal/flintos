// SPDX-License-Identifier: Apache-2.0
//! Read the Core2 or original StickC clock without overwriting its backup state.
#![no_std]
#![no_main]

use api::prelude::*;
use bm8563::{Bm8563, Error};

kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("rtc", run).stack(4096).spawn().expect("spawn");
}

fn run() {
    let port = board::active::rtc_bus().expect("RTC bus");
    let device = port.device(bm8563::ADDR);
    let rtc = Bm8563::new(&device);
    loop {
        match rtc.read() {
            Ok(t) => log_info!(
                "{}-{:02}-{:02} {:02}:{:02}:{:02} weekday {}",
                t.year,
                t.month,
                t.day,
                t.hour,
                t.minute,
                t.second,
                t.weekday
            ),
            Err(Error::VoltageLow) => api::log_error!("RTC voltage low, set clock before use"),
            Err(e) => api::log_error!("RTC error {:?}", e),
        }
        sleep_ms(1000);
    }
}
