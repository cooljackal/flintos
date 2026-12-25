// SPDX-License-Identifier: Apache-2.0
//! ESP32-S2 I²S0 one-pad DMA loopback. See ESP-IDF esp32s2 i2s_ll.h,
//! i2s_reg.h and i2s_periph.c. Each word holds two 16-bit samples.
use super::{loop_pad::LoopPad, read, write, BusError, BusResult};
use core::sync::atomic::{fence, Ordering};
use hal::dma::DmaReach;

const BASE: usize = 0x3f40f000;
const CONF: usize = BASE + 8;
const RAW: usize = BASE + 12;
const OUT: usize = BASE + 0x30;
const IN: usize = BASE + 0x34;
const DMA: usize = BASE + 0x60;
const START: u32 = 1 << 29;
const STOP: u32 = 1 << 28;
const RX_EOF: u32 = 1 << 9;
const DESC_ERROR: u32 = (1 << 13) | (1 << 14);
// Share BCK/WS, RX slave, one bit delay in each direction.
const FORMAT: u32 = (1 << 20) | (1 << 7) | (3 << 10);
// Select PLL/2, enable clock, integer divide by 8, denominator 1.
const CLOCK: u32 = (2 << 21) | (1 << 20) | (1 << 14) | 8;
const SAMPLE: u32 = (16 << 18) | (16 << 12) | (8 << 6) | 8;

fn size(tx: usize, rx: usize) -> BusResult<u32> {
    if tx != rx || !(1..=1023).contains(&tx) {
        return Err(BusError::InvalidConfig);
    }
    Ok((tx * 4) as u32)
}
fn descriptor(addr: u32, bytes: u32, send: bool) -> [u32; 3] {
    let payload = if send { 1 << 30 | (bytes << 12) } else { 0 };
    [1 << 31 | payload | bytes, addr, 0]
}
fn status(raw: u32) -> Option<BusResult<()>> {
    if raw & DESC_ERROR != 0 {
        Some(Err(BusError::DmaError))
    } else if raw & RX_EOF != 0 {
        Some(Ok(()))
    } else {
        None
    }
}

/// Transfer up to 1023 stereo frames through I²S0 and its DMA engines.
/// BCK and WS loop back internally. Data goes out and back through one pad.
///
/// # Safety
/// Own I²S0, the matrix routes and a free digital GPIO for the entire call.
pub unsafe fn loopback(pin: u8, tx: &[u32], rx: &mut [u32]) -> BusResult<()> {
    let bytes = size(tx.len(), rx.len())?;
    let mut send = descriptor(tx.as_ptr() as u32, bytes, true);
    let mut receive = descriptor(rx.as_mut_ptr() as u32, bytes, false);
    let output = send.as_mut_ptr() as u32;
    let input = receive.as_mut_ptr() as u32;
    for (ptr, len) in [
        (send[1], bytes),
        (receive[1], bytes),
        (output, 12),
        (input, 12),
    ] {
        if !soc_esp32s2::Esp32s2.reachable(ptr, len) {
            return Err(BusError::InvalidConfig);
        }
    }
    let route = LoopPad::new(pin, 1 << 4, 166, 158)?;
    write(BASE + 0xac, CLOCK);
    write(CONF, 15);
    write(CONF, FORMAT);
    write(DMA, 15);
    write(DMA, 1 << 8);
    write(BASE + 0xa8, 0); // audio mode
    write(BASE + 0xb0, SAMPLE);
    write(BASE + 0x2c, 0); // both channels
    write(BASE + 0x20, (3 << 19) | (1 << 12) | (32 << 6) | 32);
    // The S2 RX EOF threshold is in bytes, unlike the classic ESP32.
    write(BASE + 0x24, bytes);
    write(BASE + 0x18, u32::MAX);
    fence(Ordering::SeqCst);
    write(IN, START | (input & 0xfffff));
    write(CONF, FORMAT | (1 << 5));
    write(OUT, START | (output & 0xfffff));
    write(CONF, FORMAT | (3 << 4));
    let start = soc_esp32s2::micros();
    let result = loop {
        if let Some(done) = status(read(RAW)) {
            break done;
        }
        if soc_esp32s2::micros() - start > 100_000 {
            break Err(BusError::Timeout);
        }
    };
    // Quiesce both links even on timeout before returning stack storage.
    write(CONF, FORMAT);
    write(OUT, STOP);
    write(IN, STOP);
    write(DMA, 15);
    drop(route);
    fence(Ordering::SeqCst);
    core::hint::black_box(send);
    result?;
    let header = core::ptr::read_volatile(receive.as_ptr());
    if header >> 31 != 0 || (header >> 12) & 0xfff != bytes {
        return Err(BusError::DmaError);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn descriptor_lengths_and_bounds() {
        assert_eq!(size(0, 0), Err(BusError::InvalidConfig));
        assert_eq!(size(32, 31), Err(BusError::InvalidConfig));
        assert_eq!(size(1024, 1024), Err(BusError::InvalidConfig));
        assert_eq!(size(1023, 1023), Ok(4092));
        assert_eq!(descriptor(4, 128, true), [0xc0080080, 4, 0]);
        assert_eq!(descriptor(8, 128, false), [0x80000080, 8, 0]);
    }
    #[test]
    fn only_receive_completion_without_faults_succeeds() {
        assert_eq!(status(0), None);
        assert_eq!(status(1 << 9), Some(Ok(())));
        for fault in [1 << 13, 1 << 14] {
            assert_eq!(status(fault | RX_EOF), Some(Err(BusError::DmaError)));
        }
    }
}
