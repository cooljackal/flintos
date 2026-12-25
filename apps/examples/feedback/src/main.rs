// SPDX-License-Identifier: Apache-2.0

//! Three short buzzes with green flashes, then blink the LED alone.
//! Look for the small hole beside the microSD slot and reset button.
//! make flash APP=feedback BOARD=board-m5-core2

#![no_std]
#![no_main]

use api::prelude::*;
use board::active::{set_green_led, set_vibration};
use board::axp192::{self, Axp192, AxpResult, Rail};

kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("feedback", feedback).stack(4096).spawn().expect("spawn");
}

fn feedback() {
    let bus = board::pmic_bus().expect("PMIC bus");
    let device = bus.device(axp192::ADDR);
    let pmic = Axp192::new(&device);
    sleep_ms(1500);
    let result = pulses(&pmic);
    // Attempt both shutdowns even after a failed read or write.
    let motor = set_vibration(&pmic, false);
    let led = set_green_led(&pmic, false);
    match result.and_then(|ok| motor.and(led).map(|_| ok)) {
        Ok(true) => {
            log_info!("PASS: three LED and motor register cycles");
            loop {
                for on in [true, false] {
                    if let Err(e) = set_green_led(&pmic, on) {
                        api::log_error!("LED error: {:?}", e);
                        return;
                    }
                    sleep_ms(1500);
                }
            }
        }
        Ok(false) => api::log_error!("feedback readback mismatch"),
        Err(e) => api::log_error!("feedback I2C error: {:?}", e),
    }
}

fn pulses(pmic: &Axp192<'_>) -> AxpResult<bool> {
    for _ in 0..3 {
        for on in [true, false] {
            set_green_led(pmic, on)?;
            set_vibration(pmic, on)?;
            let enabled = pmic.rail_enabled(Rail::Ldo3)?;
            let mv = pmic.rail_millivolts(Rail::Ldo3)?;
            let duty = pmic.gpio1_pwm()?;
            log_info!("LED duty={} motor={} {} mV", duty, enabled, mv);
            let expected = if on { 0 } else { 255 };
            if enabled != on || duty != expected || mv != 2000 {
                return Ok(false);
            }
            sleep_ms(if on { 200 } else { 800 });
        }
    }
    Ok(true)
}
