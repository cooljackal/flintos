// SPDX-License-Identifier: Apache-2.0
//! Finite I2S0 PDM RX blocks. ESP-IDF i2s_calculate_pdm_rx_clock and
//! i2s_hal_rx_set_pdm_mode_default use a BCK divider of 8 and 64x decimation.
use super::*;
use hal::bus::BusError;

const PDM_CONF: u32 = I2S0_BASE + 0xb4;
const RX_PDM: u32 = (1 << 1) | (1 << 3); // RX_PDM_EN and PDM2PCM_CONV_EN
                                         // 160 MHz / (19 + 17/32) / 8 = 1.024 MHz = 64 * 16 kHz.
const CLOCK: u32 = CLKM_CLK_EN | (32 << CLKM_DIV_A_SHIFT) | (17 << 8) | 19;
const FRAMES: usize = 768;

pub struct PdmStorage {
    samples: [u32; FRAMES],
    desc: [Descriptor; 1],
}
impl PdmStorage {
    pub const fn empty() -> Self {
        Self {
            samples: [0; FRAMES],
            desc: [Descriptor::zeroed()],
        }
    }
}
pub struct PdmRx {
    storage: &'static mut PdmStorage,
    clock: u8,
}
impl PdmRx {
    /// Claim the receiver. GPIO0 on the StickC is also a HAT pin.
    /// # Safety
    /// The caller owns I2S0, DMA and both pins exclusively for this lifetime.
    pub unsafe fn new(clock: u8, data: u8, storage: &'static mut PdmStorage) -> BusResult<Self> {
        if clock == data {
            return Err(BusError::InvalidConfig);
        }
        let mux = Esp32PinMux::new();
        mux.can_route(Signal::I2sRxWs, clock)?;
        mux.can_route(Signal::I2sRxData, data)?;
        dport::enable(dport::ClockBit::I2S0);
        write(CONF, 0);
        pulse(CONF, CONF_RX_RESET | CONF_RX_FIFO_RESET);
        pulse(LC_CONF, LC_IN_RST | LC_AHBM_FIFO_RST | LC_AHBM_RST);
        write(CONF2, 0);
        write(CLKM_CONF, CLOCK);
        write(SAMPLE_RATE_CONF, SAMPLE_RATE_16BIT_BCK8);
        write(CONF_CHAN, 0);
        write(
            FIFO_CONF,
            FIFO_DSCR_EN | FIFO_RX_MOD_FORCE_EN | FIFO_DATA_NUM,
        );
        write(PDM_CONF, RX_PDM);
        mux.route(Signal::I2sRxData, data, PinConfig::PUSH_PULL)?;
        mux.route(Signal::I2sRxWs, clock, PinConfig::PUSH_PULL)?;
        Ok(Self { storage, clock })
    }

    /// Return the two signed 16-bit slots packed into each word.
    pub fn capture(&mut self) -> Result<&[u32], I2sError> {
        let buf = &mut self.storage.samples;
        let ds = &mut self.storage.desc;
        let bytes = core::mem::size_of_val(buf) as u32;
        // SAFETY: both slices are exclusive internal storage and outlive this transfer.
        let head = unsafe { build_chain(ds, buf.as_mut_ptr() as u32, bytes, Direction::Receive) }
            .map_err(|_| I2sError::BadBuffer)?;
        // SAFETY: Static, checked DMA memory, no CPU access during transfer.
        // Reset the input link on both success and timeout before reuse.
        unsafe {
            pulse(CONF, CONF_RX_FIFO_RESET);
            pulse(LC_CONF, LC_IN_RST);
            write(INT_CLR, INT_IN_SUC_EOF);
            write(RXEOF_NUM, FRAMES as u32);
            sync_for_device();
            write(IN_LINK, link_addr(head) | LINK_START);
            set(CONF, CONF_RX_START);
            let done = poll::until_us(EOF_TIMEOUT_US, || read(INT_RAW) & INT_IN_SUC_EOF != 0);
            clear(CONF, CONF_RX_START);
            set(IN_LINK, LINK_STOP);
            pulse(LC_CONF, LC_IN_RST);
            sync_for_device();
            if done.is_err() {
                return Err(I2sError::Timeout);
            }
        }
        if received_len(ds) != bytes {
            return Err(I2sError::BadBuffer);
        }
        Ok(buf)
    }
}
impl Drop for PdmRx {
    fn drop(&mut self) {
        // SAFETY: the link is stopped and these pads are still exclusive.
        unsafe {
            clear(CONF, CONF_RX_START);
            write(PDM_CONF, 0);
            let _ = soc_esp32::gpio_matrix::connect_output(
                self.clock,
                soc_esp32::gpio_matrix::SIG_GPIO_OUT,
                false,
                false,
            );
        }
        self.storage.samples.fill(0);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pdm_clock_is_64_times_the_sample_rate() {
        let a = (CLOCK >> 14) & 63;
        let b = (CLOCK >> 8) & 63;
        let div = (CLOCK & 255) * a + b;
        let bck = (SAMPLE_RATE_16BIT_BCK8 >> RX_BCK_DIV_SHIFT) & 63;
        assert_eq!(
            160_000_000u64 * a as u64,
            16_000 * 64 * div as u64 * bck as u64
        );
        assert_eq!(
            soc_esp32::gpio_matrix::signal_index(Signal::I2sRxWs),
            Some(28)
        );
        assert_eq!(
            soc_esp32::gpio_matrix::signal_index(Signal::I2sRxData),
            Some(155)
        );
    }
}
