// SPDX-License-Identifier: Apache-2.0
//! AXP192 GPIO2 releases the NS4168 CTRL pull-up on the Core2.

use super::{SPEAKER_BCK, SPEAKER_DATA, SPEAKER_WS};
use axp192::{Axp192, AxpError};
use esp32_i2s::{I2sTx, TxStorage};
use hal::bus::{BusError, BusResult};

pub struct Speaker(I2sTx);

fn gate(pmic: &Axp192<'_>, on: bool) -> BusResult<()> {
    // Both the mode write and its readback are idempotent. The ESP32 I2C
    // driver resets its controller on timeout. Retry the complete pair once,
    // including when muting, without ever restarting the audio transfer.
    retry_timeout(|| {
        match pmic
            .set_gpio2_floating(on)
            .and_then(|()| pmic.gpio2_matches(on))
        {
            Ok(true) => Ok(()),
            Err(AxpError::Bus(e)) => Err(e),
            _ => Err(BusError::InvalidConfig),
        }
    })
}

fn retry_timeout(mut f: impl FnMut() -> BusResult<()>) -> BusResult<()> {
    match f() {
        Err(BusError::Timeout) => f(),
        result => result,
    }
}

/// Claim I2S0 and its output pins once per boot. Use from task context.
pub fn speaker() -> BusResult<Speaker> {
    static TAKEN: api::CsCell<bool> = api::CsCell::new(false);
    static mut AUDIO: TxStorage = TxStorage::empty();
    let port = crate::pmic_bus().map_err(|_| BusError::DeviceNotResponding)?;
    let device = port.device(axp192::ADDR);
    if TAKEN.with(|v| core::mem::replace(v, true)) {
        return Err(BusError::Busy);
    }
    let result = gate(&Axp192::new(&device), false).and_then(|()| {
        // TAKEN grants the single owner access to the fixed internal DRAM
        // storage and the Core2's dedicated I2S0 pins for the rest of this boot.
        let tx = unsafe {
            I2sTx::new(
                SPEAKER_BCK,
                SPEAKER_WS,
                SPEAKER_DATA,
                &mut *core::ptr::addr_of_mut!(AUDIO),
            )?
        };
        Ok(Speaker(tx))
    });
    if result.is_err() {
        TAKEN.with(|v| *v = false);
    }
    result
}

impl Speaker {
    /// Play 1..=256 mono i16 samples at 32 kHz, repeated 1..=32 times.
    /// Sleeps between status checks and always attempts to mute on exit.
    pub fn play(&mut self, pcm: &[i16], repeats: usize) -> BusResult<()> {
        let port = crate::pmic_bus().map_err(|_| BusError::DeviceNotResponding)?;
        let device = port.device(axp192::ADDR);
        let pmic = Axp192::new(&device);
        let result = (|| {
            gate(&pmic, true)?;
            api::task::sleep_ms(10);
            self.0.start(pcm, repeats)?;
            for _ in 0..350 {
                if self.0.finished()? {
                    return Ok(());
                }
                api::task::sleep_ms(1);
            }
            Err(BusError::Timeout)
        })();
        self.0.stop();
        result.and(gate(&pmic, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hal::pinmux::Signal;
    use soc_esp32::gpio_matrix::signal_index;
    #[test]
    fn amplifier_timeout_retry_is_bounded() {
        for (error, expected) in [(BusError::Timeout, 2), (BusError::Busy, 1)] {
            let mut calls = 0;
            assert_eq!(
                retry_timeout(|| {
                    calls += 1;
                    Err(error)
                }),
                Err(error)
            );
            assert_eq!(calls, expected);
        }
        let mut results = [Err(BusError::Timeout), Ok(())].into_iter();
        assert_eq!(retry_timeout(|| results.next().unwrap()), Ok(()));
    }

    #[test]
    fn core2_routes_i2s0_master_outputs() {
        assert_eq!((SPEAKER_BCK, SPEAKER_WS, SPEAKER_DATA), (12, 0, 2));
        assert_eq!(signal_index(Signal::I2sTxBck), Some(23));
        assert_eq!(signal_index(Signal::I2sTxWs), Some(25));
        assert_eq!(signal_index(Signal::I2sTxData), Some(163));
    }
}
