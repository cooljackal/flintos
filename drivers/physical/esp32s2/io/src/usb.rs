// SPDX-License-Identifier: Apache-2.0
//! Polled full-speed USB device for the S2 integrated PHY (GPIO19/20).
//! Dedicated FIFOs for control, interrupt IN and bulk IN, shared RX FIFO.
//! Register layout from ESP-IDF esp32s2/soc/usb_reg.h and usb_periph.c.
use super::{read, reset, write};
use hal::usb::{DeviceController, EndpointType, Error, Event};
const BASE: usize = 0x60080000;
const INT: usize = BASE + 0x14;
const RST: usize = BASE + 0x10;
const CFG: usize = BASE + 0x800;
const CTL: usize = BASE + 0x804;
const FIFO: usize = BASE + 0x1000;
const ENABLE: u32 = 1 << 31;
const ACTIVE: u32 = 1 << 15;
const STALL: u32 = 1 << 21;
const CLEAR_NAK: u32 = 1 << 26;
const NAK: u32 = 1 << 27;
fn ep(addr: u8) -> usize {
    BASE + if addr & 128 != 0 { 0x900 } else { 0xb00 } + usize::from(addr & 127) * 32
}
fn wait(mask: u32, value: u32) -> Result<(), Error> {
    if (0..10000).any(|_| read(RST) & mask == value) {
        Ok(())
    } else {
        Err(Error::Hardware)
    }
}
fn flush() -> Result<(), Error> {
    write(RST, (16 << 6) | 0x30);
    wait(0x30, 0)
}
pub struct Usb {
    packet: [[u8; 64]; 3],
    len: [Option<usize>; 3],
    setup: Option<[u8; 8]>,
    close_failed: bool,
    deferred: Option<Event>,
}
impl Usb {
    /// # Safety
    /// Own USB, GPIO19/20 and the OTG matrix inputs. Serialise clock changes.
    pub unsafe fn open() -> Result<Self, Error> {
        reset(1 << 23);
        for (idx, v) in [0xb8, 0xbc, 0xb8, 0xb8].into_iter().enumerate() {
            write(0x3f404154 + 4 * (64 + idx), v);
        }
        let wrap = 0x3f439000;
        write(wrap, (read(wrap) & !((1 << 12) | 12)) | (1 << 18));
        write(BASE + 0xe00, 0);
        write(BASE + 8, 0);
        write(BASE + 12, (1 << 30) | (5 << 10) | (1 << 6));
        wait(1 << 31, 1 << 31)?;
        write(RST, 1);
        wait(1, 0)?;
        wait(1 << 31, 1 << 31)?;
        write(CTL, 2);
        write(CFG, 3);
        // S2 rev 0 reports 200 words. Allocate 96 RX and 3 x 32 TX.
        if read(BASE + 0x4c) >> 16 < 192 {
            return Err(Error::Hardware);
        }
        write(BASE + 0x24, 96);
        for (reg, start) in [(0x28, 96), (0x104, 128), (0x108, 160)] {
            write(BASE + reg, (32 << 16) | start);
        }
        let mut dev = Self {
            packet: [[0; 64]; 3],
            len: [None; 3],
            setup: None,
            close_failed: false,
            deferred: None,
        };
        dev.bus_reset()?;
        write(INT, u32::MAX);
        Ok(dev)
    }
    pub fn connect(&mut self) {
        write(CTL, read(CTL) & !2)
    }
    fn bus_reset(&mut self) -> Result<(), Error> {
        self.close_data_endpoints();
        self.set_address(0);
        self.len = [None; 3];
        self.setup = None;
        self.deferred = None;
        flush()?;
        self.close_failed = false;
        for addr in [0, 128] {
            write(ep(addr) + 8, u32::MAX);
            write(ep(addr), ACTIVE | NAK);
        }
        self.arm_out(0)
    }
    fn receive(&mut self) -> Result<Option<Event>, Error> {
        let status = read(BASE + 0x20);
        let n = (status & 15) as usize;
        let size = ((status >> 4) & 2047) as usize;
        let kind = (status >> 17) & 15;
        let mut packet = [0; 64];
        for i in (0..size).step_by(4) {
            let bytes = read(FIFO).to_le_bytes();
            if i < 64 {
                packet[i..i + 4].copy_from_slice(&bytes)
            }
        }
        self.consume(n, size, kind, packet, |addr| write(ep(addr) + 8, u32::MAX))
    }
    fn consume(
        &mut self,
        n: usize,
        size: usize,
        kind: u32,
        packet: [u8; 64],
        ack: impl Fn(u8),
    ) -> Result<Option<Event>, Error> {
        if size > 64 || !matches!(n, 0 | 2) {
            return Err(Error::Hardware);
        }
        match kind {
            6 if n == 0 && size == 8 => {
                self.setup = Some(packet[..8].try_into().unwrap());
                self.len[0] = None;
                ack(128);
            }
            4 if n == 0 => {
                let data = self.setup.take().ok_or(Error::Hardware)?;
                ack(0);
                return Ok(Some(Event::Setup(data)));
            }
            2 => {
                self.packet[n] = packet;
                self.len[n] = Some(size);
            }
            3 if self.len[n].is_some() => {
                ack(n as u8);
                return Ok(Some(Event::Out(n as u8)));
            }
            _ => {}
        }
        Ok(None)
    }
}
impl DeviceController for Usb {
    fn poll(&mut self) -> Result<Option<Event>, Error> {
        for _ in 0..8 {
            let flags = read(INT);
            if flags & (1 << 12) != 0 {
                write(INT, 1 << 12);
                self.bus_reset()?;
                return Ok(Some(Event::Reset));
            }
            if let Some(event) = self.deferred.take() {
                return Ok(Some(event));
            }
            if flags & (1 << 13) != 0 {
                write(INT, 1 << 13);
                write(CTL, read(CTL) | (1 << 8));
            }
            if flags & 16 != 0 {
                if let Some(e) = self.receive()? {
                    return Ok(Some(e));
                }
                continue;
            }
            for addr in [128, 129, 130] {
                let irq = ep(addr) + 8;
                if read(irq) & 1 != 0 {
                    write(irq, 1);
                    return Ok(Some(Event::InComplete(addr)));
                }
            }
            for (bit, event) in [(11, Event::Suspend), (31, Event::Resume)] {
                if flags & (1 << bit) != 0 {
                    write(INT, 1 << bit);
                    return Ok(Some(event));
                }
            }
            break;
        }
        Ok(None)
    }
    fn configure(&mut self, addr: u8, kind: EndpointType) -> Result<(), Error> {
        if !matches!(addr, 2 | 129 | 130) {
            return Err(Error::InvalidEndpoint);
        }
        if self.close_failed {
            return Err(Error::Hardware);
        }
        let fifo = if addr & 128 != 0 {
            u32::from(addr & 127)
        } else {
            0
        };
        let ty = match kind {
            EndpointType::Bulk => 2,
            EndpointType::Interrupt => 3,
        };
        write(ep(addr) + 8, u32::MAX);
        write(
            ep(addr),
            64 | ACTIVE | (ty << 18) | (fifo << 22) | (1 << 28) | NAK,
        );
        Ok(())
    }
    fn close_data_endpoints(&mut self) {
        // OUT disable requires global OUT NAK effective. In slave mode
        // the core queues that status in RX, so keep draining the FIFO.
        let stop_out = read(ep(2)) & ENABLE != 0;
        if stop_out {
            if read(INT) & (1 << 7) == 0 {
                write(CTL, read(CTL) | (1 << 9));
            }
            for _ in 0..10000 {
                if read(INT) & (1 << 7) != 0 {
                    break;
                }
                if read(INT) & 16 != 0 {
                    match self.receive() {
                        Ok(Some(Event::Out(2)) | None) => {}
                        Ok(event) => self.deferred = event,
                        Err(_) => self.close_failed = true,
                    }
                }
            }
            self.close_failed |= read(INT) & (1 << 7) == 0;
        }
        for addr in [2, 129, 130] {
            let reg = ep(addr);
            if read(reg) & ENABLE != 0 {
                write(reg, read(reg) | NAK | (1 << 30));
                if !(0..10000).any(|_| read(reg) & ENABLE == 0) {
                    self.close_failed = true;
                    continue;
                }
            }
            write(reg, NAK);
            write(reg + 8, u32::MAX);
            // EPDIS stops transmission but leaves queued words behind.
            // GRSTCTL.TXFNUM selects just this IN FIFO. EP0 may still
            // be sending the status stage of SET_CONFIGURATION.
            if addr & 128 != 0 {
                if wait(0x30, 0).is_err() {
                    self.close_failed = true;
                    continue;
                }
                write(RST, (u32::from(addr & 127) << 6) | (1 << 5));
                self.close_failed |= wait(1 << 5, 0).is_err();
            }
        }
        if stop_out {
            write(CTL, read(CTL) | (1 << 10));
        }
        self.len[2] = None;
    }
    fn set_address(&mut self, addr: u8) {
        write(
            CFG,
            (read(CFG) & !(127 << 4)) | (u32::from(addr & 127) << 4),
        )
    }
    fn write_in(&mut self, addr: u8, data: &[u8]) -> Result<(), Error> {
        if !(128..=130).contains(&addr) || read(ep(addr)) & ACTIVE == 0 {
            return Err(Error::InvalidEndpoint);
        }
        if data.len() > 64 {
            return Err(Error::PacketTooLarge);
        }
        let reg = ep(addr);
        if read(reg) & ENABLE != 0 {
            return Err(Error::Busy);
        }
        write(reg + 16, (1 << 19) | data.len() as u32);
        write(reg, read(reg) | ENABLE | CLEAR_NAK);
        for chunk in data.chunks(4) {
            let mut word = [0; 4];
            word[..chunk.len()].copy_from_slice(chunk);
            write(
                FIFO + usize::from(addr & 127) * 0x1000,
                u32::from_le_bytes(word),
            )
        }
        Ok(())
    }
    fn arm_out(&mut self, addr: u8) -> Result<(), Error> {
        if !matches!(addr, 0 | 2) || read(ep(addr)) & ACTIVE == 0 {
            return Err(Error::InvalidEndpoint);
        }
        let reg = ep(addr);
        let setups = if addr == 0 { 3 << 29 } else { 0 };
        write(reg + 16, setups | (1 << 19) | 64);
        write(reg, read(reg) | ENABLE | CLEAR_NAK);
        Ok(())
    }
    fn read_out(&mut self, addr: u8, data: &mut [u8]) -> Result<usize, Error> {
        if !matches!(addr, 0 | 2) {
            return Err(Error::InvalidEndpoint);
        }
        let n = addr as usize;
        let size = self.len[n].ok_or(Error::Busy)?;
        if data.len() < size {
            return Err(Error::PacketTooLarge);
        }
        data[..size].copy_from_slice(&self.packet[n][..size]);
        self.len[n] = None;
        Ok(size)
    }
    fn set_stall(&mut self, addr: u8, stalled: bool) -> Result<(), Error> {
        if !matches!(addr, 0 | 2 | 128..=130) {
            return Err(Error::InvalidEndpoint);
        }
        let reg = ep(addr);
        let clear = if addr & 127 == 0 { 0 } else { 1 << 28 };
        let old = read(reg);
        write(
            reg,
            if stalled {
                old | STALL
            } else {
                (old & !STALL) | clear
            },
        );
        Ok(())
    }
    fn stalled(&self, addr: u8) -> bool {
        matches!(addr, 0 | 2 | 128..=130) && read(ep(addr)) & STALL != 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fifo_events_preserve_packet_ownership() {
        let mut dev = Usb {
            packet: [[0; 64]; 3],
            len: [None; 3],
            setup: None,
            close_failed: false,
            deferred: None,
        };
        let mut p = [0u8; 64];
        let setup = [0x80, 6, 0, 1, 0, 0, 18, 0];
        p[..8].copy_from_slice(&setup);
        assert_eq!(dev.consume(0, 8, 6, p, |e| assert_eq!(e, 128)), Ok(None));
        assert_eq!(
            dev.consume(0, 0, 4, p, |e| assert_eq!(e, 0)),
            Ok(Some(Event::Setup(setup)))
        );
        assert_eq!(dev.consume(2, 7, 2, p, |_| {}), Ok(None));
        assert_eq!(
            dev.consume(2, 0, 3, p, |e| assert_eq!(e, 2)),
            Ok(Some(Event::Out(2)))
        );
        assert_eq!(dev.read_out(2, &mut [0; 6]), Err(Error::PacketTooLarge));
        let mut data = [0; 7];
        assert_eq!(dev.read_out(2, &mut data), Ok(7));
        assert_eq!(data, p[..7]);
        assert_eq!(dev.read_out(2, &mut data), Err(Error::Busy));
        assert_eq!(dev.consume(2, 65, 2, p, |_| {}), Err(Error::Hardware));
    }
}
