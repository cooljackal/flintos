<!-- SPDX-License-Identifier: Apache-2.0 -->

# Xtensa task isolation

Keep all Xtensa code trusted. Both targets reject `kernel/task-isolation`
and `kernel/isolation-test` during compilation. Ordinary firmware uses the
shared address space. Stack paint and guard words detect some overwrites
after the fact. They do not enforce access permissions.

The ESP-IDF v4.4 CPU configurations for [ESP32](https://github.com/espressif/esp-idf/blob/v4.4/components/xtensa/esp32/include/xtensa/config/core-isa.h)
and [ESP32-S2](https://github.com/espressif/esp-idf/blob/v4.4/components/xtensa/esp32s2/include/xtensa/config/core-isa.h)
both define `XCHAL_MMU_RINGS` as one. That describes the CPU, so the
separate chip-level protection controllers need individual assessment.

## ESP32 Core2

**Decision for [#190](https://github.com/cooljackal/flintos/issues/190): keep
the build rejection.** The classic ESP32 cannot express the full
[FlintOS grant sizes](rp2040-isolation-acceptance.md) with its SRAM page
tables. A narrower task profile and a new trap path would need separate
validation. No isolated task was launched.

### Measurements

Three boots of a revision 3 Core2 produced these values on **both** pinned
cores. Each task compared its initial sample with 16 more after timed
sleeps. During this interval core 0 also verified 16 internal UART2 DMA
round trips of 256 bytes each. Each boot completed six scheduler rounds
with correct pinning and zero lost DPORT clock updates. The audit moves
the second clock stressor from UART2 to the unused TWAI controller.

| Sample | Value on each CPU |
|---|---|
| Active vector base | 0x40080000 |
| PID interrupt target addresses, levels 1–4 | 0x40000340, 0x40000180, 0x400001c0, 0x40000200 |
| Levels 5, debug and NMI | 0x40000240, 0x40000280, 0x400002c0 |
| Enabled interrupt levels | None |
| Configured PID and NMI delays | 20 and 16 cycles |
| Instruction and data page modes including enable | Both zero |
| SRAM entries granting restricted PIDs, out of 16 per table | Zero in each table |
| UHCI0 peripheral grant bits / DMA access table 0 | 0 / 0xffffffff |

The PID targets use the offsets in [vectors.S](../arch/xtensa/src/asm/vectors.S)
with a base 0x80000 below the live table. Recognition is disabled. The
delay fields are register values, not measured return latencies. The SRAM
tables, peripheral grants and DMA policy are shared across CPUs. Zero
grant bits in disabled tables do not demonstrate a denied access.

### Why a different layout alone is insufficient

See the [ESP32 technical reference](https://documentation.espressif.com/ESP32_Technical_Reference_Manual_en.pdf),
chapter 4 (especially tables 4.3-7 to 4.3-11) and chapter 13.

- **Private memory.** Each upper 128 KiB SRAM window has 16 physical
  page entries with 2, 4 or 8 KiB pages. Each entry grants no restricted
  PID, all restricted PIDs or one of PIDs 2–7. Even with perfectly aligned
  allocations, a 4 KiB stack needs a 512-byte guard and a 256-byte data
  allocation needs an exact end. Rounding exposes ungranted bytes.
  Of the supported stack sizes only 16 KiB with 2 KiB pages fits the
  one-eighth guard. That page mode covers just 32 KiB. The
  [host regression](../soc/esp32/src/lib.rs) checks the actual usable
  intervals for all sizes. PID reuse would require coordinated revocation
  on both CPUs before changing shared physical grants.
- **Entry and return.** Redirecting all seven targets still leaves
  register-window overflow and underflow handlers spilling and filling
  through task registers. The exception prologue also saves state using
  the interrupted stack. Each CPU needs trusted scratch storage before
  those saves, validated window frames and nested level/from-PID handling.
  The return sequence must mask interrupts including NMI, restore nesting
  state and coordinate both delayed transitions with the final return.
  The current exception return provides no such sequence.
- **Code and aliases.** Flash pages are 64 KiB. Mapping one would expose
  more than the 4 KiB user image. A dedicated instruction SRAM image would
  need separate validation of literal loads and execute permissions.
  Every per-CPU cache mapping, SRAM1 instruction/data alias, RTC alias and
  ROM window must remain inaccessible to restricted tasks unless explicitly
  granted. The normal [linker layout](../arch/xtensa/flint32.ld) does not
  establish this boundary.
- **Peripheral access.** Deny restricted PIDs all peripheral controls,
  including DMA engines. DMA authorizations operate on 8 KiB ranges
  independently of process identity. Trusted code must own descriptors
  and validate buffers even when the requesting CPU has limited grants.
  Successful trusted DMA only verifies coexistence with scheduling.

A restricted experiment could use 16 KiB stacks and whole-page data.
It would still need to attribute read, write and execute faults on both
CPUs and verify intact kernel and peer memory under preemption before
advertising isolation.

## ESP32-S2-WROVER

On three boots, the main test task and a separate higher-priority mutex
waiter observed the same DRAM permission word, `0x1e0000ff`. It was unchanged
after the interrupt and DMA tests. The instruction and data SRAM lock bits
were both zero. Each run delivered 1,000 timer events, checked the DMA copies
and guard word, and passed priority inheritance and task deletion.

The [ESP32-S2 technical reference, chapter 14](https://documentation.espressif.com/esp32-s2_technical_reference_manual_en.pdf#page=367)
and [ESP-IDF register definitions](https://github.com/espressif/esp-idf/blob/v4.4/components/soc/esp32s2/include/soc/sensitive_reg.h)
describe CPU bus permissions. Bits 28–25 allow reads and writes on both
sides of the DRAM split. The first four 8 KiB blocks have separate controls.
The [linker script](../arch/xtensa/esp32s2.ld) places kernel data, task stacks
and the DMA pool above those four blocks, within the single split region.

Those permissions apply to the CPU bus regardless of which task issued
the access. Locking freezes the policy, including across task switches.
Leaving it writable does not establish a privileged kernel policy owner.
This facility can support static restrictions but cannot by itself provide
the private stack and data grants required by FlintOS.

## Reproduce

```sh
make check-xtensa-isolation
make flash APP=smp BOARD=board-m5-core2 PORT=COM3 EXTRA_FEATURES=protection-audit
make flash APP=s2-selftest BOARD=board-esp32s2 PORT=COM4 EXTRA_FEATURES=protection-audit
```

Use the actual serial ports. Run each flash command separately. The build
check compiles both probes, then requires a chip-specific rejection for
each unsupported feature. Additional compiler errors fail the check.

Read the two `LX6 core` lines and all six scheduler rounds on the Core2.
On the S2 look for the `LX7` line followed by `S2 PASS`. These probes leave
the permission registers untouched. They exercise trusted tasks only.
Neither firmware attempted an isolated launch or a deliberate protection
fault. See the [RP2040 tests](rp2040-isolation-acceptance.md) for the
implemented isolation contract.
