// SPDX-License-Identifier: Apache-2.0

//! Bounded I2S0 playback. All descriptors point to the same stereo block.
//! The final link is null so a delayed task cannot leave a tone looping.

use super::*;
use hal::bus::BusError;
use soc_esp32::dma::reachable;

const TX_DONE: u32 = 1 << 16; // OUT_TOTAL_EOF
const TX_ERROR: u32 = 1 << 14; // OUT_DSCR_ERR
const STATE: u32 = I2S0_BASE + 0xbc;
const TX_IDLE: u32 = 1;
// 160 MHz / (19 + 17/32) / 8 / 32 bits per stereo frame = 32 kHz.
const CLOCK: u32 = CLKM_CLK_EN | (32 << CLKM_DIV_A_SHIFT) | (17 << 8) | 19;

/// Static, word-aligned storage in internal DRAM.
pub struct TxStorage {
    frames: [u32; 256],
    descriptors: [Descriptor; 32],
}

impl TxStorage {
    pub const fn empty() -> Self {
        Self {
            frames: [0; 256],
            descriptors: [Descriptor::zeroed(); 32],
        }
    }
}

pub struct I2sTx {
    storage: &'static mut TxStorage,
}

fn stereo(sample: i16) -> u32 {
    u32::from(sample as u16) * 0x10001
}

impl I2sTx {
    /// Route the three output signals after reset, with the amplifier muted.
    ///
    /// # Safety
    /// Caller must own I2S0, its DMA and all three pins exclusively.
    pub unsafe fn new(
        bck: u8,
        ws: u8,
        data: u8,
        storage: &'static mut TxStorage,
    ) -> BusResult<Self> {
        let mux = Esp32PinMux::new();
        if bck == ws || bck == data || ws == data {
            return Err(BusError::InvalidConfig);
        }
        let routes = [
            (Signal::I2sTxBck, bck),
            (Signal::I2sTxWs, ws),
            (Signal::I2sTxData, data),
        ];
        for (signal, pin) in routes {
            mux.can_route(signal, pin)?;
        }
        dport::enable(dport::ClockBit::I2S0);
        let mut tx = Self { storage };
        tx.stop();
        write(CONF, CONF_TX_MSB_SHIFT);
        write(CONF_CHAN, 0);
        write(CLKM_CONF, CLOCK);
        write(CONF2, 0);
        write(SAMPLE_RATE_CONF, SAMPLE_RATE_16BIT_BCK8);
        write(
            FIFO_CONF,
            FIFO_DSCR_EN | FIFO_TX_MOD_FORCE_EN | (FIFO_DATA_NUM << FIFO_TX_DATA_NUM_SHIFT),
        );
        for (signal, pin) in routes {
            mux.route(signal, pin, PinConfig::PUSH_PULL)?;
        }
        Ok(tx)
    }

    /// Play up to 256 mono samples at 32 kHz, repeated 1 to 32 times.
    /// Copies samples to both channels in DMA storage before returning.
    pub fn start(&mut self, pcm: &[i16], repeats: usize) -> BusResult<()> {
        if pcm.is_empty() || pcm.len() > 256 || !(1..=32).contains(&repeats) {
            return Err(BusError::InvalidConfig);
        }
        self.stop();
        for (word, &sample) in self.storage.frames.iter_mut().zip(pcm) {
            *word = stereo(sample);
        }
        let buf = self.storage.frames.as_ptr() as u32;
        let ds = &mut self.storage.descriptors;
        let head = ds.as_ptr() as u32;
        if !reachable(head) {
            return Err(BusError::DmaError);
        }
        for i in 0..repeats {
            let last = i + 1 == repeats;
            let next = if last {
                0
            } else {
                core::ptr::addr_of!(ds[i + 1]) as u32
            };
            let desc = Descriptor::tx(buf, pcm.len() as u32 * 4, last, next)
                .map_err(|_| BusError::DmaError)?;
            // The DMA engine can change owner bits between identical runs.
            unsafe {
                core::ptr::write_volatile(&mut ds[i], desc);
            }
        }
        sync_for_device();
        unsafe {
            write(OUT_LINK, link_addr(head) | LINK_START);
            set(CONF, CONF_TX_START);
        }
        Ok(())
    }

    /// Both the final descriptor and the serializer must have finished.
    pub fn finished(&self) -> BusResult<bool> {
        let status = unsafe { read(INT_RAW) };
        if status & TX_ERROR != 0 {
            return Err(BusError::DmaError);
        }
        Ok(status & TX_DONE != 0 && unsafe { read(STATE) } & TX_IDLE != 0)
    }

    pub fn stop(&mut self) {
        unsafe {
            clear(CONF, CONF_TX_START);
            set(OUT_LINK, LINK_STOP);
            pulse(CONF, CONF_TX_RESET | CONF_TX_FIFO_RESET);
            pulse(LC_CONF, LC_OUT_RST | LC_AHBM_FIFO_RST | LC_AHBM_RST);
            write(INT_CLR, TX_DONE | TX_ERROR);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_selects_32_khz_and_samples_fill_both_channels() {
        let div = (CLOCK & 255) * 32 + ((CLOCK >> 8) & 63);
        assert_eq!((CLOCK >> 14) & 63, 32);
        assert_eq!(
            160_000_000u64 * 32 / u64::from(div) / (SAMPLE_RATE_16BIT_BCK8 & 63) as u64 / 32,
            32000
        );
        assert_eq!(stereo(-32768), 0x80008000);
        assert_eq!(stereo(32767), 0x7fff7fff);
        assert_eq!(stereo(0), 0);
    }
}
