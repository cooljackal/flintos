// SPDX-License-Identifier: Apache-2.0
//! I2C0 master, 100 kHz from APB. Route SCL 29 and SDA 30 both ways,
//! with open drain outputs and external pullups.
use super::{read, reset, write, BusError, BusResult};
use hal::bus::PhysicalTransfer;
const BASE: usize = 0x3f413000;
const FIFO: usize = 0x6001301c;
const MASTER: u32 = 0x113;
pub struct I2c(());
impl I2c {
    /// # Safety
    /// Own I2C0, serialise clock changes and provide bus locking for exchanges.
    pub unsafe fn start() -> Self {
        reset(1 << 7);
        write(BASE + 4, MASTER);
        // ESP-IDF i2c_ll_master_cal_bus_clk, half period = 400 cycles.
        for (off, v) in [
            (0, 399),
            (0x38, 202 | (198 << 14)),
            (0x30, 200),
            (0x34, 199),
            (0x40, 399),
            (0x44, 400),
            (0x48, 400),
            (0x4c, 400),
            (12, (1 << 24) | 8000),
        ] {
            write(BASE + off, v);
        }
        Self(())
    }
}
const WRITE: u32 = (1 << 11) | (1 << 8);
const READ: u32 = 2 << 11;
const STOP: u32 = 3 << 11;
fn commands(tx: &[u8], n: usize) -> BusResult<([u32; 8], [u8; 32], usize)> {
    if tx.is_empty() || tx[0] >= 128 || n > 32 || tx.len() + usize::from(n != 0) > 32 {
        return Err(BusError::InvalidConfig);
    }
    let mut buf = [0; 32];
    let mut cmd = [0; 8];
    let mut k = 0;
    let mut len = 0;
    if tx.len() > 1 || n == 0 {
        buf[..tx.len()].copy_from_slice(tx);
        buf[0] <<= 1;
        len = tx.len();
        cmd[1] = WRITE | len as u32;
        k = 2;
    }
    if n != 0 {
        buf[len] = (tx[0] << 1) | 1;
        len += 1;
        // Zero opcode is START or repeated START.
        cmd[k + 1] = WRITE | 1;
        k += 2;
        if n > 1 {
            cmd[k] = READ | (n - 1) as u32;
            k += 1;
        }
        cmd[k] = READ | (1 << 10) | 1;
        k += 1;
    }
    cmd[k] = STOP;
    Ok((cmd, buf, len))
}
impl PhysicalTransfer for I2c {
    fn exchange(&self, tx: &[u8], rx: &mut [u8]) -> BusResult<()> {
        self.exchange_with(tx, rx, || {})
    }
}
impl I2c {
    /// Run a short service hook while the controller is busy. The hook must
    /// never reenter the bus or change its configuration.
    pub fn exchange_with(
        &self,
        tx: &[u8],
        rx: &mut [u8],
        mut service: impl FnMut(),
    ) -> BusResult<()> {
        let (cmd, data, n) = commands(tx, rx.len())?;
        write(BASE + 4, MASTER | (1 << 10));
        write(BASE + 4, MASTER);
        write(BASE + 0x18, 3 << 12);
        write(BASE + 0x18, 0);
        for &b in &data[..n] {
            write(FIFO, b.into())
        }
        for (i, c) in cmd.iter().enumerate() {
            write(BASE + 0x58 + 4 * i, *c)
        }
        write(BASE + 0x24, 0x1ffff);
        write(BASE + 4, MASTER | (1 << 5));
        for _ in 0..200000 {
            service();
            let flags = read(BASE + 0x20);
            if flags & 1024 != 0 {
                return Err(BusError::DeviceNotResponding);
            }
            if flags & 32 != 0 {
                return Err(BusError::Busy);
            }
            if flags & 256 != 0 {
                break;
            }
            if flags & 128 != 0 {
                // A spurious STOP can assert completion before the write ran.
                let stop = cmd.iter().position(|&c| c == STOP).unwrap();
                if (0..stop).any(|i| read(BASE + 0x58 + 4 * i) & (1 << 31) == 0) {
                    break;
                }
                if ((read(BASE + 8) >> 8) & 63) as usize != rx.len() {
                    break;
                }
                for b in rx {
                    *b = read(FIFO) as u8
                }
                return Ok(());
            }
        }
        Err(BusError::Timeout)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_start_and_final_nack() {
        let (cmd, buf, n) = commands(&[0x50, 3], 2).unwrap();
        assert_eq!(&buf[..n], &[0xa0, 3, 0xa1]);
        assert_eq!(cmd, [0, 0x902, 0, 0x901, 0x1001, 0x1401, 0x1800, 0]);
        assert_eq!(commands(&[0x50], 1).unwrap().1[0], 0xa1);
        assert_eq!(commands(&[0x50], 0).unwrap().1[0], 0xa0);
        assert!(commands(&[0; 32], 1).is_err());
        assert!(commands(&[128], 0).is_err());
    }
}
