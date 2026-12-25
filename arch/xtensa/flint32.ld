/* SPDX-License-Identifier: Apache-2.0 */

/*
 * ESP32 (PICO-D4 / WROVER) Linker Script for FlintOS — flash-XIP layout.
 *
 * The ESP-IDF 2nd-stage bootloader requires flash-mapped code/rodata segments
 * (IROM/DROM) — a pure-IRAM image makes it abort() in set_cache_and_start_app.
 * So: code runs from flash via the XIP cache (IROM @ 0x400D0020), rodata from
 * DROM (@ 0x3F400020); only the exception vectors and the boot/asm hot path live
 * in internal IRAM; data/bss/stacks live in internal DRAM.
 *
 * The 0x20 offset on the flash segments leaves room for the image header so the
 * 64 KB-aligned cache page maps cleanly (standard ESP32 convention).
 */

ENTRY(_start)

/* The chip's ROM routines, by address. Every entry is a PROVIDE, so this can
 * only fill in symbols nothing else defines -- it cannot displace anything
 * here. Espressif's radio blobs call four of them; see esp32.rom.ld.
 *
 * Found via a -L search path that `build::link()` adds, because the script
 * being read is the generated copy in OUT_DIR rather than this file. */
INCLUDE esp32.rom.ld

/* Force the ESP-IDF app descriptor into the image past --gc-sections. */
EXTERN(esp_app_desc)

