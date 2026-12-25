// SPDX-License-Identifier: Apache-2.0
//! S2 ROM flash commands restricted to espflash's NVS partition.
#![no_std]
#![cfg_attr(target_arch = "xtensa", feature(asm_experimental_arch))]

use hal::flash::NorFlash;

pub struct FlashRegion {
    start: u32,
    len: u32,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Bounds,
    Buffer,
    Rom,
    Unsupported,
}

impl FlashRegion {
    pub fn new(start: u32, len: u32) -> Option<Self> {
        if start < 0x9000
            || start & 4095 != 0
            || len == 0
            || len & 4095 != 0
            || start.checked_add(len)? > 0xf000
        {
            return None;
        }
        Some(Self { start, len })
    }

    fn address(&self, offset: u32, words: usize) -> Result<u32, Error> {
        let bytes = u32::try_from(words)
            .ok()
            .and_then(|n| n.checked_mul(4))
            .ok_or(Error::Bounds)?;
        if offset & 3 != 0 || offset.checked_add(bytes).ok_or(Error::Bounds)? > self.len {
            return Err(Error::Bounds);
        }
        Ok(self.start + offset)
    }
}

// ESP-IDF cache_utils.c suspends only ICache on S2. Interrupts stay
// masked through resume. The single CPU cannot schedule a flash fetch.
#[cfg(target_arch = "xtensa")]
#[inline(never)]
#[link_section = ".iram1.flash"]
unsafe fn command(op: u32, addr: u32, data: *mut u32, len: u32) -> Result<(), Error> {
    extern "C" {
        fn Cache_Suspend_ICache() -> u32;
        fn Cache_Resume_ICache(state: u32);
        fn SPIRead(addr: u32, data: *mut u32, len: u32) -> i32;
        fn SPIWrite(addr: u32, data: *const u32, len: u32) -> i32;
        fn SPIEraseSector(sector: u32) -> i32;
    }
    let state = Cache_Suspend_ICache();
    let result = if op == 0 {
        SPIRead(addr, data, len)
    } else if op == 1 {
        SPIWrite(addr, data, len)
    } else {
        SPIEraseSector(addr >> 12)
    };
    Cache_Resume_ICache(state);
    if result == 0 {
        Ok(())
    } else {
        Err(Error::Rom)
    }
}

unsafe fn execute(op: u32, addr: u32, data: *mut u32, len: u32) -> Result<(), Error> {
    #[cfg(target_arch = "xtensa")]
    {
        if len != 0 && !hal::dma::range_within(data as u32, len, 0x3ffb0000, 0x40000000) {
            return Err(Error::Buffer);
        }
        unsafe {
            let saved: u32;
            core::arch::asm!("rsil {0}, 15",out(reg)saved);
            let result = command(op, addr, data, len);
            core::arch::asm!("wsr.ps {0}","rsync",in(reg)saved);
            result
        }
    }
    #[cfg(not(target_arch = "xtensa"))]
    {
        let _ = (op, addr, data, len);
        Err(Error::Unsupported)
    }
}

impl NorFlash for FlashRegion {
    type Error = Error;
    const SECTOR_SIZE: u32 = 4096;
    fn len(&self) -> u32 {
        self.len
    }
    unsafe fn read(&self, offset: u32, out: &mut [u32]) -> Result<(), Error> {
        let addr = self.address(offset, out.len())?;
        if out.is_empty() {
            return Ok(());
        }
        execute(0, addr, out.as_mut_ptr(), out.len() as u32 * 4)
    }
    unsafe fn write(&self, offset: u32, data: &[u32]) -> Result<(), Error> {
        let mut addr = self.address(offset, data.len())?;
        let mut rest = data;
        while !rest.is_empty() {
            let words = rest.len().min((256 - (addr as usize & 255)) / 4);
            let bytes = words as u32 * 4;
            execute(1, addr, rest.as_ptr().cast_mut(), bytes)?;
            rest = &rest[words..];
            addr += bytes;
        }
        Ok(())
    }
    unsafe fn erase_all(&self) -> Result<(), Error> {
        for addr in (self.start..self.start + self.len).step_by(4096) {
            execute(2, addr, core::ptr::null_mut(), 0)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partition_is_sector_bounded_and_word_aligned() {
        for (a, n) in [
            (0x8000, 4096),
            (0x9001, 4096),
            (0xe000, 8192),
            (0x9000, 0),
            (0x9000, 2),
            (0xfffff000, 4096),
        ] {
            assert!(FlashRegion::new(a, n).is_none());
        }
        let r = FlashRegion::new(0x9000, 0x6000).unwrap();
        assert_eq!(r.address(0x5ffc, 1), Ok(0xeffc));
        for (offset, n) in [(0x5ffc, 2), (1, 1), (0, usize::MAX), (0xffff_fffc, 2)] {
            assert_eq!(r.address(offset, n), Err(Error::Bounds));
        }
    }
}
