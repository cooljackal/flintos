# SPDX-License-Identifier: Apache-2.0
# Assemble with esp32s2ulp-elf-as, link at 0. Word 16 is the counter.
.text
    move r1, 16
    ld r0, r1, 0
    add r0, r0, 1
    st r0, r1, 0
    jumpr done, 3, lt
    reg_rd 0x33, 19, 19
    jumpr done, 1, lt
    reg_wr 0x3e, 31, 31, 0
    wake
done:
    halt
