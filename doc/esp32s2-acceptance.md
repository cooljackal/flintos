<!-- SPDX-License-Identifier: Apache-2.0 -->

# ESP32-S2 hardware checks

The test board was an ESP32-S2-WROVER, revision 0 silicon, 4 MiB flash,
40 MHz crystal, UART0 at 115200 through a CP210x. The default self-test ran at 80 MHz. PSRAM is unused. The generic board assigns no external bus pins.

```sh
make build APP=s2-selftest BOARD=board-esp32s2
make flash APP=s2-selftest BOARD=board-esp32s2
```

The legacy `APP=demo EXTRA_FEATURES=self-test` build selects `s2-selftest`
on this board. Run `make check-features BOARD=board-esp32s2` to lint the
optional checks without flashing. `make check-all` always checks all targets.

Run `make test-target BOARD=board-esp32s2 PORT=COM4` to build, flash and check
the default test automatically. Substitute your serial port. For manual runs,
look for `S2 PASS` over UART0. Add one `EXTRA_FEATURES` value to both
commands for the optional checks. Only run pad tests with the indicated
pins free. A panic or watchdog test intentionally resets the board.

| Feature | What passed on the S2 | Limits and setup |
|---|---|---|
| Default | Nested distinct critical-section cells, priority boost and restoration, task deletion and mutex release, preempted recursion, stack usage, 1,000 ordered timer interrupts, counters, DMA copies and reversed completions simulated via timer interrupt, UART1 loopback and two independently cleared receive overruns, PWM, RNG activity | Changing samples do not establish entropy quality |
| `system-test` | Read factory data, checked brownout settings and switched CPU speed | [System checks](#system-checks) use no external pins |
| `race-test` | 10,000 events at 1,050 µs, with retry after a 1 ms receive timeout | Timeout counts vary with tick phase |
| `serial-test` | UART0 RX, GPIO readback, PWM edges, SPI2 pad loopback, I²C0 missing device and two-byte read with simulated ACK/data | Send `S2RX` immediately on `SEND NOW` from a serial script. TX (43) temporarily carries binary signals. BOOT (0) is open-drain SCL. Leave BOOT released. External bus devices remain untested |
| `adc-test` | ADC1 internal ground and weak pull-down/up/down | Leave GPIO1 open. Raw 13-bit counts only |
| `analog-loopback` | Read both DAC outputs through ADC2 | Leave GPIO17 and GPIO18 open. See [tested ranges](#loopback-tests) |
| `twai-test` | CAN controller received its own standard frames with 0, 3 and 8 data bytes | Leave GPIO2 open. No external bus or transceiver |
| `i2s-test` | Two 128-byte stereo patterns matched exactly with both buffer guards intact | Leave GPIO3 open. Internal clocks, no external codec |
| `rmt-test` | Captured high times of 40, 120 and 200 µs and low gaps of 80 and 60 µs. Completed a 63-pair transmission | Leave GPIO4 open. One-shot mode only |
| `ulp-test` | FSM counter and deep sleep wake | Reboots once |
| `ulp-riscv-test` | RV32 counter and deep sleep wake | Reboots once. Takes precedence if both ULP features are selected |
| `occupied-nvs-test` | Refused an append to existing non-FlintOS settings through a read-only adapter | Requires an occupied default partition with no valid FlintOS entries. Writes and erases trap before reaching flash |
| `flash-test` | Page crossing, erase, key/value storage across reset | Back up flash first. Requires the default partition layout and a blank final NVS sector at `0xe000`. Leaves a marker for the next boot |
| `panic-test` | Retained panic record after watchdog recovery | Reflash the default image to exit the reset loop |
| `usb-test` | Disconnected endpoint configuration, stall and clear, 32 cancellation cycles with both TX FIFOs reclaimed, RX arming and serial service startup | Native USB D−/D+ on GPIO19/20. Host enumeration and CDC echo remain unverified. UART0 stays on the bridge |

The default test sends synthetic PMS5003 and TFmini-S packets through UART1
at 115200 baud. It checks split reads and recovery after a bad checksum.
It also decodes a fixed MAX31855 sample. No physical sensors are connected.
The PMS5003 normally uses 9600 baud.

The standalone `uartecho` example uses UART1 internal loopback. Both `pwm`
and `spitxrx` drive GPIO1. Leave that pad unconnected before flashing either
example. PWM uses ten-bit resolution and SPI2 keeps its clock internal.

## System checks

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=system-test
```

| Check | Measured on the S2-WROVER | Limits |
|---|---|---|
| Factory data | MAC address and revision matched espflash. Both ADC units returned V2 startup and high reference values at all four attenuations. | Read-only. Host tests cover the V1 layout. Voltage accuracy was not measured. |
| Brownout | The hardware reset configuration read back as armed after boot. | The boot threshold was preserved. Supply voltage was not lowered. |
| CPU frequency | Seven boots completed six changes each across 80, 160 and 240 MHz. Cycle counts matched each selected rate. Scheduler time stayed within 1.5 ms of the independent timer over each 50 ms sleep. | The peripheral bus stayed at 80 MHz. The radio was idle. |

## Loopback tests

Leave GPIO1, GPIO2, GPIO3, GPIO4, GPIO17 and GPIO18 unconnected. No jumpers are
needed. Replace COM4 with the S2 serial port and look for `S2 PASS`.

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=adc-test,analog-loopback,twai-test,i2s-test,rmt-test
```

| Pad | DAC codes | Raw ADC2 counts from one run |
|---|---|---|
| GPIO17 | 0, 40, 80, 120, 160, 0 | 236, 1713, 3256, 4769, 6233, 236 |
| GPIO18 | 128, 146, 164, 182, 200, 128 | 5277, 5729, 6429, 7148, 7797, 5281 |

Each upward step must increase by more than 300 counts without saturation.
The final reading must return to within 399 counts of the first. GPIO18
read high at low codes and did not rise consistently on this board. The
cause is unknown. This check does not establish voltage accuracy.

## Watchdog

For watchdog checks, build and flash `APP=demo` with either
`EXTRA_FEATURES=watchdog-test-kernel` or `EXTRA_FEATURES=watchdog-test-idle`.
The observed reset causes were 7 and 8 respectively. Return to the default
self-test after each intentional reset test.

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
