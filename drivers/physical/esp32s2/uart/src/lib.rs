// SPDX-License-Identifier: Apache-2.0
#![no_std]
use hal::stream::{ByteStream, StreamErrors};

/// UART0 on the ROM console pins, keeping the loader's 115200 8N1 setup.
pub struct Console;
const FIFO: *mut u32 = 0x3f400000 as *mut u32;
impl ByteStream for Console {
    fn write(&self, data: &[u8]) -> usize {
        for (i, &b) in data.iter().enumerate() {
            unsafe {
                if (FIFO.add(7).read_volatile() >> 16) & 0x3ff >= 127 {
                    return i;
                }
                FIFO.write_volatile(b.into());
            }
        }
        data.len()
    }
    fn read(&self, buf: &mut [u8]) -> usize {
        for (i, b) in buf.iter_mut().enumerate() {
            unsafe {
                if FIFO.add(7).read_volatile() & 0x3ff == 0 {
                    return i;
                }
                *b = FIFO.read_volatile() as u8;
            }
        }
        buf.len()
    }
    fn errors(&self) -> StreamErrors {
        let raw = unsafe { FIFO.add(1).read_volatile() };
        StreamErrors {
            overrun: raw & 16 != 0,
            parity: raw & 4 != 0,
            framing: raw & 8 != 0,
        }
    }
}