MEMORY
{
  /* Internal IRAM: exception vectors must sit at VECBASE. */
  vectors_seg (RX) : ORIGIN = 0x40080000, LENGTH = 0x400      /* 1K vectors */
  iram_seg    (RX) : ORIGIN = 0x40080400, LENGTH = 0x1FC00    /* boot + asm hot path */

  /* Flash, cached (XIP). */
  drom_seg    (R)  : ORIGIN = 0x3F400020, LENGTH = 0x3FFFE0   /* rodata in flash, 4M window */
  /* The IROM cache window is 0x400D0000-0x40400000, not 4M. Code placed past
   * 0x40400000 is not mapped by the MMU and faults on fetch. */
  irom_seg    (RX) : ORIGIN = 0x400D0020, LENGTH = 0x32FFE0   /* code in flash */

  /* ── Internal DRAM ───────────────────────────────────────────────────────
   *
   * Everything statically placed must fit below 0x3FFDC200. That bound is not
   * arbitrary: the ROM keeps its own data and stack in the SRAM1 region above
   * it during boot, which is why Espressif's own template caps static DRAM at
   * exactly 0x3FFB0000 + 0x2C200. Memory above the bound is reclaimable as
   * heap once the ROM is finished, but is not safe for compile-time placement.
   *
   * The previous map ran task_stacks to 0x3FFF0000 and put panic_region and
   * dma_pool above that, i.e. squarely in the ROM's working memory.
   *
   * Actual static usage is small -- .data 5,328 B and .bss 8,752 B -- so the
   * whole layout fits in the safe window with room to spare:
   *
   *   0x3FFB0000  dram_seg      64K   .data + .bss + kernel/boot stack
   *   0x3FFC0000  task_stacks   96K   per-task stacks
   *   0x3FFD8000  panic_region   4K   postmortem snapshot
   *   0x3FFD9000  dma_pool      12K   DMA-safe buffers (#140: was 8K)
   *   0x3FFDC000  (0.5K spare up to the 0x3FFDC200 bound)
   *
   * That is the map for a build with no Bluetooth, which is every build today
   * and every Wi-Fi-only build — Wi-Fi costs no static DRAM. A `radio-ble` or
   * `radio-bt-classic` build instead reserves the bottom 56K for the
   * controller and shifts the rest up:
   *
   *   0x3FFB0000  (bt_reserve)  56K   CONFIG_BTDM_RESERVE_DRAM = 0xdb5c
   *   0x3FFBE000  dram_seg      36K
   *   0x3FFC7000  task_stacks   72K   <- the reservation is paid for here
   *   0x3FFD9000  panic_region   4K
   *   0x3FFDA000  dma_pool       8K
   *   0x3FFDC000  (512B spare up to the bound)
   *
   * Both are generated; the table lives in tools/build/src/map.rs.
   */
  /* The four lines below are REGENERATED at build time by
   * `tools/build::link()` from `tools/build/src/map.rs`. Edit the table there,
   * not here — an edit here is overwritten, and the markers must survive or
   * the build fails with a message saying so.
   *
   * They are written out rather than left as placeholders so this file stays a
   * valid linker script on its own: `make size` parses it, and the values
   * below are exactly what a build without Bluetooth produces.
   *
   * With `radio-bt` the whole map shifts up by 56 KiB to leave the Bluetooth
   * controller the bottom of DRAM, and `task_stacks` shrinks 96K -> 72K to pay
   * for it. See map.rs for why the cost is the same for BLE, BR/EDR and both
   * at once, and why Wi-Fi alone pays nothing.
   *
   * 8-byte aligned so the u64 in PanicSnapshot is legally placed. `dma_pool`
   * must be inside internal DRAM (0x3FFAE000-0x3FFFFFFF) to be reachable by
   * the DMA engines. An earlier version of this comment said SRAM2 only, which
   * is wrong -- esp-idf's SOC_DMA_HIGH is 0x40000000 and its heap hands out
   * SRAM1 for MALLOC_CAP_DMA. The bound that matters for placement here is
   * still 0x3FFDC200, which is the ROM's, not the DMA engines'.
   */
  /* @FLINT-DRAM-MAP-BEGIN */
  dram_seg    (RW) : ORIGIN = 0x3FFB0000, LENGTH = 0x10000    /*  64K .data + .bss + kernel/boot stack */
  task_stacks (RW) : ORIGIN = 0x3FFC0000, LENGTH = 0x18000    /*  96K per-task stacks */
  panic_region(RW) : ORIGIN = 0x3FFD8000, LENGTH = 0x1000     /*   4K survives soft reset */
  dma_pool    (RW) : ORIGIN = 0x3FFD9000, LENGTH = 0x3000     /*  12K DMA-safe buffers */
  /* @FLINT-DRAM-MAP-END */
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

    /* Espressif's radio blobs, whose interrupt paths must not live in flash.
     *
     * An ISR that fires while the instruction cache is disabled -- which it is
     * for the whole of every flash erase and program -- fetches nothing and
     * the core stops. The blobs mark those paths with their own section names
     * rather than `.iram1`, and esp-idf routes them with a linker fragment;
     * this is the same routing, spelled out.
     *
     * Section names confirmed against the archives with objdump rather than
     * copied from the fragment: `.wifi0iram`, `.wifirxiram`, `.wifislpiram`,
     * `.wifiorslpiram` and `.wifislprxiram` across libpp, libnet80211 and
     * libcoexist, and `.phyiram` in libphy. They arrive suffixed (`.wifi0iram.7`)
     * so the globs are deliberate.
     *
     * Costs nothing when the blobs are not linked, and 45.2 KiB when they are
     * -- measured, against 127 KiB of iram_seg with under 1 KiB in use. */
    *(.wifi0iram .wifi0iram.*)
    *(.wifirxiram .wifirxiram.*)
    *(.wifislpiram .wifislpiram.*)
    *(.wifiorslpiram .wifiorslpiram.*)
    *(.wifislprxiram .wifislprxiram.*)
    *(.phyiram .phyiram.*)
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
    PROVIDE(_bss_start = _sbss); /* BT controller checks this boundary. */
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

/* Guard: an empty pool makes every DMA allocation fail, on hardware only, in
 * a way no host test can see. Cheaper to catch at link time. */
ASSERT(_dma_pool_end - _dma_pool_start >= 4096,
       "DMA pool is empty or too small -- see .dma_pool in this script");

/* Guard: data RAM must not overflow into the task stack pool. */
ASSERT(_kernel_stack_end <= ORIGIN(task_stacks),
       "dram_seg overflowed into task_stacks - reduce static data or kernel stack")

/* Nothing statically placed may cross 0x3FFDC200: above it is the ROM's own
 * data and stack during boot. Enabling `radio-bt` moves every region up by
 * 56 KiB, so this is the check that turns a map that no longer fits into a
 * link error instead of a board that boots and then behaves strangely. */
ASSERT(ORIGIN(dma_pool) + LENGTH(dma_pool) <= 0x3FFDC200,
       "static DRAM crosses the 0x3FFDC200 ROM bound - see tools/build/src/map.rs")

/* The DMA engines cannot address past the top of internal DRAM. Outside it a
 * transfer fails silently rather than erroring, so this is a link error by
 * choice. The bound is esp-idf's SOC_DMA_HIGH; the tighter 0x3FFDC200 check
 * above is the ROM's and is what actually constrains placement. */
ASSERT(ORIGIN(dma_pool) + LENGTH(dma_pool) <= 0x40000000,
       "dma_pool is outside internal DRAM and unreachable by DMA")
