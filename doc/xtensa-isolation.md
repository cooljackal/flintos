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

On three boots of a revision 3 Core2, both pinned tasks recorded the same
values before and after each of 16 sleeps on their respective cores.

| Read-only observation | Core 0 | Core 1 |
|---|---|---|
| Active level-1 vector (VECBASE + 0x340) | 0x40080340 | 0x40080340 |
| PID controller level-1 vector | 0x40000340 | 0x40000340 |
| PID interrupt recognition mask | 0 | 0 |
| Instruction and data SRAM page mode registers, bits 2–0 | 0, 0 | 0, 0 |

Interrupt recognition by the PID controller and both internal SRAM
translation enables were off. The measured vector mismatch is dormant in
this configuration. Each run also completed six rounds of the dual-core
scheduler test with correct pinning and zero lost DPORT updates.

The [ESP32 technical reference, chapters 4 and 13](https://documentation.espressif.com/ESP32_Technical_Reference_Manual_en.pdf)
describes per-core process identifiers (PIDs), shared SRAM permissions and
16 pages each for instruction and data SRAM. PIDs 0 and 1 are elevated.
PIDs 2–7 can have restricted mappings. The controller changes identity on
configured vector fetches and uses a cycle delay for explicit transitions.
The current measurements establish the boot state only.

FlintOS cannot safely enable this by assigning PIDs at scheduling time.

- [Trap entry](../arch/xtensa/src/asm/vectors.S) stores saved state relative
  to the interrupted stack pointer before calling Rust. A protected entry
  path must establish trusted storage before saving privileged state and
  cover register-window spills, nested exceptions and both CPUs.
- Process return must coordinate PID and NMI timing with the actual return
  sequence. An ordinary return from exception does not program those delays.
- The [linker layout](../arch/xtensa/flint32.ld) and common stack allocator
  do not grant private, page-aligned PID mappings. A backend also needs to
  cover flash, aliases, peripherals and DMA, then attribute denied accesses
  to the right task. It must prove read, write and execute denials on both
  CPUs with interrupts running before enabling the feature.

[Espressif's account of its ESP32 prototype](https://developer.espressif.com/blog/introducing-esp-privilege-separation/)
also describes limitations. Feasibility of a different LX6 backend remains
open under [#139](https://github.com/cooljackal/flintos/issues/139).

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
