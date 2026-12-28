<!-- SPDX-License-Identifier: Apache-2.0 -->

# Core2 microSD block test

Use a disposable card. The probe reads sectors 0–3 by default. Write
testing replaces those sectors, which may contain the partition table and
filesystem metadata. A power loss, removal or transfer failure can prevent
restoration. Keep the card inserted until the probe has finished.

```sh
make flash APP=sdprobe BOARD=board-m5-core2 PORT=COM3
```

Replace COM3 with your port. Monitor at 115200 baud. The probe compares a
four-sector read against four separate reads. It retries initialization
after an error. Look for `SD READ PASS`. For read-only testing let the
15-second prompt expire.

To test writes, send the exact ASCII line `WRITE 0-3` terminated by LF
during the prompt. The probe checks the original contents again, writes
patterns of increasing length, reads all four sectors after each write
and checks the untouched suffix. Require all three `SD exact` passes and
`SD RESTORE PASS`. The latter verifies a byte-for-byte readback of the
original four sectors saved in RAM. A reset requires fresh confirmation.

## Read-only removal test (#192)

```sh
make flash APP=sdprobe BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=removal-test
```

This image excludes the write prompt and all write operations. Keep the
card seated until `SD REMOVE NOW`. The probe compares sectors 0–3 every
50 ms against the baseline. Remove the card and wait for `REINSERT NOW`.
The first failed read must invalidate the card, the next must return
`NotReady`, and initialization must fail at least once while the slot is
empty. Reinsert the same card without resetting. Require `SD RECOVERY PASS`
after the original capacity and three full reads match. A transient read
error alone cannot pass this sequence.

## Hardware results

The Core2 on COM3 reported 61,952,000 sectors. Reads passed the CRC checks
and all three write sizes (512, 1,024 and 2,048 bytes) matched exactly.
Restoration passed. The driver requests 400 kHz during initialization
and 4 MHz for data. These are configured rates, not scope measurements.

In the separate read-only removal run, the baseline matched at 61,952,000
sectors. After 1,320 successful four-sector reads, removing the card
caused a CMD17 timeout. The next read returned `NotReady`, and CMD0
timed out with the slot empty. After reinsertion without a reset, the
card reported the original capacity. Three consecutive 2,048-byte reads
of sectors 0–3 passed CRC and matched the baseline byte for byte. The
removal image issued no writes.

The [Core2 pin map](https://docs.m5stack.com/en/core/Core2) assigns the
slot GPIO4 and the LCD GPIO5 for chip select. Both use SPI3 on GPIO23,
GPIO38 and GPIO18. The probe takes exclusive ownership until reset and
deselects the LCD. Transfers use repeated single-sector commands.
This test covers raw SPI blocks only. Native SDMMC, filesystems, concurrent
LCD access and the Pico socket require separate work.
