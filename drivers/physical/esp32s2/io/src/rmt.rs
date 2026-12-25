// SPDX-License-Identifier: Apache-2.0
//! ESP32-S2 RMT. Channel 0 transmits and channel 1 can capture the same pad.
//! Register layout from ESP-IDF esp32s2 rmt_reg.h and rmt_ll.h.
use super::{loop_pad::LoopPad, read, write, BusError, BusResult};
const BASE: usize = 0x3f416000;
const RAM: usize = BASE + 0x400;
const TX: usize = BASE + 0x14;
const RX: usize = BASE + 0x1c;
const APB: u32 = 1 << 17;
const IDLE_LOW: u32 = 1 << 19;
const RX_OWNER: u32 = 1 << 5;
const DONE: u32 = (1 << 4) | 1;
const ERROR: u32 = (1 << 2) | (1 << 5);

fn encode((high, low): (u16, u16)) -> BusResult<u32> {
    if !(1..=32767).contains(&high) || !(1..=32767).contains(&low) {
        return Err(BusError::InvalidConfig);
    }
    Ok(u32::from(high) | 0x8000 | (u32::from(low) << 16))
}

/// Send 1–63 high/low pairs in microseconds at 80 MHz APB. Optionally
/// capture raw pairs on the same pin. RX ends on a 2 ms idle interval,
/// so the last low duration is unspecified. Bit 15 of each half is level.
///
/// # Safety
/// Own the entire RMT block, channel 1 input route and a free output pad.
pub unsafe fn transmit(
    pin: u8,
    pulses: &[(u16, u16)],
    capture: Option<&mut [u32]>,
) -> BusResult<()> {
    if !(1..=63).contains(&pulses.len())
        || capture
            .as_ref()
            .is_some_and(|buf| buf.len() != pulses.len())
    {
        return Err(BusError::InvalidConfig);
    }
    let mut timeout = 10000u64;
    for &(hi, lo) in pulses {
        encode((hi, lo))?;
        if capture.is_some() && (hi >= 2000 || lo >= 2000) {
            return Err(BusError::InvalidConfig);
        }
        timeout += u64::from(hi) + u64::from(lo);
    }
    let _route = LoopPad::new(pin, 1 << 9, 87, 84)?;
    write(BASE + 0x80, (1 << 31) | (1 << 4) | (1 << 2) | 1);
    write(TX - 4, (1 << 24) | 80);
    write(TX, APB | IDLE_LOW | 8);
    write(TX, APB | IDLE_LOW);
    for (i, &pulse) in pulses.iter().enumerate() {
        write(RAM + 4 * i, encode(pulse)?);
    }
    write(RAM + 4 * pulses.len(), 0);
    write(BASE + 0x5c, u32::MAX);
    let mask = if capture.is_some() {
        write(RX - 4, (1 << 24) | (2000 << 8) | 80);
        write(RX, APB | 4);
        for i in 0..pulses.len() {
            write(RAM + 256 + 4 * i, 0);
        }
        write(RX, APB | RX_OWNER);
        write(RX, APB | RX_OWNER | 2);
        DONE
    } else {
        1
    };
    write(TX, APB | IDLE_LOW | 1);
    let start = soc_esp32s2::micros();
    loop {
        let status = read(BASE + 0x50);
        if status & ERROR != 0 {
            return Err(BusError::DmaError);
        }
        if status & mask == mask {
            break;
        }
        if soc_esp32s2::micros() - start > timeout {
            return Err(BusError::Timeout);
        }
    }
    if let Some(buf) = capture {
        write(RX, APB);
        for (i, v) in buf.iter_mut().enumerate() {
            *v = read(RAM + 256 + 4 * i);
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pulse_fields_do_not_alias_level_or_end_marker() {
        assert_eq!(encode((1, 32767)), Ok(0x7fff8001));
        assert_eq!(encode((32767, 1)), Ok(0x1ffff));
        for pair in [(0, 1), (1, 0), (32768, 1), (1, 32768)] {
            assert_eq!(encode(pair), Err(BusError::InvalidConfig));
        }
    }
}
