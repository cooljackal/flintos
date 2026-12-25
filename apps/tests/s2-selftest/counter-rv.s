# SPDX-License-Identifier: Apache-2.0
# S2 ULP RV32, linked at zero. Word 64 holds the retained counter.
# RTC base via ESP-IDF ulp_riscv_register_ops.h. See ulp_riscv_utils.c.
.section .text
.global _start
.option norvc
_start:
    li t0, 0x8000
    lw t1, 0x100(t0)
    li t2, 0xfdbfffff
    and t1, t1, t2
    sw t1, 0x100(t0)
    lw t1, 256(zero)
    addi t1, t1, 1
    sw t1, 256(zero)
    li t2, 3
    bltu t1, t2, shutdown
    lw t1, 0xcc(t0)
    li t2, 0x80000
    and t1, t1, t2
    beqz t1, shutdown
    sw zero, 0xf8(t0)
    lw t1, 0x18(t0)
    ori t1, t1, 1
    sw t1, 0x18(t0)
shutdown:
    lw t1, 0x100(t0)
    li t2, 0xffc03fff
    and t1, t1, t2
    li t2, 0x020fc000
    or t1, t1, t2
    sw t1, 0x100(t0)
    li t2, 0x00400000
    or t1, t1, t2
    sw t1, 0x100(t0)
1:  j 1b
