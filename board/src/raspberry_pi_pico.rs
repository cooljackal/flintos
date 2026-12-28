// SPDX-License-Identifier: Apache-2.0

//! Raspberry Pi Pico board manifest.

use soc_rp2040 as soc;

pub use crate::wio_rp2040_mini::{
    ADC_EXTERNAL_HIGH_GPIO, CONSOLE_UART, DMA_POOL_BYTES, EXPANSION_I2C, EXPANSION_SPI,
    FLASH_BYTES, NVS_PARTITION,
    GPIO_LOOPBACK_IN, GPIO_LOOPBACK_OUT,
    PIO_PORTS,
    HAS_BT, HAS_WIFI, LOOPBACK_AUX_GPIOS, LOOPBACK_SCRATCH_GPIO, PHY_MAX_TX_POWER_DBM,
    I2C_SELFTEST_MASTER, I2C_SELFTEST_SLAVE, PWM_LOOPBACK_OUT, SELFTEST_UART, SPI_SELFTEST,
    TARGET_BUSES, TARGET_DEVICES, TARGET_PERIPHERALS, TARGET_SERVICES, TICK_PERIOD_US,
};

pub const BOARD_NAME: &str = "Raspberry Pi Pico";
pub const USER_LED_GPIO: u8 = 25;
pub const USER_LED: soc::ctrl::GpioPort = soc::ctrl::GpioPort { pin: USER_LED_GPIO };

pub const BOARD: crate::Board = crate::Board {
    name: BOARD_NAME,
    rgb_led: None,
    grove: None,
    selftest: crate::SelftestPads {
        scratch: LOOPBACK_SCRATCH_GPIO,
        aux: LOOPBACK_AUX_GPIOS,
        spi_slave: None,
        pcnt: None,
        touch: None,
        mcpwm: None,
        adc_external_high: ADC_EXTERNAL_HIGH_GPIO,
    },
    console: crate::ConsolePins {
        tx: 0,
        rx: 1,
        baud: 115_200,
    },
};

/// External 3.3 V microSD socket on SPI0, active-low CS on GP17.
pub const SD_CS: soc::ctrl::GpioPort = soc::ctrl::GpioPort { pin: 17 };

/// Reserve the expansion SPI pins and a software-driven CS for the SD probe.
/// Keep the same card object across removal. The GPIO claim lasts until reset.
pub fn sd_slot() -> hal::Result<(rp2040_spi::Rp2040Spi, impl FnMut(bool) -> hal::bus::BusResult<()>)> {
    use hal::bus::{BusError, BusSpeed};
    use rp2040_gpio::{PinLevel, PinMode, Rp2040Pin};

    let mut port = EXPANSION_SPI;
    port.cfg.max_speed = BusSpeed::KHz(400);
    let spi = rp2040_spi::Rp2040Spi::open(&port)?;
    let cs = Rp2040Pin::open(&SD_CS)?;
    // Preload the output latch before enabling the driver.
    cs.write(PinLevel::High)?;
    cs.set_mode(PinMode::Output)?;
    Ok((spi, move |selected| {
        cs.write(if selected { PinLevel::Low } else { PinLevel::High })
            .map_err(|_| BusError::InvalidConfig)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sd_socket_uses_spi0_with_independent_active_low_select() {
        let port = EXPANSION_SPI;
        assert_eq!(port.ctrl, soc::ctrl::SpiCtrl::Spi0);
        assert_eq!(port.cfg.mode, hal::bus::SpiMode::Mode0);
        assert_eq!((port.cfg.miso, SD_CS.pin, port.cfg.sck, port.cfg.mosi), (16, 17, 18, 19));
    }

    #[test]
    fn onboard_led_and_uart_match_the_pico_pinout() {
        assert_eq!(USER_LED.pin, 25);
        assert_eq!(CONSOLE_UART.ctrl, soc::ctrl::UartCtrl::Uart0);
        assert_eq!(SELFTEST_UART.ctrl, soc::ctrl::UartCtrl::Uart1);
        assert_eq!((GPIO_LOOPBACK_OUT.pin, GPIO_LOOPBACK_IN.pin), (2, 3));
    }
}
