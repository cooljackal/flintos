// SPDX-License-Identifier: Apache-2.0
#![no_std]
#![no_main]
#![feature(asm_experimental_arch)]

use core::arch::asm;

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

#[inline(always)]
fn cycles() -> u32 {
    let count: u32;
    unsafe { asm!("rsr.ccount {0}", out(reg) count, options(nostack, nomem)) };
    count
}

// ROM supplies the stack and initializes UART0. ESP-IDF esp32s2/soc.h
// and uart_reg.h define FIFO at +0 and STATUS.TXFIFO_CNT at +0x1c.
#[no_mangle]
pub extern "C" fn _start() -> ! {
    let uart = 0x3f40_0000 as *mut u32;
    loop {
        let start = cycles();
        while cycles().wrapping_sub(start) < 8_000_000 {}
        for &byte in b"FLINTOS-S2-LX7 CCOUNT advanced\r\n" {
            unsafe {
                while (uart.add(7).read_volatile() >> 16) & 0x3ff != 0 {}
                uart.write_volatile(byte as u32);
            }
        }
    }
}
