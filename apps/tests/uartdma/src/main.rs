// SPDX-License-Identifier: Apache-2.0
//! No external connections. UART0 remains the console.
#![no_std]
#![no_main]
use api::prelude::*;
use esp32_uart::{uhci::Error, Esp32Uart};
kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("uartdma", run)
        .stack(8192)
        .spawn()
        .expect("spawn");
}
#[repr(align(4))]
struct Block([u8; 1024]);

fn run() {
    // SAFETY: this task owns UART2 and UHCI0 and runs on internal DRAM.
    let mut uart = unsafe { Esp32Uart::internal_uart2() };
    let mut tx = Block([0; 1024]);
    let mut rx = Block([0; 1024]);
    for round in 0..32 {
        for n in [4, 128, 1024, 256] {
            for i in 0..n {
                tx.0[i] = (i * 73 + round + n / 4) as u8;
            }
            rx.0.fill(0xa5);
            let result = unsafe { uart.exchange_dma(&tx.0[..n], &mut rx.0[..n], 50000) };

            assert_eq!(result, Ok(()));
            assert!(tx.0[..n] == rx.0[..n]);
            assert!(rx.0[n..].iter().all(|&x| x == 0xa5));
            if n == 1024 {
                let short = unsafe { uart.exchange_dma(&tx.0[..4], &mut rx.0[..8], 2000) };

                assert!(matches!(short, Err(Error::Timeout(_))));
            }
        }
    }
    log_info!("PASS UART DMA 32 rounds 4/128/1024/timeout/256");
}
