<!-- SPDX-License-Identifier: Apache-2.0 -->

# Raspberry Pi Pico microSD probe (#192)

Hardware acceptance is pending. The Pico has no onboard card socket.
Use a 3.3 V SPI microSD breakout and a common ground. Reserve the whole
SPI0 expansion port for this test. The board claims GP17 and drives CS
in software. Keep CS pulled high at reset. Do not connect a second SPI
master to the same wires.

| Socket | Pico | Pico physical pin | Pico adapter A |
|---|---|---|---|
| DO / DAT0 | GP16 | 21 | B5 |
| CS / DAT3 | GP17 | 22 | B3 |
| CLK | GP18 | 24 | B4 |
| DI / CMD | GP19 | 25 | B2 |
| GND | GND | 23 | B1 |
| VCC | 3V3 OUT | 36 | Use the Pico supply, B7 is a reference |

The adapter labels are optional. A standalone Pico can use the same
GPIO assignments. Use UART0 on GP0/GP1 at 115200 baud for the console.

## Acceptance

```sh
make build APP=sdprobe BOARD=board-raspberry-pi-pico
make build APP=sdprobe BOARD=board-raspberry-pi-pico EXTRA_FEATURES=removal-test
```

Each build replaces `target/thumbv6m-none-eabi/debug/sdprobe.uf2`. Flash
the intended image before building another. The driver requests 400 kHz
for initialization and a maximum of 4 MHz for data. Check actual signals
and pull-ups on the socket before diagnosing transfer failures.

1. Record the card model and capacity. With the default build, let the
   prompt expire. Compare the reported sector count with the known card
   and require `SD READ PASS` for CRC-checked single and four-sector reads.
2. Run the [read-only removal procedure](core2-sd.md#read-only-removal-test-192)
   on the Pico image. Record the failed read, unsuccessful initialization
   while absent and exact recovery after reinsertion.
3. Only with explicit approval for a disposable card's sectors 0–3, run
   the default image and follow the [write procedure](core2-sd.md).
   Require the three exact comparisons, unchanged suffixes and restoration.
   Never remove the card during the write test.

Host tests check the SPI0 pin assignment and simulate removal during a
multi-sector read. Neither proves a physical socket, card or recovery.
