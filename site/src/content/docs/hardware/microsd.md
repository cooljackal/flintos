---
title: microSD over SPI
description: Check raw sectors and test read-only card removal on the M5Stack Core2. Prepare a Raspberry Pi Pico socket for hardware testing.
---

<!-- SPDX-License-Identifier: Apache-2.0 -->

The `sdprobe` app works with raw 512-byte sectors over SPI. It checks
each sector's CRC. It does not mount a filesystem.

| Board | Verified | Still pending |
|---|---|---|
| [M5Stack Core2](/hardware/board-m5-core2/) | Reads, writes, restoration and recovery after physical removal | Concurrent LCD access |
| Raspberry Pi Pico | Firmware builds and host tests | All physical socket tests |

## Read-only removal test

Use the removal image below. It contains no card writes. Replace `COM3`
with your port and monitor the console at 115200 baud.

```sh
make flash APP=sdprobe BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=removal-test
```

1. Insert the card. Wait for `SD READ PASS` and `SD REMOVE NOW`. The probe
   compares a four-sector read with individual reads of sectors 0–3.
2. Remove the card. Wait for `REINSERT NOW` so the probe can verify that
   initialization fails with the slot empty.
3. Reinsert the same card without resetting. Look for `SD RECOVERY PASS`.
   The capacity and three more reads must match the baseline.

### Core2 results

The Core2 completed 1,320 four-sector reads before removal. The read
command timed out, the next read returned `NotReady`, and initialization
timed out while the slot was empty. After reinsertion the card again
reported 61,952,000 sectors. All three 2,048-byte reads matched exactly.

## Pico fixture

The original Raspberry Pi Pico needs a separate 3.3 V microSD socket.
Reserve SPI0 for the probe and connect a common ground. Keep card select
pulled high at reset.

| Socket signal | Pico GPIO | Adapter A |
|---|---|---|
| MISO / DAT0 | GP16 | B5 |
| CS / DAT3 | GP17 | B3 |
| SCK | GP18 | B4 |
| MOSI / CMD | GP19 | B2 |

```sh
make build APP=sdprobe BOARD=board-raspberry-pi-pico EXTRA_FEATURES=removal-test
```

The build produces `target/thumbv6m-none-eabi/debug/sdprobe.uf2`.
Use UART0 on GP0 and GP1 at 115200 baud. Follow the
[Pico fixture procedure](https://github.com/cooljackal/flintos/blob/main/doc/pico-sd.md)
to check the card capacity, reads and recovery. Physical results are
pending under [#192](https://github.com/cooljackal/flintos/issues/192).

## Optional write test

The default probe reads only unless you explicitly confirm writes at
the console. **Use a disposable card and leave it inserted throughout
the write test.** Sectors 0–3 can contain partition or filesystem data.
An interruption can prevent restoration.

The [Core2 write test](https://github.com/cooljackal/flintos/blob/main/doc/core2-sd.md)
verified 512, 1,024 and 2,048 bytes, checked the untouched sectors and
restored the original four sectors.
