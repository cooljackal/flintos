// SPDX-License-Identifier: Apache-2.0

//! Joins a WPA2 network with the first-party Rust supplicant.
//!
//! The proof that the whole phase-3 stack works end to end on hardware: the
//! generalized [`Station`] interface, the ESP32 blob backend, and the
//! first-party 4-way handshake in `lib/wpa` over `lib/crypto`. This associates
//! to a real access point and reports what happened.
//!
//! # Credentials
//!
//! The SSID and passphrase are read from the environment **at compile time**,
//! never committed:
//!
//! ```text
//! FLINT_WIFI_SSID=MyNetwork FLINT_WIFI_PASS=the-passphrase \
//!     make flash APP=wificonnect BOARD=board-esp32-devkitc EXTRA_FEATURES=blobs
//! ```
//!
//! Built without them, it says what to set — so a clone still
//! builds and a credential is never a build dependency.

#![no_std]
#![no_main]

use api::task::{self, Task};
use hal::types::Priority;

kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("wificonnect", run)
        .priority(Priority::Normal(2))
        .stack(if cfg!(feature = "https") { 32768 } else { 16384 })
        .spawn().expect("network task stack");
}

/// The network to join, from the environment at build time. `None` if unset.
#[cfg(feature = "blobs")]
const SSID: Option<&str> = option_env!("FLINT_WIFI_SSID");
#[cfg(feature = "blobs")]
const PASS: Option<&str> = option_env!("FLINT_WIFI_PASS");

/// The build with no archives to call.
#[cfg(not(feature = "blobs"))]
fn run() {
    loop {
        api::log_warn!("built without the blobs; nothing to connect with");
        api::log_warn!("  make blobs");
        api::log_warn!("  FLINT_WIFI_SSID=.. FLINT_WIFI_PASS=.. make flash APP=wificonnect BOARD=.. EXTRA_FEATURES=blobs");
        task::sleep_ms(5000);
    }
}

#[cfg(feature = "blobs")]
fn run() {
    use hal::wifi::{ConnectRequest, Credentials, Security, Ssid, Station};

    task::sleep_ms(200);
    api::log_info!("starting");

    // Bring the radio up in station mode: nvs, heap, init, mode, start — the
    // sequence the backend now owns, with the event handler installed before
    // the start. A failed step comes back as `WifiError::Backend(rc)`.
    let mut station = match radio_esp32::station::EspStation::bring_up(on_event) {
        Ok(s) => s,
        Err(e) => {
            api::log_error!("bring-up failed: {}", e);
            task::exit();
        }
    };
    api::log_info!("station up");

    let (Some(ssid), Some(pass)) = (SSID, PASS) else {
        api::log_warn!("no credentials compiled in; set FLINT_WIFI_SSID / FLINT_WIFI_PASS");
        task::exit();
    };
    let Some(ssid_val) = Ssid::new(ssid.as_bytes()) else {
        api::log_error!("SSID too long");
        task::exit();
    };

    // The driver scans during connect. Use wifiscan for a separate survey.
    let req = ConnectRequest {
        ssid: ssid_val,
        security: Security::Wpa2Psk,
        credentials: Credentials::Passphrase(pass.as_bytes()),
        bssid: None,
        channel: None,
    };
    let start = api::timer::now_ms();
    let accepted = match station.connect(&req) {
        Ok(()) => true,
        Err(e) => {
            api::log_error!("connect refused: {:?}", e);
            false
        }
    };
    let staged = api::timer::now_ms();
    api::log_info!("[health] config_ms={} accepted={}", staged - start, accepted);

    use hal::wifi::StationState;
    if accepted {
        task::wait_until(|| station.status().state != StationState::Connecting, 20_000);
    }
    let state = station.status().state;
    api::log_info!("[health] join_ms={} state={:?}", api::timer::now_ms() - staged, state);
    if state == StationState::Connected {
        #[cfg(not(feature = "https"))]
        let mut first = true;
        #[cfg(feature = "https")]
        let result = radio_esp32::net::https_probe(45_000).map(|p| {
            if let Ok(line) = core::str::from_utf8(&p.resp[..p.resp_len]) {
                api::log_info!("[net] HTTPS {:?}", line.lines().next());
            }
            p
        });
        #[cfg(not(feature = "https"))]
        let result = radio_esp32::net::dns_tcp_service("example.com", 80, 20_000, |p| {
            if first {
                first = false;
                if let Ok(line) = core::str::from_utf8(&p.resp[..p.resp_len]) {
                    api::log_info!("[net] peer said: {:?}", line.lines().next());
                }
            }
            api::log_info!("[net] state {:?}, refreshing gateway", station.status().state);
            station.status().state == StationState::Connected
        });
        if let Err(e) = result {
            api::log_error!("[net] probe failed: {}", e);
        }
    } else {
        api::log_warn!("join unsuccessful; not starting the network");
    }

    // Report the running state each second thereafter.
    let mut i = 0;
    loop {
        task::sleep_ms(1000);
        i += 1;
        if i % 5 == 0 {
            api::log_info!("state: {:?}", station.status().state);
        }
    }
}

/// The station's events, on the dispatch task.
#[cfg(feature = "blobs")]
fn on_event(event: hal::wifi::StationEvent) {
    use hal::wifi::StationEvent;
    match event {
        StationEvent::ScanDone { .. } => {}
        StationEvent::Connected { channel, .. } => {
            api::log_info!("[wifi] CONNECTED channel {}", channel);
        }
        StationEvent::Disconnected { reason } => {
            api::log_warn!("[wifi] DISCONNECTED: {:?}", reason)
        }
    }
}
