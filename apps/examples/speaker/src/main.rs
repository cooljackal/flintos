// SPDX-License-Identifier: Apache-2.0
//! Two quarter-second calibration tones. Tap the power button to replay.
#![no_std]
#![no_main]

use api::prelude::*;
kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("speaker", run)
        .stack(4096)
        .spawn()
        .expect("spawn");
}

fn run() {
    let mut speaker = board::active::speaker().expect("speaker");
    // 1 kHz sine at about -24 dBFS.
    let cycle: [i16; 32] = [
        0, 400, 784, 1138, 1448, 1703, 1892, 2009, 2048, 2009, 1892, 1703, 1448, 1138, 784, 400, 0,
        -400, -784, -1138, -1448, -1703, -1892, -2009, -2048, -2009, -1892, -1703, -1448, -1138,
        -784, -400,
    ];
    let pcm: [i16; 256] = core::array::from_fn(|i| cycle[i % 32]);
    sleep_ms(1500);
    let port = board::pmic_bus().expect("PMIC bus");
    let device = port.device(board::axp192::ADDR);
    let pmic = board::axp192::Axp192::new(&device);
    loop {
        for n in 1..=2 {
            log_info!("Tone {} starting", n);
            if let Err(e) = speaker.play(&pcm, 32) {
                api::log_error!("Speaker failed {:?}", e);
                return;
            }
            log_info!("Tone {} DMA complete, amplifier muted", n);
            sleep_ms(500);
        }
        log_info!("Ready for a short power key press");
        loop {
            sleep_ms(100);
            match pmic.take_power_button() {
                Ok(event) if event.short => {
                    log_info!("Power key short press, replaying");
                    break;
                }
                Ok(_) => {}
                Err(e) => {
                    api::log_error!("Power key read failed {:?}", e);
                    sleep_ms(1000);
                }
            }
        }
    }
}
