// SPDX-License-Identifier: Apache-2.0
//! Classic ESP32 UART2, one bounded full-duplex UHCI0 descriptor pair.
//! See ESP-IDF components/soc/esp32/include/soc/uhci_reg.h.

use super::*;
use soc_esp32::{
    dma::{self, Descriptor},
    poll,
};

const BASE: u32 = addr::UHCI0_BASE;
const CONF: u32 = (1 << 11) | (1 << 8); // UART2, drain TX
const RESET: u32 = 15; // in, out, AHB FIFO and AHB
const START: u32 = 1 << 29;
// Raw UART blocks have no UHCI packet header. IN_DONE completes the
// descriptor even when the packet-level IN_SUC_EOF bit stays clear.
const DONE: u32 = (1 << 13) | (1 << 4);
const ERRORS: u32 = (1 << 12) | (1 << 10) | (1 << 9) | (1 << 6);

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    InvalidBuffer,
    Hardware(u32),
    Timeout(u32),
    Short(u32),
}

fn finished(raw: u32) -> bool {
    raw & ERRORS != 0 || raw & DONE == DONE
}

fn valid(addr: u32, len: usize) -> bool {
    len != 0
        && len <= Descriptor::MAX_LEN as usize
        && len & 3 == 0
        && addr & 3 == 0
        && dma::reachable(addr)
        && addr
            .checked_add(len as u32)
            .is_some_and(|end| end <= dma::DMA_HIGH)
}

impl Esp32Uart {
    /// Open UART2 in internal loopback at 1 Mbaud without routing any pads.
    ///
    /// # Safety
    /// Reserve UART2 exclusively, including its clock and FIFO.
    pub unsafe fn internal_uart2() -> Self {
        unsafe { dport::enable(dport::ClockBit::UART2) };
        let uart = unsafe { Self::new(addr::UART2_BASE) };
        uart.set_baud(1_000_000).expect("APB divider");
        unsafe {
            reg::write(
                reg::at(uart.base, UART_CONF0),
                CONF0_TICK_REF_ALWAYS_ON
                    | CONF0_LOOPBACK
                    | (3 << CONF0_BIT_NUM_SHIFT)
                    | (1 << CONF0_STOP_BIT_NUM_SHIFT),
            );
            reg::write(reg::at(uart.base, UART_CONF1), 1 | (32 << 8));
        }

        uart
    }

    /// Send and receive complete, word-aligned blocks in internal RAM.
    /// Start with empty FIFOs. After a timeout, allow any queued TX bytes
    /// to drain and consume stray RX bytes before reuse. Do not pulse the
    /// ESP32 RX FIFO reset here: it corrupts consecutive DMA blocks (see
    /// ESP-IDF uart_ll_rxfifo_rst and the uartdma regression).
    ///
    /// # Safety
    /// Reserve UART2 and UHCI0 exclusively. Keep the polling task alive
    /// and its stack in internal DRAM until this function returns.
    pub unsafe fn exchange_dma(
        &mut self,
        tx: &[u8],
        rx: &mut [u8],
        timeout_us: u64,
    ) -> Result<(), Error> {
        let src = tx.as_ptr() as u32;
        let dst = rx.as_mut_ptr() as u32;
        if self.base != addr::UART2_BASE || !valid(src, tx.len()) || !valid(dst, rx.len()) {
            return Err(Error::InvalidBuffer);
        }
        let mut out =
            Descriptor::tx(src, tx.len() as u32, true, 0).map_err(|_| Error::InvalidBuffer)?;
        let mut input =
            Descriptor::rx(dst, rx.len() as u32, false, 0).map_err(|_| Error::InvalidBuffer)?;
        let a = core::ptr::addr_of_mut!(out) as u32;
        let b = core::ptr::addr_of_mut!(input) as u32;
        if !valid(a, 12) || !valid(b, 12) {
            return Err(Error::InvalidBuffer);
        }

        // SAFETY: exclusive engine and UART, validated buffers and descriptors.
        // Arm RX first. Disconnect and reset both links before returning
        // ownership of any stack storage, including on timeout.
        unsafe {
            dport::enable(dport::ClockBit::UHCI0);
            let wr = |off, value| reg::write(reg::at(BASE, off), value);
            wr(0, RESET);
            wr(0, CONF);
            wr(0x2c, 0);
            wr(0x64, 0);
            wr(0xc0, 0x1fff); // no early packet boundary
            wr(0x0c, 0);
            wr(0x10, 0x1ffff);
            dma::sync_for_device();
            wr(0x28, dma::link_addr(b) | START);
            wr(0x24, dma::link_addr(a) | START);
            let mut raw = 0;
            let ready = poll::until_us(timeout_us, || {
                raw = reg::read(reg::at(BASE, 4));
                finished(raw)
            });
            wr(0, RESET);
            dport::disable(dport::ClockBit::UHCI0);
            dma::sync_for_device();
            let got = core::ptr::read_volatile(&input).length();

            if ready.is_err() {
                return Err(Error::Timeout(raw));
            }
            if raw & ERRORS != 0 {
                return Err(Error::Hardware(raw));
            }
            if got != rx.len() as u32 {
                return Err(Error::Short(got));
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn raw_uart_finishes_on_rx_descriptor_and_drained_tx() {
        assert!(finished(0x12993)); // Core2 raw status, no packet EOF
        assert!(!finished(1 << 13));
        assert!(!finished(1 << 4));
        assert!(finished(1 << 9));
    }

    #[test]
    fn uhci_requires_whole_aligned_internal_blocks() {
        assert!(valid(dma::DMA_HIGH - 4, 4));
        assert!(valid(dma::DMA_LOW, 4092));
        for (p, n) in [
            (dma::DMA_LOW, 0),
            (dma::DMA_LOW + 1, 4),
            (dma::DMA_LOW, 3),
            (dma::DMA_LOW, 4096),
            (dma::DMA_HIGH - 4, 8),
            (0x3f400000, 8),
        ] {
            assert!(!valid(p, n));
        }
    }
}
