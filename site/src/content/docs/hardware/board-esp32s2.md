---
title: ESP32-S2-WROVER
description: Flash FlintOS on the single-core Xtensa LX7, check peripherals and deep sleep, and test a WPA2 station.
---

Use **`board-esp32s2`** for the ESP32-S2-WROVER. The classic
[ESP32-WROVER](/hardware/board-esp32-wrover/) uses a different processor
and board selection. The S2 runs FlintOS on one Xtensa LX7 core. Its
low-power RISC-V processor runs a separate program during sleep.

## First boot

Install the [Xtensa toolchain](/users/other-targets/#toolchain) and connect
the USB serial bridge. Replace `COM4` with your port throughout this page.
The tested module had revision 0 silicon, 4 MiB flash and a 40 MHz crystal.
FlintOS uses internal memory and leaves PSRAM unused.

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4
```

Look for `S2 PASS` on UART0 at 115200 baud. The default test exercises
scheduling, interrupts, DMA and UART loopback. It leaves the optional pad
tests off. The serial bridge works without a native USB connection.

## Factory data and CPU speed

Run this check over the serial bridge with no jumpers attached.

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=system-test
```

- `soc_esp32s2::efuse::identity()` reads the factory MAC address and chip revision.
  `calibration()` returns ADC reference data when available. The S2-WROVER
  returned V2 data for both ADC units. Voltage accuracy remains unmeasured.
- FlintOS arms brownout reset at boot. The test reads back the settings.
  A reset under reduced supply voltage remains untested.
- The test changes the CPU between 80, 160 and 240 MHz and compares
  scheduler time with a hardware timer. All 42 changes across seven boots passed.

Use `kernel::power::set_cpu_frequency` only from a running task with the
radio idle and no cycle-timed I/O in progress. It requires the 480 MHz PLL
and keeps the peripheral bus at 80 MHz. Check the return value before
assuming the change took effect.

## Peripheral checks

Disconnect external devices from GPIO1–4, GPIO17 and GPIO18 before running
this command. No jumpers are needed.

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=adc-test,analog-loopback,twai-test,i2s-test,rmt-test
```

| Peripheral | What passed on this board |
|---|---|
| ADC1 | Ground and weak pulls on GPIO1 |
| DAC to ADC2 | Increasing raw counts for codes 0–160 on GPIO17 and 128–200 on GPIO18 |
| CAN (TWAI) | Standard frames with 0, 3 and 8 data bytes received on GPIO2 |
| I²S | Two 128-byte transfers matched through GPIO3 with intact buffer guards |
| RMT | GPIO4 captured 40, 120 and 200 µs high pulses and 80 and 60 µs gaps. A 63-pair transmission also completed |

GPIO18 gave inconsistent readings at low codes. Analog accuracy, a physical
CAN bus, an external audio codec and continuous RMT streaming remain
unverified. I²C and SPI checks use simulated signals or loopback. Native USB
enumeration and CDC echo still need a separate test.

## Deep sleep and wake

Run one program at a time. The main processor reboots during each test.
Keep the serial monitor open through the second boot and look for `S2 PASS`.

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=ulp-test
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=ulp-riscv-test
```

| Low-power processor | Wake flag | Retained count |
|---|---|---|
| ULP finite state machine | `0x200` | 3 |
| ULP RISC-V | `0x800` | 3 |

Each program increments a counter in RTC slow memory, then wakes the main
CPU after three launches during deep sleep. The test checks the reset cause,
wake flag and retained count. A backup timer wake fails the test. Sleep
current was not measured.

## Wi-Fi station

Use a 2.4 GHz WPA2-Personal network. Set `FLINT_WIFI_SSID` and
`FLINT_WIFI_PASS` in your shell or in the ignored `.env` file at the
repository root. The build embeds both values in the firmware. Keep the
image private and flash the default self-test when finished.

```sh
make blobs
make flash APP=wifiscan BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=blobs
make flash APP=wificonnect BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=blobs
make flash APP=wificonnect BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=https
```

Each flash command loads a separate image. Exit the serial monitor between runs.
Scanning needs no credentials. The station uses RAM for settings and
recalibrates the radio at boot. The Wi-Fi images use a 160 MHz CPU clock
with the peripheral bus at 80 MHz.

On the S2-WROVER, smoltcp obtained a DHCP lease, resolved `example.com`
and opened TCP connections. HTTP and HTTPS both returned `200 OK`.
The HTTPS command selects a release build because the debug build lost
the connection during TLS. The embedded-tls probe authenticates that host
using a pinned public key. It has no general certificate trust store.

The ESP32-S2 has no Bluetooth radio. See the
[hardware test record](https://github.com/cooljackal/flintos/blob/main/doc/esp32s2-acceptance.md)
for raw measurements and additional test options.
