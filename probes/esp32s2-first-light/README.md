<!-- SPDX-License-Identifier: Apache-2.0 -->

# ESP32-S2 LX7 RAM probe

This standalone Rust probe checks ROM entry, the CPU cycle counter and UART0
without writing flash. Reset the board to return to its installed firmware.
It uses the ROM stack and UART configuration. It does not boot the kernel,
install vectors or calibrate the CPU clock.

Run from this directory with the Espressif Rust toolchain and esptool 5.
Replace COM4 with the UART bridge port.

```sh
cargo +esp rustc --release --target xtensa-esp32s2-none-elf -Z build-std=core,compiler_builtins -- -C linker=xtensa-esp32s2-elf-gcc -C link-arg=-nostdlib -C link-arg=-Tram.ld
python -m esptool --chip esp32s2 elf2image -o target/probe.bin target/xtensa-esp32s2-none-elf/release/s2-probe
python -m esptool --chip esp32s2 -p COM4 --no-stub --after no-reset load-ram target/probe.bin
```

Open UART0 at 115200 8N1 with DTR and RTS deasserted before opening the
port. Toggling those lines can reset the board. Expect repeated
`FLINTOS-S2-LX7 CCOUNT advanced` lines, one per 8 million cycles plus
transmit time. A single boot banner does not count as a pass.
