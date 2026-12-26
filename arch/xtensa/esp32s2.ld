/* SPDX-License-Identifier: Apache-2.0 */
/* ESP-IDF esp32s2 memory.ld.in reserves up to 32 KiB for caches.
 * The next 16 KiB of IRAM aliases 0x3ffb8000..0x3ffbc000.
 * Stop before the second-stage loader at 0x3ffe0000. */
ENTRY(_start)
EXTERN(esp_app_desc)
MEMORY
{
  vectors_seg (RX) : ORIGIN = 0x40028000, LENGTH = 0x400
  iram_seg (RX) : ORIGIN = 0x40028400, LENGTH = 0x3c00
  drom_seg (R) : ORIGIN = 0x3f000020, LENGTH = 0x3effe0
  irom_seg (RX) : ORIGIN = 0x40080020, LENGTH = 0x77ffe0
  dram_seg (RW) : ORIGIN = 0x3ffbc000, LENGTH = 0x11000
  task_stacks (RW) : ORIGIN = 0x3ffcd000, LENGTH = 0xf000
  panic_region (RW) : ORIGIN = 0x3ffdc000, LENGTH = 0x1000
  dma_pool (RW) : ORIGIN = 0x3ffdd000, LENGTH = 0x3000
}
SECTIONS
{
  /* ── DROM (flash rodata) ───────────────────────────────────────── */
  /* The app descriptor MUST be the first content of the first (lowest-address)
   * segment so it lands at image offset 0x20 where the bootloader checks it. */
  .rodata_appdesc : ALIGN(16)
  {
    KEEP(*(.rodata_appdesc))
  } > drom_seg

  .rodata : ALIGN(4)
  {
    *(.rodata .rodata.*)
    *(.srodata .srodata.*)
  } > drom_seg

  /* ── Exception vectors (IRAM @ VECBASE) ────────────────────────── */
  .vectors : ALIGN(1024)
  {
    _vector_table_start = ABSOLUTE(.);
    KEEP(*(.vectors))
    KEEP(*(.vectors.*))
    _vector_table_end = ABSOLUTE(.);
  } > vectors_seg

  /* ── Boot + asm hot path (IRAM) ────────────────────────────────── */
  /* Startup runs before we rely on anything, and the context/trap asm must be
   * resident regardless of flash-cache state. */
  .iram.text : ALIGN(4)
  {
    KEEP(*(.literal.startup .text.startup))
    *(.iram .iram.* .iram1 .iram1.*)

  } > iram_seg

  /* ── Code (flash IROM, XIP) ────────────────────────────────────── */
  .text : ALIGN(4)
  {
    _stext = ABSOLUTE(.);
    *(.literal .text .literal.* .text.*)
    _etext = ABSOLUTE(.);
  } > irom_seg

  /* ── Data (DRAM, loaded from flash by the bootloader) ──────────── */
  .data : ALIGN(4)
  {
    _sdata = ABSOLUTE(.);
    *(.data .data.*)
    *(.sdata .sdata.*)
    _edata = ABSOLUTE(.);
  } > dram_seg

  /* ── BSS (DRAM, zeroed by startup.S) ───────────────────────────── */
  .bss (NOLOAD) : ALIGN(4)
  {
    _sbss = ABSOLUTE(.);
    *(.bss .bss.*)
    *(.sbss .sbss.*)
    *(COMMON)
    _ebss = ABSOLUTE(.);

    . = ALIGN(16);
    _kernel_stack_start = ABSOLUTE(.);
    . += 0x2000;                      /* 8K boot/idle stack */
    _kernel_stack_end = ABSOLUTE(.);
  } > dram_seg

  /* ── Per-task stack pool ───────────────────────────────────────── */
  .task_stacks (NOLOAD) : ALIGN(16)
  {
    _task_stack_start = ABSOLUTE(.);
    . += LENGTH(task_stacks);
    _task_stack_end = ABSOLUTE(.);
  } > task_stacks

  /* ── Panic snapshot region ─────────────────────────────────────── */
  .panic (NOLOAD) : ALIGN(8)
  {
    _panic_region_start = ABSOLUTE(.);
    *(.panic_snapshot)
    _panic_region_end = ABSOLUTE(.);
  } > panic_region

  /* ── DMA buffer pool ───────────────────────────────────────────── */
  .dma_pool (NOLOAD) : ALIGN(4)
  {
    _dma_pool_start = ABSOLUTE(.);
    *(.dma_buffer)
    /* Claim the whole region, not just whatever landed in `.dma_buffer`.
     *
     * Nothing in the tree emits that section -- the pool is handed out at
     * runtime by `kernel::dma_broker`, not declared by a static -- so without
     * this the section was empty, start and end were the same address, and
     * every allocation failed with PoolExhausted. On the target only: the
     * broker's host tests state a pool size rather than deriving one from
     * these symbols, so they passed throughout. */
    . = ORIGIN(dma_pool) + LENGTH(dma_pool);
    _dma_pool_end = ABSOLUTE(.);
  } > dma_pool
}

ASSERT(ORIGIN(dma_pool) + LENGTH(dma_pool) <= 0x3ffe0000, "S2 loader overlap")

/* ESP-IDF components/esp_rom/esp32s2/ld/esp32s2.rom.ld */
PROVIDE(Cache_Suspend_ICache = 0x40018ca4);
PROVIDE(Cache_Resume_ICache = 0x40018cdc);
PROVIDE(SPIEraseSector = 0x4001716c);
PROVIDE(SPIRead = 0x4001728c);
PROVIDE(SPIWrite = 0x400171cc);

/* S2 Wi-Fi ROM entry points (esp32s2.rom.ld). */
PROVIDE(ets_update_cpu_frequency = 0x4000d8a4);
PROVIDE(ets_delay_us = 0x4000d888);
PROVIDE(g_phyFuns = 0x3ffffd90);
PROVIDE(phy_get_romfuncs = 0x4000a88c);
PROVIDE(rom_phy_disable_low_rate = 0x4000a2b8);
PROVIDE(rom_phy_enable_low_rate = 0x4000a280);
PROVIDE(rom_read_hw_noisefloor = 0x40009c38);
PROVIDE(roundup2 = 0x4001bcd0);
