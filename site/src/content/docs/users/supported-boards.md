---
title: Supported boards
---


A board is one manifest file — the pin map, bus map and IRQ numbers. Pick the
feature that matches your hardware; `BOARD` has no default.

| Board | Arch / SoC | Feature | Status |
|---|---|---|---|
| [ESP32-DevKitC / WROOM-32](/hardware/board-esp32-devkitc/) | Xtensa LX6 / ESP32 | `board-esp32-devkitc` | 🟢 verified — the reference board |
| [M5Stack Atom Matrix](/hardware/board-m5stack-atom/) | Xtensa LX6 / ESP32-PICO | `board-m5-atom-matrix` | 🟢 verified — LED panel, IMU, ADC |
| [M5Stack Atom Lite](/hardware/board-m5stack-atom/) | Xtensa LX6 / ESP32-PICO | `board-m5-atom-lite` | 🟢 verified — one LED |
| [ESP32-S2-WROVER](/hardware/board-esp32s2/) | Xtensa LX7 / ESP32-S2 | `board-esp32s2` | 🟢 Single core, peripheral loopbacks, ULP wake and Wi-Fi |
| [M5StickC (original)](/hardware/board-m5stickc/) | Xtensa LX6 / ESP32-PICO-D4 | `board-m5-stickc` | 🟢 LCD, controls, sensors, microphone, ULP wake and Wi-Fi. IR emission unverified |
| [M5Stack Core2](/hardware/board-m5-core2/) | Xtensa LX6 / ESP32-D0WDQ6 | `board-m5-core2` | 🟢 verified — power rails, IMU, LCD, touch, flash, [microSD recovery](/hardware/microsd/#core2-results), Wi-Fi and Bluetooth LE |
| Wio RP2040 Mini | ARMv6-M / RP2040 | `board-wio-rp2040-mini` | 🟢 verified — kernel suite, both cores |
| Raspberry Pi Pico | ARMv6-M / RP2040 | `board-raspberry-pi-pico` | 🟢 verified — kernel + peripheral suite over SWD. [microSD socket tests pending](/hardware/microsd/#pico-fixture) |
| [ESP32-WROVER](/hardware/board-esp32-wrover/) | Xtensa LX6 / ESP32 | `board-esp32-wrover` | 🟡 manifest written, never flashed |

🟢 checked on real silicon · 🟡 should work, nobody has flashed it

```bash
make flash BOARD=board-esp32-devkitc
```

Enabling two boards is a compile error, not a warning — a wrong pin map looks
like broken hardware, so the build refuses to guess.

## What "verified" covers

- **Xtensa LX6** boards cover dual-core scheduling, flash and board peripherals.
- **Xtensa LX7** runs on a single application core on the S2. See the
  [S2 tests and limits](/hardware/board-esp32s2/) for optional checks.
- **RP2040 boards** — the ARMv6-M kernel suite (boot, preemption, context switch,
  critical sections, queues, faults, both cores) **and** the peripheral drivers:
  GPIO, UART, SPI, I²C, ADC and conditioned entropy, DMA, PIO, flash KV, native
  USB CDC, per-core MPU task isolation, and the measured CPU clock — each with an
  on-target acceptance test driven over SWD (`make test-arm-*`), including PWM
  frequency and duty measured through a physical GP2→GP3 loopback.

RP2040 boards flash over USB with no debug probe — `make flash` enters BOOTSEL
automatically (a 1200bps touch) when the board already runs FlintOS with USB
enabled, or you hold **BOOTSEL** for the first flash.

The classic ESP32-WROVER still needs a hardware run. Its board feature
differs from the verified ESP32-S2-WROVER above.

## Adding your board

One manifest under `board/src/`, plus a feature line in a few `Cargo.toml`
files. See [Adding a Board](/developers/adding-a-board/). The per-chip pin and register
detail you'll need lives in [ESP32](/hardware/soc-esp32/) and [Xtensa LX6](/hardware/arch-xtensa-lx6/).
