// SPDX-License-Identifier: Apache-2.0
//! ESP32-S2 WDEV_RND_REG. With the radio off and no other entropy source
//! enabled these are pseudo-random samples, unsuitable for key material.
#![no_std]

#[cfg(target_arch = "xtensa")]
pub fn read_u32() -> u32 {
    // ESP-IDF hw_random.c spaces samples by at least 16 APB cycles.
    // A microsecond at 80 MHz exceeds that interval.
    let start = soc_esp32s2::micros();
    let mut value = 0;
    for _ in 0..32 {
        value ^= unsafe { (0x60035110 as *const u32).read_volatile() };
        if soc_esp32s2::micros().wrapping_sub(start) >= 2 {
            break;
        }
    }
    value
}
#[cfg(target_arch = "xtensa")]
pub fn fill(buf: &mut [u8]) {
    for chunk in buf.chunks_mut(4) {
        chunk.copy_from_slice(&read_u32().to_le_bytes()[..chunk.len()]);
    }
}
