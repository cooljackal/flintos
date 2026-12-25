// SPDX-License-Identifier: Apache-2.0
//! SPI2 mode 0, 1 MHz, CS0. Matrix SCK/MISO/MOSI/CS0 = 108/109/110/117.
use super::{read, reset, write, BusError, BusResult};
use hal::bus::PhysicalTransfer;
const BASE: usize = 0x3f424000;
pub struct Spi(());
impl Spi {
    /// # Safety
    /// Own SPI2, serialise clock changes and provide bus locking for exchanges.
    pub unsafe fn start() -> Self {
        reset(1 << 6);
        write(BASE + 0x30, 0);
        write(BASE + 0x08, 0);
        write(BASE + 0x14, (1 << 18) | (39 << 12) | (19 << 6) | 39);
        write(BASE + 0x18, (1 << 28) | (1 << 27) | 1);
        write(BASE + 0x2c, 0x3e);
        Self(())
    }
}
impl PhysicalTransfer for Spi {
    fn exchange(&self, tx: &[u8], rx: &mut [u8]) -> BusResult<()> {
        let n = tx.len().max(rx.len());
        if n == 0 || n > 64 {
            return Err(BusError::InvalidConfig);
        }
        let mut buf = [0u8; 64];
        buf[..tx.len()].copy_from_slice(tx);
        for (i, word) in buf.chunks_exact(4).enumerate() {
            write(
                BASE + 0x98 + i * 4,
                u32::from_le_bytes(word.try_into().unwrap()),
            );
        }
        write(BASE + 0x24, n as u32 * 8 - 1);
        write(BASE + 0x28, n as u32 * 8 - 1);
        write(BASE, 1 << 24);
        for _ in 0..100000 {
            if read(BASE) & (1 << 24) == 0 {
                for (i, part) in rx.chunks_mut(4).enumerate() {
                    part.copy_from_slice(&read(BASE + 0x98 + i * 4).to_le_bytes()[..part.len()]);
                }
                return Ok(());
            }
        }
        Err(BusError::Timeout)
    }
}
