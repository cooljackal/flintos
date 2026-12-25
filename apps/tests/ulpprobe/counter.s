# SPDX-License-Identifier: Apache-2.0
.text
    move r1, 16
    ld r0, r1, 0
    add r0, r0, 1
    st r0, r1, 0
    jumpr done, 3, lt
    reg_rd 0x30, 19, 19
    jumpr done, 1, lt
    reg_wr 6, 24, 24, 0
    wake
done:
    halt
