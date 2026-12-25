// SPDX-License-Identifier: Apache-2.0
//! Poll the Core2 power key and battery without changing shutdown settings.
#![no_std]
#![no_main]

use api::prelude::*;
use board::axp192::{self, Axp192, AxpResult};
kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("battery", run)
        .stack(4096)
        .spawn()
        .expect("spawn");
}

fn run() {
    let bus = board::pmic_bus().expect("PMIC bus");
    let device = bus.device(axp192::ADDR);
    if let Err(e) = monitor(Axp192::new(&device)) {
        api::log_error!("PMIC error {:?}", e);
    }
}

fn monitor(pmic: Axp192<'_>) -> AxpResult<()> {
    pmic.enable_battery_adc()?;
    sleep_ms(100);
    loop {
        match pmic.battery()? {
            Some(b) => log_info!(
                "{} mV ~{}% charging={} in={} uA out={} uA",
                b.millivolts,
                b.estimated_percent,
                b.charging,
                b.charge_microamps,
                b.discharge_microamps
            ),
            None => log_info!("No battery detected"),
        }
        for _ in 0..20 {
            let event = pmic.take_power_button()?;
            if event.short {
                log_info!("Power key short press");
            }
            if event.long {
                log_info!("Power key long press");
            }
            sleep_ms(100);
        }
    }
}
