/* SPDX-License-Identifier: Apache-2.0 */
/* ESP-IDF bootloader/subproject/main/ld/esp32s2/bootloader.ld */
ENTRY(_start)
MEMORY {
  iram (rx) : ORIGIN = 0x4004c000, LENGTH = 0x4000
  dram (rw) : ORIGIN = 0x3ffe6000, LENGTH = 0x4b00
}
SECTIONS {
  .text : { *(.literal .literal.* .text .text.*) } > iram
  .rodata : { *(.rodata .rodata.*) } > dram
  .data : { *(.data .data.*) } > dram
  .bss (NOLOAD) : { *(.bss .bss.*) } > dram
  ASSERT(SIZEOF(.bss) == 0, "ROM loader does not clear BSS")
}
