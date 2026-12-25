// SPDX-License-Identifier: Apache-2.0
//! make build APP=bleprobe BOARD=board-m5-core2 EXTRA_FEATURES=ble
#![no_std]
#![no_main]
use api::prelude::*;
kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("bleprobe", run).stack(12288).spawn().unwrap();
}

fn run() {
    #[cfg(feature = "ble")]
    {
        sleep_ms(500);
        let bytes = unsafe { kernel::heap::init_from_map() };
        log_info!("BLE heap {} bytes", bytes);
        // The probe reserves the BT memory map and owns both radio and VHCI.
        match unsafe { radio_esp32::adapter::bt::init() } {
            Ok(()) => {
                if let Err(e) = radio_esp32::adapter::bt::host::run() {
                    api::log_error!("BLE host failed {}", e);
                }
            }
            Err(e) => api::log_error!("BLE startup failed {}", e),
        }
    }
    #[cfg(not(feature = "ble"))]
    log_info!("Enable EXTRA_FEATURES=ble with Espressif archives installed");
}
