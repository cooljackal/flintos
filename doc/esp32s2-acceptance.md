<!-- SPDX-License-Identifier: Apache-2.0 -->

# ESP32-S2 hardware checks

The test board was an ESP32-S2-WROVER, revision 0 silicon, 4 MiB flash,
40 MHz crystal, UART0 at 115200 through a CP210x. The measured CPU clock
was 80 MHz. PSRAM is unused. The generic board assigns no external bus pins.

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
| `race-test` | 10,000 events at 1,050 µs, with retry after a 1 ms receive timeout | Timeout counts vary with tick phase |
| `serial-test` | UART0 RX, GPIO readback, PWM edges, SPI2 pad loopback, I²C0 missing device and two-byte read with simulated ACK/data | Send `S2RX` immediately on `SEND NOW` from a serial script. TX (43) temporarily carries binary signals. BOOT (0) is open-drain SCL. Leave BOOT released. External bus devices remain untested |
| `adc-test` | ADC1 internal ground and weak pull-down/up/down | Leave GPIO1 open. Raw 13-bit counts only |
| `analog-loopback` | Read both DAC outputs through ADC2 | Leave GPIO17 and GPIO18 open. See [tested ranges](#loopback-tests) |
| `twai-test` | CAN controller received its own standard frames with 0, 3 and 8 data bytes | Leave GPIO2 open. No external bus or transceiver |
| `i2s-test` | Two 128-byte stereo patterns matched exactly with both buffer guards intact | Leave GPIO3 open. Internal clocks, no external codec |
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

## Loopback tests

Leave GPIO1, GPIO2, GPIO3, GPIO17 and GPIO18 unconnected. No jumpers are
needed. Replace COM4 with the S2 serial port and look for `S2 PASS`.

```sh
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=adc-test,analog-loopback,twai-test,i2s-test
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
