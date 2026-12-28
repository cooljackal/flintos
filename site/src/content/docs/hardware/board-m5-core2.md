---
title: M5Stack Core2
description: Run UART DMA, CAN and dual-core checks on the classic ESP32 Core2 and see which tests need external hardware.
---

<!-- SPDX-License-Identifier: Apache-2.0 -->

Use `BOARD=board-m5-core2` for the [classic ESP32](/hardware/soc-esp32/)
Core2. Follow the [setup guide](/users/quickstart/) and replace `COM3` with
your serial port. Each command flashes a separate image.

## UART DMA

No jumper is needed. UART0 prints the log while UART2 loops back internally
at 1 Mbaud. The UHCI0 controller moves the bytes and the driver polls for
completion.

```sh
make flash APP=uartdma BOARD=board-m5-core2 PORT=COM3
```

Look for `PASS UART DMA 32 rounds`. Each round checks 4, 128 and 1024
bytes, deliberately receives only four of eight expected bytes, then
verifies a 256-byte transfer after the timeout. Sustained throughput with
an external UART peer remains unmeasured.

## CAN loopback

**Disconnect anything on GPIO26 before running this test.** The probe
drives the expansion pin and reads it back. It needs no jumper. Without
the opt-in feature the probe skips the test.

```sh
make flash APP=twaiprobe BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=core2-loopback
```

| Check at 125 kbit/s | Core2 result |
|---|---|
| Standard and extended identifiers | Empty and eight-byte frames matched |
| Acceptance filters | Rejected a different ID and accepted the next matching frame |
| Normal mode without a peer | Reported failure after one attempt |
| Listen-only mode | Refused transmission |

Look for three frame checks followed by `PASS CAN single attempt without ACK and listen only`.
The host tests simulate bus-off status. A [CAN fixture](https://github.com/cooljackal/flintos/issues/27)
with a transceiver, termination and another node is needed to verify
acknowledged traffic, arbitration and actual bus-off reporting.

## Dual-core scheduling and isolation

```sh
make flash APP=smp BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=protection-audit
```

Across three boots, both cores sampled protection settings while trusted
tasks ran. Each boot passed 16 UART DMA transfers and six scheduler rounds
with zero lost clock updates. Look for `trusted DMA 16 x 256 PASS` and
`lost 0` in the final round. All tasks remain trusted. See the
[LX6 isolation limits](/hardware/arch-xtensa-lx6/#task-isolation).

## Storage and radios

- The [read-only microSD removal test](/hardware/microsd/#read-only-removal-test)
  verified recovery without a reset. Only the separate, opt-in write test
  overwrites sectors 0–3.
- [SDIO peripheral mode](https://github.com/cooljackal/flintos/issues/37)
  needs a separate host and a board with free SDIO pins. GPIO15 and GPIO2
  already serve the display and speaker, even before adding the extra
  four-bit bus lines.
- Run Wi-Fi and Bluetooth LE in separate images. The
  [radio test instructions](https://github.com/cooljackal/flintos#core2-radio-tests)
  cover network requests and the Bluetooth read/write check.
