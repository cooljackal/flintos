// SPDX-License-Identifier: Apache-2.0
//! Original StickC microphone. Measure levels only, never export raw audio.
use super::{Esp32Gpio, PinMode};
use esp32_i2s::{I2sError, PdmRx, PdmStorage};
use hal::bus::{BusError, BusResult};

const CLK: u8 = 0;
const DATA: u8 = 34;
fn power(on: bool) -> BusResult<()> {
    let port = crate::pmic_bus().map_err(|_| BusError::DeviceNotResponding)?;
    let device = port.device(axp192::ADDR);
    let pmic = axp192::Axp192::new(&device);
    for _ in 0..2 {
        match pmic.gpio0_ldo_2v8(on) {
            Ok(()) => return Ok(()),
            Err(axp192::AxpError::Bus(BusError::Timeout)) => continue,
            Err(axp192::AxpError::Bus(e)) => return Err(e),
            Err(_) => return Err(BusError::InvalidConfig),
        }
    }
    Err(BusError::Timeout)
}

// Ignore converter settling. Keep both edge slots visible to diagnose
// wiring and use signed samples so a zero crossing is not a full-scale peak.
fn spans(words: &[u32]) -> [u16; 2] {
    let mut low = [i16::MAX; 2];
    let mut high = [i16::MIN; 2];
    for &w in words {
        for (i, v) in [w as i16, (w >> 16) as i16].into_iter().enumerate() {
            low[i] = low[i].min(v);
            high[i] = high[i].max(v);
        }
    }
    if words.is_empty() {
        return [0; 2];
    }
    [high[0].abs_diff(low[0]), high[1].abs_diff(low[1])]
}

/// Sample 32 short blocks and report peak-to-peak counts. GPIO0 is
/// shared with the HAT connector and must be free of external wiring.
pub fn measure(mut report: impl FnMut(usize, [u16; 2])) -> BusResult<()> {
    static BUSY: api::CsCell<bool> = api::CsCell::new(false);
    static mut STORAGE: PdmStorage = PdmStorage::empty();
    if BUSY.with(|v| core::mem::replace(v, true)) {
        return Err(BusError::Busy);
    }
    let result = (|| {
        power(true)?;
        api::task::sleep_ms(30);
        Esp32Gpio::instance().set_mode(CLK, PinMode::Input)?;
        // SAFETY: BUSY excludes other uses of this static buffer until
        // the driver has stopped DMA and dropped its exclusive reference.
        let mut rx = unsafe { PdmRx::new(CLK, DATA, &mut *core::ptr::addr_of_mut!(STORAGE))? };
        for i in 0..33 {
            let words = rx.capture().map_err(|e| match e {
                I2sError::Timeout => BusError::Timeout,
                _ => BusError::DmaError,
            })?;
            if i != 0 {
                report(i, spans(&words[128..]));
            }
        }
        Ok(())
    })();
    let off = power(false);
    BUSY.with(|v| *v = false);
    result.and(off)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spans_are_signed_and_independent() {
        assert_eq!(spans(&[]), [0, 0]);
        assert_eq!(spans(&[0xfffe_7fff, 0x0001_8000]), [65535, 3]);
        assert_eq!(spans(&[0xffff_0123; 64]), [0, 0]);
        assert_eq!((CLK, DATA), (0, 34));
    }
}
