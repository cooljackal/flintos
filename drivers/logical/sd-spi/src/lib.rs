// SPDX-License-Identifier: Apache-2.0

//! Raw 512-byte SD sectors over an exclusively owned mode-0 SPI port.
//! Supply a chip-select callback (true asserts CS) and initialize before I/O.
//! Reinitialize after removal or an I/O error. There is no filesystem here.

#![no_std]

use api::{BusError, BusResult, BusSpeed, PhysicalTransfer};

pub const BLOCK: usize = 512;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Bus(BusError),
    Timeout(u8),
    Response(u8, u8),
    Token(u8),
    Crc,
    Unsupported,
    NotReady,
    Range,
}

impl From<BusError> for Error {
    fn from(e: BusError) -> Self {
        Self::Bus(e)
    }
}

type Result<T> = core::result::Result<T, Error>;

#[derive(Clone, Copy)]
struct Geometry {
    sectors: u64,
    block_addressed: bool,
}

impl Geometry {
    fn decode(csd: [u8; 16], block_addressed: bool) -> Result<Self> {
        let bits = u128::from_be_bytes(csd);
        let sectors = match (bits >> 126, block_addressed) {
            (1, true) => (((bits >> 48) & 0x3f_ffff) + 1) * 1024,
            (0, false) => {
                let size = ((bits >> 62) & 0xfff) + 1;
                let mult = (bits >> 47) & 7;
                let len = (bits >> 80) & 15;
                if !(9..=11).contains(&len) {
                    return Err(Error::Unsupported);
                }
                size << (mult + 2 + len - 9)
            }
            _ => return Err(Error::Unsupported),
        };
        Ok(Self {
            sectors: sectors as u64,
            block_addressed,
        })
    }

    fn address(self, first: u32, bytes: usize) -> Result<u32> {
        if bytes == 0
            || bytes % BLOCK != 0
            || first as u64 + (bytes / BLOCK) as u64 > self.sectors
        {
            return Err(Error::Range);
        }
        if self.block_addressed {
            Ok(first)
        } else {
            first.checked_mul(BLOCK as u32).ok_or(Error::Range)
        }
    }
}

// SD command CRC7 with the mandatory end bit, and data CRC16 (initial zero).
fn packet(cmd: u8, arg: u32) -> [u8; 6] {
    let mut frame = [0; 6];
    frame[0] = 0x40 | cmd;
    frame[1..5].copy_from_slice(&arg.to_be_bytes());
    let mut crc = 0u8;
    for &b in &frame[..5] {
        crc ^= b;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x80 != 0 { 0x12 } else { 0 };
        }
    }
    frame[5] = crc | 1;
    frame
}

fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 };
        }
    }
    crc
}

/// A card and its exclusive transport. The port must allow clock changes.
pub struct Card<S, C> {
    spi: S,
    select: C,
    geometry: Option<Geometry>,
}

impl<S: PhysicalTransfer, C: FnMut(bool) -> BusResult<()>> Card<S, C> {
    /// Construct an uninitialized card without driving the bus.
    ///
    /// ```no_run
    /// fn attach(spi: impl api::PhysicalTransfer, cs: fn(bool) -> api::BusResult<()>) {
    ///     let card = sd_spi::Card::new(spi, cs);
    /// }
    /// ```
    pub fn new(spi: S, select: C) -> Self {
        Self {
            spi,
            select,
            geometry: None,
        }
    }

    fn receive(&self, out: &mut [u8]) -> Result<()> {
        for chunk in out.chunks_mut(64) {
            self.spi.exchange(&[0xff; 64][..chunk.len()], chunk)?;
        }
        Ok(())
    }

    fn send(&self, bytes: &[u8]) -> Result<()> {
        for tx in bytes.chunks(64) {
            self.spi.exchange(tx, &mut [0; 64][..tx.len()])?;
        }
        Ok(())
    }

    fn byte(&self) -> Result<u8> {
        let mut b = [0];
        self.receive(&mut b)?;
        Ok(b[0])
    }

    // Hold CS through the response, payload, CRC and any programming busy
    // period. Always release and clock a trailing idle byte, even on failure.
    fn command<T>(
        &mut self,
        cmd: u8,
        arg: u32,
        body: impl FnOnce(&Self, u8) -> Result<T>,
    ) -> Result<T> {
        let result = (|| {
            (self.select)(true)?;
            self.send(&packet(cmd, arg))?;
            for _ in 0..10 {
                let r1 = self.byte()?;
                if r1 & 0x80 == 0 {
                    return body(self, r1);
                }
            }
            Err(Error::Timeout(cmd))
        })();
        let release = (self.select)(false)
            .map_err(Error::from)
            .and_then(|_| self.byte());
        let result = result.and_then(|v| release.map(|_| v));
        if result.is_err() {
            self.geometry = None;
        }
        result
    }

    fn status(&mut self, cmd: u8, arg: u32, expected: u8) -> Result<()> {
        self.command(cmd, arg, |_, r| check(cmd, r, expected))
    }

    fn data(&mut self, cmd: u8, arg: u32, buf: &mut [u8]) -> Result<()> {
        self.command(cmd, arg, |card, r| {
            check(cmd, r, 0)?;
            for _ in 0..65_536 {
                match card.byte()? {
                    0xff => continue,
                    0xfe => {
                        card.receive(buf)?;
                        let mut crc = [0; 2];
                        card.receive(&mut crc)?;
                        return if crc16(buf) == u16::from_be_bytes(crc) {
                            Ok(())
                        } else {
                            Err(Error::Crc)
                        };
                    }
                    other => return Err(Error::Token(other)),
                }
            }
            Err(Error::Timeout(cmd))
        })
    }

