// SPDX-License-Identifier: Apache-2.0
#![no_std]
use hal::stream::{ByteStream, StreamErrors};

/// UART0 on the ROM console pins, keeping the loader's 115200 8N1 setup.
pub struct Port(usize);
pub static CONSOLE: Port = Port(0x3f400000);

impl Port {
    /// Initialise UART1 at 8N1 from the 80 MHz APB clock.
    /// Route matrix signal 17 separately when using external pins.
    ///
    /// # Safety
    /// Caller owns UART1 and serialises peripheral clock changes.
    pub unsafe fn uart1(baud: u32, loopback: bool) -> Option<Self> {
        if !(1200..=5000000).contains(&baud) {
            return None;
        }
        let div = (80_000_000 * 16 + baud / 2) / baud;
        let base = 0x3f410000usize;
        unsafe {
            let clk = 0x3f4c0040 as *mut u32;
            let rst = 0x3f4c0048 as *mut u32;
            clk.write_volatile(clk.read_volatile() | 32);
            rst.write_volatile(rst.read_volatile() | 32);
            rst.write_volatile(rst.read_volatile() & !32);
            ((base + 0x14) as *mut u32).write_volatile(div >> 4 | ((div & 15) << 20));
            let conf = (base + 0x20) as *mut u32;
            let bits = (1 << 27) | (u32::from(loopback) << 14) | 0x1c;
            conf.write_volatile(bits | (3 << 17));
            conf.write_volatile(bits);
            ((base + 0x10) as *mut u32).write_volatile(0xffffffff);
        }
        Some(Self(base))
    }
}

impl ByteStream for Port {
    fn write(&self, data: &[u8]) -> usize {
        for (i, &b) in data.iter().enumerate() {
            unsafe {
                if ((self.0 as *mut u32).add(7).read_volatile() >> 16) & 0x3ff >= 127 {
                    return i;
                }
                (self.0 as *mut u32).write_volatile(b.into());
            }
        }
        data.len()
    }
    fn read(&self, buf: &mut [u8]) -> usize {
        for (i, b) in buf.iter_mut().enumerate() {
            unsafe {
                if (self.0 as *mut u32).add(7).read_volatile() & 0x3ff == 0 {
                    return i;
                }
                *b = // RX pops through the AHB alias (ESP-IDF uart_ll_read_rxfifo).
                ((self.0+0x20c00000) as *const u32).read_volatile() as u8;
            }
        }
        buf.len()
    }
    fn errors(&self) -> StreamErrors {
        let raw = unsafe { (self.0 as *mut u32).add(1).read_volatile() };
        StreamErrors {
            overrun: raw & 16 != 0,
            parity: raw & 4 != 0,
            framing: raw & 8 != 0,
        }
    }
}
