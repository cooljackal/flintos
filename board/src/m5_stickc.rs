// SPDX-License-Identifier: Apache-2.0
//! M5Stack StickC, ESP32-PICO-D4. Internal wiring follows the StickC
//! pin map at https://docs.m5stack.com/en/core/StickC. The Plus2 uses
//! different power and GPIO wiring and must not use this manifest.
use hal::bus::*;
use soc_esp32::{addr, I2cCtrl, I2cPort};

pub const BOARD_NAME: &str = "M5Stack StickC";
pub const HAS_WIFI: bool = true;
pub const HAS_BT: bool = true;
pub const PHY_MAX_TX_POWER_DBM: i32 = 20;
pub const TICK_PERIOD_US: u32 = 1000;
pub const DMA_POOL_BYTES: usize = 12288;
pub const NVS_PARTITION: (u32, u32) = (0x9000, 0x6000);

// Do not borrow Grove or HAT pins for arbitrary loopbacks.
pub const ADC_EXTERNAL_HIGH_GPIO: Option<u8> = None;
pub const LOOPBACK_SCRATCH_GPIO: Option<u8> = None;
pub const LOOPBACK_AUX_GPIOS: Option<(u8, u8)> = None;
pub const SPI_SLAVE_LOOPBACK_GPIOS: Option<[u8; 4]> = None;
pub const PCNT_LOOPBACK_GPIO: Option<u8> = None;
pub const TOUCH_SELFTEST_GPIO: Option<u8> = None;
pub const MCPWM_SELFTEST_GPIOS: Option<[u8; 3]> = None;

const INTERNAL_I2C_SDA: u8 = 21;
const INTERNAL_I2C_SCL: u8 = 22;
const INTERNAL_I2C_PORT: I2cPort = I2cPort {
    ctrl: I2cCtrl::I2c0,
    cfg: I2cConfig {
        sda: INTERNAL_I2C_SDA,
        scl: INTERNAL_I2C_SCL,
        speed: BusSpeed::Fast400k,
    },
};

/// Physical bus drivers to instantiate at boot: the console UART and the
/// internal I2C bus the PMIC lives on.
pub const TARGET_BUSES: &[BusMapping] = &[
    BusMapping {
        name: "uart0",
        kind: BusKind::Uart,
        base_addr: addr::UART0_BASE,
        irq: addr::IRQ_UART0,
        dma_capable: true,
        dma_pool_bytes: 512,
        config: BusConfig::uart_8n1(
            crate::ESP32_CONSOLE.tx,
            crate::ESP32_CONSOLE.rx,
            crate::ESP32_CONSOLE.baud,
        ),
    },
    BusMapping {
        name: "i2c0",
        kind: BusKind::I2c,
        base_addr: addr::I2C0_BASE,
        irq: addr::IRQ_I2C0,
        dma_capable: false,
        dma_pool_bytes: 0,
        config: BusConfig::i2c(INTERNAL_I2C_SDA, INTERNAL_I2C_SCL, BusSpeed::Fast400k),
    },
];
pub const IMU_I2C_ADDR: u8 = 0x68;
pub const IMU_SDA_GPIO: u8 = INTERNAL_I2C_SDA;
pub const IMU_SCL_GPIO: u8 = INTERNAL_I2C_SCL;
pub fn rtc_bus() -> hal::Result<&'static i2c_bus::I2cController<esp32_i2c::Esp32I2c>> {
    crate::i2c_controller(&INTERNAL_I2C_PORT)
}

pub const TARGET_DEVICES: &[BusDevice] = &[
    BusDevice {
        name: "imu",
        logical_driver: "mpu6886",
        bus: "i2c0",
        cs_pin: None,
        bus_speed: BusSpeed::Fast400k,
    },
    BusDevice {
        name: "rtc",
        logical_driver: "bm8563",
        bus: "i2c0",
        cs_pin: None,
        bus_speed: BusSpeed::Fast400k,
    },
];
pub const TARGET_PERIPHERALS: &[PeripheralMapping] = &[PeripheralMapping {
    name: "gpio",
    base_addr: addr::GPIO_BASE,
    irq: addr::IRQ_GPIO,
    dma_capable: false,
    dma_pool_bytes: 0,
}];

pub const BOARD: crate::Board = crate::Board {
    name: BOARD_NAME,
    imu: Some(crate::I2cAttachment {
        port: INTERNAL_I2C_PORT,
        addr: IMU_I2C_ADDR,
    }),
    pmic: Some(crate::PmicAttachment {
        port: INTERNAL_I2C_PORT,
        addr: axp192::ADDR,

        // Do not change the power-on state of the display, microphone or
        // CPU supply just to read the motion sensor, clock and battery.
        rails: &[],
    }),
    touch: None,
    display: None,
    rgb_led: None,
    grove: Some(crate::GrovePort { sda: 32, scl: 33 }),
    selftest: crate::SelftestPads {
        scratch: LOOPBACK_SCRATCH_GPIO,
        aux: LOOPBACK_AUX_GPIOS,
        spi_slave: SPI_SLAVE_LOOPBACK_GPIOS,
        pcnt: PCNT_LOOPBACK_GPIO,
        touch: TOUCH_SELFTEST_GPIO,
        mcpwm: MCPWM_SELFTEST_GPIOS,
        adc_external_high: ADC_EXTERNAL_HIGH_GPIO,
    },
    console: crate::ESP32_CONSOLE,
};

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn onboard_devices_share_i2c_without_switching_power_rails() {
        let pmic = BOARD.pmic.unwrap();
        let imu = BOARD.imu.unwrap();
        assert_eq!(pmic.addr, 0x34);
        assert_eq!(imu.addr, 0x68);
        assert!(pmic.rails.is_empty());
        for port in [imu.port, pmic.port] {
            assert_eq!((port.cfg.sda, port.cfg.scl), (21, 22));
            assert!(matches!(port.ctrl, I2cCtrl::I2c0));
        }
        let grove = BOARD.grove.unwrap();
        assert_eq!((grove.sda, grove.scl), (32, 33));
        assert!(BOARD.selftest.scratch.is_none());
    }
}
