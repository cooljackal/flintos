// SPDX-License-Identifier: Apache-2.0
//! ADC1 raw 13-bit RTC conversions at 0 dB, GPIO1 through GPIO10.
//! No voltage calibration. See ESP-IDF adc_ll.h and adc_hal_conf.h.
use super::{read, write, BusError, BusResult};
const SENS: usize = 0x3f408800;
const RTC: usize = 0x3f408400;
#[derive(Clone, Copy)]
pub enum Bias {
    Ground,
    Floating,
    WeakUp,
    WeakDown,
}

/// # Safety
/// Exclusively own the ADC, analog I2C bus, RTC mux and pad during the conversion.
/// Only use test bias on unconnected pads.
pub unsafe fn sample(pin: u8, bias: Bias) -> BusResult<u16> {
    if !(1..=10).contains(&pin) {
        return Err(BusError::InvalidConfig);
    }
    if read(RTC + 12) & (1 << (10 + pin)) != 0 {
        return Err(BusError::Busy);
    }
    let pad = RTC + 0x84 + 4 * usize::from(pin);
    let gate = read(SENS + 0x144);
    write(SENS + 0x144, gate | (1 << 31));
    let regs = [
        pad,
        SENS + 8,
        SENS + 0x3c,
        SENS,
        SENS + 0x10,
        SENS + 0x14,
        SENS + 12,
    ];
    let saved = regs.map(read);
    let pull = match bias {
        Bias::WeakUp => 1 << 27,
        Bias::WeakDown => 1 << 28,
        Bias::Ground | Bias::Floating => 0,
    };
    write(
        pad,
        (saved[0] & !((3 << 27) | (7 << 17) | (1 << 13))) | (1 << 19) | pull,
    );
    write(SENS + 8, saved[1] | (1 << 23));
    write(SENS + 0x3c, saved[2] | (3 << 29));
    write(SENS, (saved[3] & !((1 << 28) | 255)) | 2);
    write(SENS + 0x10, saved[4] & !(1 << 31));
    write(SENS + 0x14, saved[5] & !(3 << (2 * (pin - 1))));
    let ctrl = (1 << 31) | (1 << 18) | (1 << (18 + pin));
    write(SENS + 12, ctrl);
    let t = soc_esp32s2::micros();
    let settle = if matches!(bias, Bias::Floating) {
        100
    } else {
        2000
    };
    while soc_esp32s2::micros() - t < settle {}
    let analog = [0x3f408034, 0x6000e044, 0x6000e048, 0x3f426090];
    let prev = analog.map(read);
    write(analog[0], (prev[0] & !(1 << 21)) | (1 << 22));
    // S2 uses the RTC analog controller (ESP-IDF regi2c_ctrl.c).
    write(analog[2], (prev[2] & !(0x1fff << 4)) | (0x1c40 << 4));
    write(analog[1], (prev[1] | (0x7fff << 8)) & !(1 << 18));
    write(analog[3], prev[3] | (1 << 18));
    let result = calibrated(ctrl, bias);
    for (a, v) in analog.into_iter().zip(prev).rev() {
        write(a, v)
    }
    for (addr, val) in regs.into_iter().zip(saved).rev() {
        write(addr, val)
    }
    write(SENS + 0x144, gate);
    result
}

fn analog(reg: u32, data: Option<u8>) -> BusResult<u8> {
    let port = 0x6000e000;
    write(
        port,
        0x69 | (reg << 8) | data.map_or(0, |v| (1 << 24) | (u32::from(v) << 16)),
    );
    for _ in 0..10000 {
        let status = read(port);
        if status & (1 << 25) == 0 {
            return Ok((status >> 16) as u8);
        }
    }
    Err(BusError::Timeout)
}
fn calibrated(ctrl: u32, bias: Bias) -> BusResult<u16> {
    let old = [
        analog(0, None)?,
        analog(1, None)?,
        analog(2, None)?,
        analog(7, None)?,
    ];
    let offset = |code: u16| -> BusResult<()> {
        analog(1, Some((old[1] & 0xf0) | (code >> 8) as u8))?;
        analog(0, Some(code as u8))?;
        Ok(())
    };
    let result = (|| {
        // Find the zero crossing with the internal ground switch closed.
        let ground = (1 << 31) | (1 << 18);
        write(SENS + 0x14, read(SENS + 0x14) & !3);
        write(SENS + 12, ground);
        analog(2, Some((old[2] & !0x70) | 0x40))?;
        analog(7, Some(old[3] | 32))?;
        let mut codes = [0u16; 3];
        for code in &mut codes {
            let (mut lo, mut hi) = (0, 4095);
            while hi - lo > 1 {
                let mid = (hi + lo) / 2;
                offset(mid)?;
                if convert(ground)? == 0 {
                    hi = mid
                } else {
                    lo = mid
                }
            }
            *code = hi;
        }
        codes.sort_unstable();
        offset(codes[1])?;
        if !matches!(bias, Bias::Ground) {
            analog(7, Some(old[3] & !32))?;
        }
        let ctrl = if matches!(bias, Bias::Ground) {
            ground
        } else {
            ctrl
        };
        // Discard the first samples after switching from the reference.
        for _ in 0..4 {
            convert(ctrl)?;
        }
        convert(ctrl)
    })();

    for (r, v) in [0, 1, 2, 7].into_iter().zip(old) {
        analog(r, Some(v))?;
    }
    result
}
fn convert(ctrl: u32) -> BusResult<u16> {
    write(SENS + 12, ctrl);
    if (0..10000).any(|_| read(SENS + 0x40) & (255 << 22) == 0) {
        write(SENS + 12, ctrl | (1 << 17));
        for _ in 0..10000 {
            let v = read(SENS + 12);
            if v & (1 << 16) != 0 {
                return Ok((v & 8191) as u16);
            }
        }
    }
    Err(BusError::Timeout)
}
