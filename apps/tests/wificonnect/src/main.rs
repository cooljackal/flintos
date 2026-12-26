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

/// Snapshot the driver task under the scheduler lock, then print outside it.
/// No SSID, MAC address or credentials are included.
#[cfg(feature = "blobs")]
fn radio_health(station: &radio_esp32::station::EspStation) {
    let stack = kernel::scheduler::with(|s| {
        s.tasks.iter().flatten().find(|t| t.name == "wifi")
            .map(|t| (t.stack_hwm, t.stack_size))
    });
    if let Some((used, size)) = stack {
        api::log_info!("[health] wifi_stack_peak={} capacity={}", used, size);
    }
    if let Ok((channel, rssi)) = station.associated_signal() {
        api::log_info!("[health] channel={} rssi_dbm={}", channel, rssi);
    }
}

fn main() {
    Task::new("wificonnect", run)
        .priority(Priority::Normal(2))
        .stack(if cfg!(any(feature = "https", feature = "xarxa")) { 32768 } else { 16384 })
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
    // The probe gets credentials from the build. Never copy them to NVS.
    if let Err(e) = station.use_ram_storage() {
        api::log_error!("RAM-only station settings failed: {}", e);
        task::exit();
    }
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
    use hal::wifi::StationState;
    #[cfg(feature = "xarxa")]
    let mut resources = radio_esp32::net::experimental::Resources::station();
    #[cfg(feature = "xarxa")]
    let mut client = match radio_esp32::net::experimental::Client::new(&mut resources) {
        Ok(c) => c,
        Err(e) => {
            api::log_error!("[xarxa] {}", e);
            task::exit();
        }
    };
    // This probe has one immutable target. Reuse its configuration only
    // after the driver has accepted a first attempt.
    let mut configured = false;
    let mut retry = radio_esp32::station::Backoff::default();
    #[cfg(feature = "recovery-test")]
    let mut exercise = true;
    loop {
        // Never submit a second connect while an earlier request is pending.
        if station.status().state == StationState::Disconnected {
            let start = api::timer::now_ms();
            let join = if configured { station.reconnect() } else { station.connect(&req) };
            match join {
                Ok(()) => {
                    configured = true;
                    let staged = api::timer::now_ms();
                    task::wait_until(|| station.status().state != StationState::Connecting, 20_000);
                    api::log_info!("[health] config_ms={} join_ms={} state={:?}",
                        staged - start, api::timer::now_ms() - staged, station.status().state);
                }
                Err(e) => api::log_error!("connect refused: {:?}", e),
            }
        }
        if station.status().state == StationState::Connected {
            let mut first = true;
            let keep = |probe: &radio_esp32::net::Probe| {
                if first {
                    first = false;
                    retry.recovered();
                    radio_health(&station);
                    if let Ok(line) = core::str::from_utf8(&probe.resp[..probe.resp_len]) {
                        api::log_info!("[net] peer said: {:?}", line.lines().next());
                    }
                    #[cfg(feature = "recovery-test")]
                    if exercise {
                        exercise = false;
                        api::log_info!("[retry] requesting test disconnect");
                        return false;
                    }
                }
                #[cfg(feature = "soak")]
                api::log_info!("[bench] free={} largest={}",
                    kernel::heap::free_bytes(kernel::heap::Caps::Internal),
                    kernel::heap::largest_free_block(kernel::heap::Caps::Internal));
                let (rx, tx) = radio_esp32::net::drops();
                api::log_info!("[health] online rx_drop={} tx_fail={} events_lost={}",
                    rx, tx, radio_esp32::events::dropped());
                true
            };
            #[cfg(feature = "xarxa")]
            let result = client.service(keep);
            #[cfg(all(feature = "https", not(feature = "xarxa")))]
            let result = radio_esp32::net::https_service(45_000, keep);
            #[cfg(not(any(feature = "https", feature = "xarxa")))]
            let result = radio_esp32::net::dns_tcp_service("example.com", 80, 20_000, keep);
            if let Err(e) = result {
                #[cfg(feature = "dhcp-trace")]
                radio_esp32::net::report_pending_dhcp();
                api::log_warn!("[retry] service ended: {}", e);
            }
            #[cfg(feature = "recovery-test")]
            if result.is_ok() {
                let _ = station.disconnect();
                task::wait_until(|| station.status().state == StationState::Disconnected, 3000);
            }
        }
        if station.status().state == StationState::Connecting {
            let _ = station.disconnect();
            task::wait_until(|| station.status().state == StationState::Disconnected, 3000);
        }
        radio_health(&station);
        let delay = retry.failure_ms();
        api::log_info!("[retry] delay_ms={} state={:?}", delay, station.status().state);
        task::sleep_ms(delay);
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
