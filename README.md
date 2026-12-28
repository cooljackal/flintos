<!-- SPDX-License-Identifier: Apache-2.0 -->

<img src="doc/flintos.svg" alt="FlintOS" width="100%">

**FlintOS is a preemptive real-time OS for ESP32, ESP32-S2 and RP2040 boards, written in `no_std` Rust.**

[Quickstart](#quickstart) · [Architectures](#architectures) · [Supported boards](#supported-boards) · [Documentation][wiki] · [API reference][apidocs] · [Issues][issues]

[![License](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)
[![CI](https://github.com/cooljackal/flintos/actions/workflows/ci.yml/badge.svg)](https://github.com/cooljackal/flintos/actions/workflows/ci.yml)
[![Status](https://img.shields.io/badge/status-pre--alpha-orange.svg)](#status)

---

## Status

**Pre-alpha. For development and testing only.** All three targets boot and run preemptive tasks on hardware.
Drivers are still evolving and the API can change.

### Architectures

| Architecture | Chip | FlintOS support | Isolated tasks |
|---|---|---|---|
| Arm Cortex-M0+ | RP2040 | Dual-core tested | [Opt-in, Pico tested](doc/rp2040-isolation-acceptance.md) |
| Xtensa LX6 | ESP32 | Dual-core tested on Core2 | [Unavailable (SRAM page size)](doc/xtensa-isolation.md#esp32-core2) |
| Xtensa LX7 | ESP32-S2 | [Single-core tested](doc/esp32s2-acceptance.md) | [Unavailable](doc/xtensa-isolation.md#esp32-s2-wrover) |
| Xtensa LX7 | ESP32-S3 | Planned | — |
| RISC-V | ESP32-C3, ESP32-C6 | Planned | — |

### Kernel

ESP32 (Xtensa LX6) and RP2040 (Arm Cortex-M0+) share these verified features.

| Area | Available on both platforms |
|---|---|
| Scheduling | 48 priorities, 1 ms tick, round-robin scheduling, context switching and task pinning on both cores |
| Interrupts | Routing, nesting, critical sections and task/interrupt race tests |
| Communication | Bounded queues between tasks and from interrupts, mutexes with priority inheritance |
| Diagnostics | Logging, metrics, panic capture, stack high-water marks and reset causes |
| Hardware | Watchdogs, DMA and CPU clock measurement |

On RP2040, [clock measurements](doc/rp2040-clock-acceptance.md) use the nominal
crystal frequency. Only RP2040 supports [isolated compute tasks](doc/rp2040-isolation-acceptance.md).
They have guarded stacks, private data and a restricted API on both cores.
Ordinary tasks and drivers remain trusted. See the [capability audit](doc/rp2040-capability-audit.md).

The single-core **ESP32-S2 (Xtensa LX7)** passed scheduling, priority inheritance,
interrupt queue, watchdog, panic recovery, stack, metrics and DMA tests.
The S2-WROVER also passed [CPU clock switching and factory data checks](doc/esp32s2-acceptance.md#system-checks)
at 80, 160 and 240 MHz. Brownout reset configuration was verified by readback.
See the [S2 board guide](https://flintos.dev/hardware/board-esp32s2/) and [hardware test results](doc/esp32s2-acceptance.md).

### Peripherals

✅ Verified on hardware · 🚧 Partial support · ⛔ No driver · — No dedicated hardware

| Peripheral | ESP32 | ESP32-S2 (LX7) | RP2040 |
|---|---|---|---|
| UART, GPIO and pin routing | ✅ [UART2 DMA loopback](doc/core2-peripherals.md#uart-dma-37) | ✅ UART1 loopback | ✅ |
| I²C and SPI | ✅ | 🚧 Simulated I²C peer, SPI2 loopback | ✅ [Polled transfers](doc/rp2040-bus-acceptance.md) |
| PWM, hardware timers and ADC | ✅ | ✅ ADC1 raw | ✅ |
| Flash key/value storage | ✅ | ✅ Scratch sector | ✅ [Reserved 16 KiB](doc/rp2040-flash-acceptance.md) |
| ADC2 and DAC | ✅ Loopback | ✅ [Limited ranges](doc/esp32s2-acceptance.md#loopback-tests) | — |
| CAN (TWAI) | ✅ [Standard and extended loopback](doc/core2-peripherals.md#can-27) | ✅ Standard frames, self-reception | — |
| I²S | ✅ DMA loopback | ✅ DMA loopback | — |
| ULP coprocessor | ✅ FSM counter and deep-sleep wake (`ulpprobe`) | ✅ FSM and RISC-V deep-sleep wake | — |
| RMT pulse generator | ✅ | ✅ One-shot and loopback | — |
| Cryptographic hardware RNG | ✅ | 🚧 Activity only | — |
| On-chip touch pads | 🚧 Raw measurements | ⛔ | — |
| Wi-Fi | 🚧 [WPA2 station](#esp32-networking) | 🚧 [WPA2 station](doc/esp32s2-acceptance.md#wi-fi-station) | — |
| Bluetooth LE | 🚧 [Advertising and GATT](#esp32-networking) | — | — |
| Ethernet MAC | ⛔ [#70](https://github.com/cooljackal/flintos/issues/70) | — | — |
| SD/SDIO controller | ⛔ [SDIO pin constraints](doc/core2-peripherals.md#sdio-peripheral-37-pending) | — | — |
| SD card over SPI | 🚧 [Core2 reads, writes and removal recovery](doc/core2-sd.md) | ⛔ | 🚧 [Pico probe, hardware unverified](doc/pico-sd.md) |
| Programmable I/O | — | — | ✅ [Polled subset](doc/rp2040-pio-acceptance.md) |
| USB device | — | 🚧 Endpoint tests | ✅ [CDC serial](doc/rp2040-usb-acceptance.md) |
| USB host | — | ⛔ | ⛔ [#177](https://github.com/cooljackal/flintos/issues/177) |

### ESP32 networking

ESP32 and ESP32-S2 use smoltcp by default. The [stack comparison](doc/wifi-reliability.md#stack-comparison)
covers the experimental Xarxa option, memory use and startup times.

The **ESP32-S2-WROVER** joined a WPA2 network, obtained a DHCP lease and
resolved `example.com` with smoltcp. HTTP and HTTPS both returned 200.
[Run the S2 Wi-Fi tests](doc/esp32s2-acceptance.md#wi-fi-station).
Radio settings stay in RAM. The HTTPS test uses a release build and a pinned key.

The **[original M5StickC](https://flintos.dev/hardware/board-m5stickc/)** passed DHCP, DNS, HTTP and HTTPS.
Two [forced disconnect tests](doc/stickc.md#wi-fi) recovered with HTTPS 200.
The cause of earlier intermittent join failures remains unknown.

The **M5Stack Core2** runs Wi-Fi and Bluetooth LE in separate firmware images.

| Feature | Verified on Core2 | Current limits |
|---|---|---|
| WPA2 station | DHCP, DNS and TCP via smoltcp. All 16 requests passed in a 15-minute [soak test](doc/wifi-reliability.md). | Earlier joins sometimes timed out. Group-key rotation used a simulated access point. |
| HTTP and HTTPS | Both returned HTTP 200 from `example.com`. HTTPS uses embedded-tls with TLS 1.3. | The HTTPS probe pins the server’s public key. [Update the pin](doc/plan-radio.md#phase-6--network-stack) when the key changes. |
| Bluetooth LE | A Windows client discovered `FlintOS`, connected, wrote and read back a byte, then reconnected. | One unpaired connection. Anyone nearby can change the test byte. |

[Run the Core2 radio tests](#core2-radio-tests) · [Radio implementation notes](doc/plan-radio.md)

The Wio RP2040 Mini has a separate [ESP8285 Wi-Fi chip](https://github.com/cooljackal/flintos/issues/176).
Networking on RP2040 remains unverified.

<details>
<summary>Hardware test coverage and limits</summary>

- **ESP32 loopback.** DevKitC tests cover DAC to ADC2, ADC2 contention with the radio,
  CAN self-receive and one-pad I²S DMA. They do not establish analog accuracy or
  interoperability on a physical CAN bus.
- **ESP32-S2.** DAC output read back through ADC2 rose with the tested codes
  on GPIO17 and in the upper range on GPIO18. Low codes on GPIO18 gave
  inconsistent readings. External I²C and SPI devices, native USB enumeration and CDC echo
  remain unverified. Use a dedicated blank region for settings. The store refuses
  to write over unrecognized data in the default partition.
- **Pico ADC and entropy.** The ADC test sampled the internal temperature sensor
  1,024 times. Ring oscillator samples provide a best-effort seed only.
- **Pico buses.** Tests covered 4,096 SPI loopback bytes, 1,001 wired I²C transactions
  and timeout recovery. The drivers lack SPI chip-select handling, peripheral DMA
  and I²C address-only scans.
- **Pico flash.** Tests covered both cores, reset persistence, interrupted writes
  and watchdog recovery. Compaction can lose data on power failure.
  Read the [flash test instructions](doc/rp2040-flash-acceptance.md) before erasing storage.
- **Pico USB.** Tests covered CDC streaming, UF2 updates, reconnects and SWD recovery.
  Check [USB requirements](doc/rp2040-usb-acceptance.md) for GPIO15/16 reservations
  on earlier chips.

</details>

### Device drivers

Drivers live in [drivers/logical](drivers/logical/). 🧪 means host tests only.

| Device | Function | Tested on |
|---|---|---|
| BM8563 | Real-time clock and low-voltage detection | ✅ Core2 and StickC |
| AXP192 | Power rails, battery, power button, LED and vibration motor | ✅ Core2, StickC (battery and power rails only) |
| FT6336U | Capacitive touchscreen | ✅ Core2 |
| ILI9342C | 320×240 SPI LCD with DMA | ✅ Core2 |
| MPU6886 | Accelerometer and gyroscope | ✅ Core2, Atom Matrix and StickC |
| WS2812 / SK6812 | Addressable RGB LEDs | ✅ Atom boards |
| BMI270 | Motion sensor identification | 🧪 Host |
| BME280 | Temperature, humidity and pressure | 🧪 Host |
| MAX31855 | SPI thermocouple converter | Host mock and S2 sample decoding |
| PMS5003 | UART particulate matter sensor | S2 UART loopback |
| TFmini-S | UART laser rangefinder | S2 UART loopback |
| SSD1306 | 128×64 monochrome OLED | 🧪 Host |

### Logical drivers

The [LED libraries](https://flintos.dev/developers/libraries/) map panel
coordinates to LED indices (`led-matrix`) and apply strip effects (`led-strip`).
Both have run on hardware.

### Build and test

| Goal | Command |
|---|---|
| Run host tests, including API examples | `make test-host` |
| Check [API examples][apidocs] only | `make test-doc` |
| Run ESP32 self-tests | `make test-target BOARD=board-esp32-devkitc` |
| Run RP2040 tests | `make test-arm-target` or a specific `test-arm-*` target |
| Check dependency layers and package names | `make check-layers` and `make check-names` |
| Report size after building the DevKitC demo | `make size BOARD=board-esp32-devkitc` |
| Check app compatibility without pulling changes | `make upgrade PULL=0` |

## Supported boards

Use the exact `BOARD` value in build and flash commands. There is no default.

| Board | `BOARD` | Hardware coverage |
|---|---|---|
| ESP32-S2-WROVER | `board-esp32s2` | 🟡 [Hardware tested](doc/esp32s2-acceptance.md), native USB enumeration pending |
| ESP32-DevKitC / WROOM-32 | `board-esp32-devkitc` | ✅ Reference board, rev 1 and 3, self-tests and Wi-Fi/IP |
| M5Stack Atom Matrix | `board-m5-atom-matrix` | ✅ LED panel, motion sensor and ADC |
| M5Stack Atom Lite | `board-m5-atom-lite` | ✅ RGB LED |
| M5Stack StickC (original) | `board-m5-stickc` | 🟡 [Display, buttons, motion, RTC, battery, microphone, ULP and Wi-Fi](doc/stickc.md). IR emission unverified |
| [M5Stack Core2](https://flintos.dev/hardware/board-m5-core2/) | `board-m5-core2` | ✅ Power, RTC, motion, LCD, touch, flash, [microSD](doc/core2-sd.md), speaker, LED, vibration and [radio tests](#esp32-networking) |
| Raspberry Pi Pico | `board-raspberry-pi-pico` | ✅ Kernel, peripherals and native USB |
| Wio RP2040 Mini | `board-wio-rp2040-mini` | ✅ Kernel on both cores |
| ESP32-WROVER | `board-esp32-wrover` | 🟡 Manifest only, awaiting a hardware test |

See [pinouts and register maps][boards] or [add a board][add-board].
If you try a classic ESP32-WROVER or an unlisted board, please [share the serial log][issues].

## Quickstart

For ESP32 and ESP32-S2, install Espressif’s Rust toolchain and flash utility first.
See the [setup guide][quickstart] for prerequisites and sample boot output.

```bash
cargo install espup espflash
espup install
. "$HOME/export-esp.sh"  # On Windows, use export-esp.ps1

git clone https://github.com/cooljackal/flintos
cd flintos
make flash BOARD=board-esp32-devkitc
```

This flashes the three-task demo and opens the serial monitor.
Run `make apps` to list applications or try one of these examples.

```bash
make flash APP=s2-selftest BOARD=board-esp32s2     # Look for S2 PASS on UART0
make flash APP=hello    BOARD=board-esp32-devkitc   # One task
make flash APP=imu      BOARD=board-m5-atom-matrix  # Motion sensor
make flash APP=smp      BOARD=board-m5-atom-matrix  # Second core
make flash APP=stickprobe BOARD=board-m5-stickc   # Original StickC display and buttons
make flash APP=feedback BOARD=board-m5-core2        # Three buzzes, then blink
make flash APP=speaker BOARD=board-m5-core2         # Two tones, tap power to replay
make flash APP=battery BOARD=board-m5-core2         # Report Core2 battery and button events
make flash APP=rtc BOARD=board-m5-core2             # Read the Core2 clock
make flash APP=sdprobe BOARD=board-m5-core2         # Compare microSD reads (read-only by default)
```

Logging defaults to `DEBUG=debug-level-1`. Use `DEBUG=debug-level-0` to compile it out.

The [Core2 test guide](https://flintos.dev/hardware/board-m5-core2/) covers UART DMA,
CAN and dual-core scheduling. Leave GPIO26 free for CAN loopback. A transceiver
and peer are still needed to verify traffic on a physical bus.

The [Core2 microSD probe](doc/core2-sd.md) passed raw block reads and writes.
A separate read-only test recovered after card removal and reinsertion without a reset.
Use a disposable card for the optional write test.

### Core2 radio tests

[Wi-Fi reliability tests](doc/wifi-reliability.md) cover automatic reconnect,
lease renewal, dropped packets and repeated HTTP and HTTPS on Core2 and S2-WROVER.

Run `make blobs` once to fetch the pinned Espressif libraries. Replace `COM3`
with your board’s serial port. Each command flashes a separate test.

| Test | Command |
|---|---|
| HTTP | `make flash APP=wificonnect BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=blobs` |
| HTTPS | `make flash APP=wificonnect BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=https` |
| Bluetooth LE | `make test-target APP=bleprobe BOARD=board-m5-core2 PORT=COM3` |

- **Wi-Fi** uses `FLINT_WIFI_SSID` and `FLINT_WIFI_PASS` from the environment or
  the git-ignored `.env` file in the repository root. The build embeds these
  credentials in the firmware. Keep the resulting image private. The station
  probe keeps network settings in RAM. Flashing it does not erase settings
  saved by older firmware.
- **Bluetooth LE** requires a BLE adapter on the host and the Python
  [Bleak](https://pypi.org/project/bleak/) package. The test connects automatically
  and checks that the value it reads matches the byte it wrote.

## Writing a task

A whole application, `apps/examples/hello/src/main.rs`:

```rust
#![no_std]
#![no_main]

use api::prelude::*;

kernel::flint_app!(main, abi = 2);

fn main() {
    // runs once, after the kernel is up but before interrupts unmask
    Task::new("hello", hello).spawn().expect("spawn");
}

fn hello() {
    let mut n = 0u32;
    loop {
        n += 1;
        log_info!("n={n}");
        sleep_ms(1000);
    }
}
```

`Task::new(name, entry)` needs only those two; `.priority(..)`, `.stack(..)` and
`.on_core(..)` are optional builder steps before `.spawn()`, which returns `None`
if the task pool is full.

Priorities are banded — `Critical`, `Normal`, `Background`, each 0–15 — so you
slot a task in without renumbering. Queues (`api::queue`) are typed and bounded,
with an ISR-safe `send_isr()`; mutexes (`api::mutex`) carry priority inheritance.
Full tutorial: [Tutorial: Hello World][tutorial].

---

## Design limits

FlintOS targets 32-bit microcontrollers. It has no POSIX layer, filesystem
or general-purpose userspace isolation. The [architecture guide][arch] explains
how CI keeps device drivers separate from peripheral registers.

## Project layout

```
apps/examples/       applications — the binaries you flash; read in order
apps/tests/          on-target verification apps — PASS/FAIL, one issue each
hal/                 traits + types every layer depends on (depends on nothing)
api/                 the API your application code uses
arch/<core>/         CPU — boot, vectors, context switch, tick (xtensa, armv6m)
soc/<chip>/          chip — address map, pin mux, IRQ crossbar (esp32, rp2040)
kernel/              scheduler, IPC, timers, IRQ routing, debug — a library
board/               PCB — which pin is wired to what
drivers/physical/    Layer 1 — one peripheral's registers each, grouped by chip
drivers/bus/         Layer 2 — transport abstractions
drivers/logical/     Layer 3 — one part number each, MCU-agnostic
lib/                 portable libraries — no registers, no part numbers
tools/               build helpers, size report, layer/name checks
site/                docs site (Astro/Starlight), published to flintos.dev
doc/                 design notes, plans, and the migrated wiki source
```

arch / SoC / board are three tiers because the core, the chip and the circuit
board vary independently. `lib/` is not `drivers/`: a driver knows a part number
and drives a pin, a lib touches no hardware at all. Details in
[Architecture][arch].

## Development

```bash
make               # list every target, with what it does
make test-host     # host unit tests and API examples
make lint          # clippy, warnings denied
make check-layers  # three-layer boundary enforcement
make check-all     # check Xtensa and Arm targets
```

Before every commit: `make test-host && make lint && make check-layers && make check-all`.
See [CONTRIBUTING.md](CONTRIBUTING.md) — commits need a DCO sign-off
(`git commit -s`).

## License

[Apache-2.0](LICENSE). Patent grant included — see section 3.

[wiki]: https://flintos.dev
[apidocs]: https://flintos.dev/api/
[issues]: https://github.com/cooljackal/flintos/issues
[boards]: https://flintos.dev/users/supported-boards/
[quickstart]: https://flintos.dev/users/quickstart/
[tutorial]: https://flintos.dev/tutorials/hello-world/
[arch]: https://flintos.dev/developers/architecture/
[add-board]: https://flintos.dev/developers/adding-a-board/
