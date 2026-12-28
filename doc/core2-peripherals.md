<!-- SPDX-License-Identifier: Apache-2.0 -->

# Core2 peripheral checks

## UART DMA (#37)

Build with `make build APP=uartdma BOARD=board-m5-core2`. UART0 remains
the console. UART2 loops back internally at 1 Mbaud, with UHCI0 moving
one aligned block per direction. On a rev 3 Core2, 32 rounds passed with
4, 128 and 1024 bytes, a deliberately incomplete receive (4 of 8 bytes),
then 256 bytes. Each successful transfer checks every byte and the unused
receive buffer. Pulsing the UART FIFO resets between transfers corrupted
the second block. ESP-IDF's ESP32 `uart_ll_rxfifo_rst` also avoids RX reset.

This is polling for DMA completion, without per-byte interrupts. It does
not measure continuous throughput or validate an external serial peer.

## SDIO peripheral (#37, pending)

The microSD socket is wired for a host controller. It cannot play the host
in this test. ESP-IDF's `driver/sdio_slave.c` selects slot 1, whose pins are
fixed in `soc/esp32/include/soc/sdio_slave_pins.h`. Even one-bit operation
requires GPIO14/15/2 for CLK/CMD/D0. The Core2 uses 15 for display control
and 2 for speaker data. Four-bit operation adds GPIO4/12/13, including
card select and speaker clock (see `board/src/m5_core2.rs`). Slot 0 overlaps
boot flash. No pins were remapped for SDIO.

Use a board with slot 1 free and an SDIO host to validate enumeration,
host-to-device and device-to-host data, interrupts and restart after a
short transfer before advertising support.

## CAN (#27)

Only with GPIO26 disconnected, build `make build APP=twaiprobe
BOARD=board-m5-core2 EXTRA_FEATURES=core2-loopback`. The default image
skips the test. The opt-in image drives and samples the same pad at
125 kbit/s. No external transceiver is fitted.

Core2 passed empty and eight-byte frames with standard ID 0x2ab and
extended IDs 0x1fffffff and 0x1234567. Each filter rejected a different
ID between the two accepted frames. Releasing an empty receive buffer at
startup returned stale data on the second accepted frame. The driver now
releases only after reading a pending frame. Normal mode reported failure
without a peer ACK and listen-only mode refused transmission.

Bus-off precedence was checked with simulated status bits. An external
transceiver and a peer are still needed for acknowledged traffic,
arbitration and physical bus-off testing.
