// SPDX-License-Identifier: Apache-2.0
//! ESP32-S2 TWAI self-reception, standard 11-bit data frames at 125 kbit/s.
//! See ESP-IDF esp32s2 twai_struct.h, twai_ll.h and gpio_sig_map.h.
use super::{loop_pad::LoopPad, read, write, BusError, BusResult};
const BASE: usize = 0x3f42b000;
const CMD: usize = BASE + 4;
const STATUS: usize = BASE + 8;
const DATA: usize = BASE + 0x40;
// 80 MHz / 32 / (1 + 15 + 4). S2 places SJW after the 14-bit prescaler.
const BTR0: u32 = (32 / 2 - 1) | ((3 - 1) << 14);
const BTR1: u32 = (15 - 1) | ((4 - 1) << 4);
const SELF_TEST: u32 = (1 << 2) | (1 << 3); // no ACK required, single filter

fn encode(id: u16, payload: &[u8]) -> BusResult<[u8; 11]> {
    if id > 0x7ff || payload.len() > 8 {
        return Err(BusError::InvalidConfig);
    }
    let mut b = [0; 11];
    b[0] = payload.len() as u8;
    b[1] = (id >> 3) as u8;
    b[2] = (id << 5) as u8;
    b[3..3 + payload.len()].copy_from_slice(payload);
    Ok(b)
}
fn decode(b: &[u8; 11]) -> BusResult<(u16, usize)> {
    let n = usize::from(b[0] & 15);
    if n > 8 || b[0] & 0xc0 != 0 {
        return Err(BusError::InvalidConfig);
    }
    Ok(((u16::from(b[1]) << 3) | u16::from(b[2] >> 5), n))
}
/// Send a single frame and return the received identifier and byte count.
/// No external transceiver is used. This mode cannot verify a physical CAN bus.
///
/// # Safety
/// Own the idle TWAI controller, matrix signal 123 and a free digital GPIO.
pub unsafe fn self_reception(
    pin: u8,
    id: u16,
    data: &[u8],
    rx: &mut [u8; 8],
) -> BusResult<(u16, usize)> {
    let frame = encode(id, data)?;
    let _route = LoopPad::new(pin, 1 << 19, 123, 123)?;
    write(BASE, SELF_TEST | 1);
    write(BASE + 0x10, 0);
    write(BASE + 0x7c, 1 << 8); // disable CLKOUT
    write(BASE + 0x18, BTR0);
    write(BASE + 0x1c, BTR1);
    for i in 0..4 {
        write(DATA + 4 * i, 0);
        write(DATA + 16 + 4 * i, 0xff);
    }
    write(BASE, SELF_TEST);
    let start = soc_esp32s2::micros();
    while read(STATUS) & 4 == 0 {
        if soc_esp32s2::micros() - start > 20_000 {
            return Err(BusError::Timeout);
        }
    }
    for (i, v) in frame.into_iter().enumerate() {
        write(DATA + 4 * i, u32::from(v));
    }
    write(CMD, 0x12); // self-reception request + single shot
    while read(STATUS) & 1 == 0 {
        if soc_esp32s2::micros() - start > 20_000 {
            return Err(BusError::Timeout);
        }
    }
    let received = core::array::from_fn(|i| read(DATA + 4 * i) as u8);
    write(CMD, 4); // release RX buffer
    let (id, len) = decode(&received)?;
    rx[..len].copy_from_slice(&received[3..3 + len]);
    Ok((id, len))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn s2_prescaler_uses_fourteen_bits() {
        assert_eq!((BTR0, BTR1), (0x800f, 0x3e));
    }
    #[test]
    fn standard_identifiers_and_payload_bounds() {
        for id in 0..=0x7ff {
            let b = encode(id, &[0xa5; 8]).unwrap();
            assert_eq!(decode(&b), Ok((id, 8)));
            assert_eq!(b[3..], [0xa5; 8]);
        }
        assert!(encode(0x800, &[]).is_err());
        assert!(encode(1, &[0; 9]).is_err());
        for header in [9, 15, 0x40, 0x80] {
            let mut b = [0; 11];
            b[0] = header;
            assert!(decode(&b).is_err());
        }
    }
}
