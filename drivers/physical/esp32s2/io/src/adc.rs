// SPDX-License-Identifier: Apache-2.0
//! Raw 13-bit RTC conversions with 0 dB on ADC1 (GPIO1–10) and 11 dB on ADC2 (GPIO11–20).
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

#[derive(Clone, Copy)]
struct Unit {
    base: usize,
    trim: u32,
    ground: u8,
}
fn channel(pin: u8) -> BusResult<(Unit, u8)> {
    match pin {
        1..=10 => Ok((
            Unit {
                base: SENS,
                trim: 0,
                ground: 1 << 5,
            },
            pin - 1,
        )),
        11..=20 => Ok((
            Unit {
                base: SENS + 0x24,
                trim: 3,
                ground: 1 << 7,
            },
            pin - 11,
        )),
        _ => Err(BusError::InvalidConfig),
    }
}
impl Unit {
    fn decode(self, raw: u32) -> BusResult<u16> {
        // adc_ll_rtc_output_data_t reserves bit 13. ADC2 flags a lost grant in 15:14.
        if self.base != SENS && raw & (3 << 14) != 0 {
            return Err(BusError::Busy);
        }
        Ok((raw & 8191) as u16)
    }
}

/// # Safety
/// Exclusively own the ADC, analog I2C bus, RTC mux and pad during the conversion.
/// Keep Wi-Fi, USB and external crystal functions off on the selected pad.
/// Only use test bias on unconnected pads.
pub unsafe fn sample(pin: u8, bias: Bias) -> BusResult<u16> {
    let (unit, ch) = channel(pin)?;
    let base = unit.base;
    let attenuation = if base == SENS { 0 } else { 3 };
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
        base,
        base + 0x10,
        base + 0x14,
        base + 12,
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
    // RTC_CLKGATE_EN in MEAS1_CTRL1 gates both RTC converters.
    write(SENS + 8, saved[1] | (1 << 23));
    write(SENS + 0x3c, saved[2] | (3 << 29));
    let invert = if base == SENS { 28 } else { 29 };
    write(
        base,
        (saved[3] & !((1 << invert) | 255)) | if base == SENS { 2 } else { 1 },
    );
    write(base + 0x10, saved[4] & !(1 << 31));
    write(
        base + 0x14,
        (saved[5] & !(3 << (2 * ch))) | (attenuation << (2 * ch)),
    );
    let ctrl = (1 << 31) | (1 << 18) | (1 << (19 + ch));
    write(base + 12, ctrl);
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
    let result = unit.calibrated(ctrl, bias, attenuation);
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
impl Unit {
    fn calibrated(self, ctrl: u32, bias: Bias, attenuation: u32) -> BusResult<u16> {
        let base = self.base;
        let r = self.trim;
        let old = [
            analog(r, None)?,
            analog(r + 1, None)?,
            analog(r + 2, None)?,
            analog(7, None)?,
        ];
        let offset = |code: u16| -> BusResult<()> {
            analog(r + 1, Some((old[1] & 0xf0) | (code >> 8) as u8))?;
            analog(r, Some(code as u8))?;
            Ok(())
        };
        let result = (|| {
            // Find the zero crossing with the internal ground switch closed.
            let ground = (1 << 31) | (1 << 18);
            write(base + 0x14, (read(base + 0x14) & !3) | attenuation);
            write(base + 12, ground);
            analog(r + 2, Some((old[2] & !0x70) | 0x40))?;
            analog(7, Some(old[3] | self.ground))?;
            let mut codes = [0u16; 3];
            for code in &mut codes {
                let (mut lo, mut hi) = (0, 4095);
                while hi - lo > 1 {
                    let mid = (hi + lo) / 2;
                    offset(mid)?;
                    if self.convert(ground)? == 0 {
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
                analog(7, Some(old[3] & !self.ground))?;
            }
            let ctrl = if matches!(bias, Bias::Ground) {
                ground
            } else {
                ctrl
            };
            // Discard the first samples after switching from the reference.
            for _ in 0..4 {
                self.convert(ctrl)?;
            }
            self.convert(ctrl)
        })();

        for (r, v) in [r, r + 1, r + 2, 7].into_iter().zip(old) {
            analog(r, Some(v))?;
        }
        result
    }
    fn convert(self, ctrl: u32) -> BusResult<u16> {
        let base = self.base;
        write(base + 12, ctrl);
        if base != SENS || (0..10000).any(|_| read(SENS + 0x40) & (255 << 22) == 0) {
            write(base + 12, ctrl | (1 << 17));
            for _ in 0..10000 {
                let v = read(base + 12);
                if v & (1 << 16) != 0 {
                    return self.decode(v);
                }
            }
        }
        Err(BusError::Timeout)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_banks_have_ten_channels_and_independent_trim() {
        for pin in 1..=20 {
            let (u, ch) = channel(pin).unwrap();
            assert_eq!(ch, (pin - 1) % 10);
            assert_eq!(
                (u.trim, u.ground),
                if pin <= 10 { (0, 32) } else { (3, 128) }
            );
        }
        assert!(channel(0).is_err() && channel(21).is_err());
    }
    #[test]
    fn reject_interrupted_adc2_conversions() {
        let u = channel(17).unwrap().0;
        for flag in 1..=3 {
            assert_eq!(u.decode((flag << 14) | 123), Err(BusError::Busy));
        }
        assert_eq!(u.decode(0x13fff), Ok(8191));
    }
}
