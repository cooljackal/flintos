// SPDX-License-Identifier: Apache-2.0
//! Single-descriptor internal RAM copies. See ESP-IDF cp_dma_hal.c.
use core::ptr::{read_volatile, write_volatile};
use hal::dma::DmaReach;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidBuffer,
    Fault(u32),
    Timeout,
}

/// Copy at most 4092 bytes using the independent copy engine.
///
/// # Safety
/// The caller must exclusively own CP_DMA until return.
pub unsafe fn copy(src: &[u32], dst: &mut [u32]) -> Result<(), Error> {
    if src.len() != dst.len() || src.len() > 1023 {
        return Err(Error::InvalidBuffer);
    }
    if src.is_empty() {
        return Ok(());
    }
    let n = core::mem::size_of_val(src) as u32;
    let mut rx = [(1 << 31) | n, dst.as_mut_ptr() as u32, 0];
    let mut tx = [(3 << 30) | (n << 12) | n, src.as_ptr() as u32, 0];
    let input = rx.as_mut_ptr() as u32;
    let output = tx.as_mut_ptr() as u32;
    for (a, len) in [(rx[1], n), (tx[1], n), (input, 12), (output, 12)] {
        if !super::Esp32s2.reachable(a, len) {
            return Err(Error::InvalidBuffer);
        }
    }
    let reg = |offset: usize| (0x3f4c3000 + offset) as *mut u32;
    const CLOCK: u32 = 1 << 31;
    const START: u32 = 1 << 29;
    unsafe {
        write_volatile(reg(0x3c), CLOCK | 15);
        write_volatile(reg(0x3c), CLOCK | (1 << 7));
        write_volatile(reg(8), 0);
        write_volatile(reg(12), 0x1ff);
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        write_volatile(reg(0x14), START | (input & 0xfffff));
        write_volatile(reg(0x10), START | (output & 0xfffff));
        let mut result = Err(Error::Timeout);
        for _ in 0..100000 {
            let status = read_volatile(reg(0));
            if status & 0x30 != 0 {
                result = Err(Error::Fault(status));
                break;
            }
            if status & 2 != 0 {
                result = Ok(());
                break;
            }
        }
        // Stop both links before stack descriptors or buffers can be reused.
        write_volatile(reg(0x3c), CLOCK | 15);
        write_volatile(reg(0x3c), 0);
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        core::hint::black_box((rx, tx));
        result
    }
}