    /// Enter SPI mode, enable CRC, and return the number of addressable sectors.
    /// Supply a millisecond delay for the card's power-up sequence.
    ///
    /// ```no_run
    /// fn mount(spi: impl api::PhysicalTransfer, cs: fn(bool) -> api::BusResult<()>) {
    ///     let mut card = sd_spi::Card::new(spi, cs);
    ///     let sectors = card.init(api::task::sleep_ms).unwrap();
    /// }
    /// ```
    pub fn init(&mut self, mut delay_ms: impl FnMut(u32)) -> Result<u64> {
        self.geometry = None;
        (self.select)(false)?;
        self.spi.set_speed(BusSpeed::KHz(400))?;
        delay_ms(2);
        self.receive(&mut [0; 10])?;
        self.status(0, 0, 1)?;
        let v2 = self.command(8, 0x1aa, |card, r| {
            if r == 5 {
                return Ok(false);
            } // idle + illegal command on v1
            check(8, r, 1)?;
            let mut echo = [0; 4];
            card.receive(&mut echo)?;
            if echo != [0, 0, 1, 0xaa] {
                return Err(Error::Unsupported);
            }
            Ok(true)
        })?;
        self.status(59, 1, 1)?;
        for _ in 0..150 {
            self.status(55, 0, 1)?;
            let ready = self.command(41, if v2 { 1 << 30 } else { 0 }, |_, r| match r {
                0 => Ok(true),
                1 => Ok(false),
                _ => Err(Error::Response(41, r)),
            })?;
            if !ready {
                delay_ms(10);
                continue;
            }
            let ocr = self.command(58, 0, |card, r| {
                check(58, r, 0)?;
                let mut bytes = [0; 4];
                card.receive(&mut bytes)?;
                Ok(u32::from_be_bytes(bytes))
            })?;
            if ocr & (1 << 31) == 0 || ocr & (3 << 20) == 0 {
                return Err(Error::Unsupported);
            }
            let block_addressed = v2 && ocr & (1 << 30) != 0;
            if !block_addressed {
                self.status(16, BLOCK as u32, 0)?;
            }
            let mut csd = [0; 16];
            self.data(9, 0, &mut csd)?;
            let geometry = Geometry::decode(csd, block_addressed)?;
            self.spi.set_speed(BusSpeed::MHz(4))?;
            self.geometry = Some(geometry);
            return Ok(geometry.sectors);
        }
        Err(Error::Timeout(41))
    }

    fn addresses(&self, first: u32, bytes: usize) -> Result<impl Iterator<Item = u32> + use<S, C>> {
        let geo = self.geometry.ok_or(Error::NotReady)?;
        let start = geo.address(first, bytes)?;
        let step = if geo.block_addressed { 1 } else { BLOCK as u32 };
        Ok((0..bytes / BLOCK).map(move |i| start + i as u32 * step))
    }

    /// Read whole sectors with CMD17, checking each block's CRC.
    /// Discard the output on error, as earlier sectors may have completed.
    ///
    /// ```no_run
    /// fn boot_sector<S: api::PhysicalTransfer, C: FnMut(bool) -> api::BusResult<()>>(
    ///     card: &mut sd_spi::Card<S, C>,
    /// ) {
    ///     let mut sector = [0; 512];
    ///     card.read(0, &mut sector).unwrap();
    /// }
    /// ```
    pub fn read(&mut self, first: u32, out: &mut [u8]) -> Result<()> {
        for (addr, buf) in self
            .addresses(first, out.len())?
            .zip(out.chunks_exact_mut(BLOCK))
        {
            self.data(17, addr, buf)?;
        }
        Ok(())
    }

    /// Replace whole sectors with CMD24. A failure can leave a partial write.
    ///
    /// ```no_run
    /// fn save<S: api::PhysicalTransfer, C: FnMut(bool) -> api::BusResult<()>>(
    ///     card: &mut sd_spi::Card<S, C>, reserved_sector: u32,
    /// ) {
    ///     card.write(reserved_sector, &[0; 512]).unwrap();
    /// }
    /// ```
    pub fn write(&mut self, first: u32, data: &[u8]) -> Result<()> {
        for (addr, buf) in self
            .addresses(first, data.len())?
            .zip(data.chunks_exact(BLOCK))
        {
            self.command(24, addr, |card, r| {
                check(24, r, 0)?;
                card.send(&[0xff, 0xfe])?;
                card.send(buf)?;
                card.send(&crc16(buf).to_be_bytes())?;
                for _ in 0..10 {
                    let token = card.byte()?;
                    if token == 0xff {
                        continue;
                    }
                    if token & 0x1f != 5 {
                        return Err(Error::Token(token));
                    }
                    // At 4 MHz this budget allows at least 524 ms of busy time.
                    for _ in 0..4096 {
                        let mut busy = [0; 64];
                        card.receive(&mut busy)?;
                        if busy[63] == 0xff {
                            return Ok(());
                        }
                    }
                    break;
                }
                Err(Error::Timeout(24))
            })?;
            self.command(13, 0, |card, r| {
                check(13, r, 0)?;
                check(13, card.byte()?, 0)
            })?;
        }
        Ok(())
    }
}

fn check(cmd: u8, r: u8, expected: u8) -> Result<()> {
    if r == expected {
        Ok(())
    } else {
        Err(Error::Response(cmd, r))
    }
}

#[cfg(test)]
mod tests;
