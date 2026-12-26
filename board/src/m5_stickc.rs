// SPDX-License-Identifier: Apache-2.0
//! M5Stack StickC, ESP32-PICO-D4. Internal wiring follows the StickC
//! pin map at https://docs.m5stack.com/en/core/StickC. The Plus2 uses
//! different power and GPIO wiring and must not use this manifest.
pub mod microphone;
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

// ST7735S is write-only. GPIO38 is an unconnected input for the
// full-duplex controller. No external HAT or Grove signal is driven.
const SPI: SpiConfig = SpiConfig {
    mosi: 15,
    miso: 38,
    sck: 13,
    max_speed: BusSpeed::MHz(10),
    mode: SpiMode::Mode0,
};
const RESET: u8 = 18;
pub fn panel_reset(asserted: bool) -> BusResult<()> {
    let gpio = Esp32Gpio::instance();
    gpio.write(
        RESET,
        if asserted {
            PinLevel::Low
        } else {
            PinLevel::High
        },
    )?;
    gpio.set_mode(RESET, PinMode::Output)
}

/// Physical bus drivers to instantiate at boot: the console UART and the
/// internal I2C bus plus the SPI display port.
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
    BusMapping {
        name: "spi3",
        kind: BusKind::Spi,
        base_addr: addr::SPI3_BASE,
        irq: addr::IRQ_SPI3,
        dma_capable: true,
        dma_pool_bytes: 8192,
        config: BusConfig::spi_mode0(SPI.mosi, SPI.miso, SPI.sck, SPI.max_speed),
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
    display: Some(crate::DisplayAttachment {
        panel: crate::Panel::St7735s,
        port: soc_esp32::SpiPort {
            ctrl: soc_esp32::SpiCtrl::Spi3,
            cfg: SPI,
        },
        dc: 23,
        cs: 5,
    }),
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

// GPIO10 is the active-low LED on the embedded-flash PICO-D4 StickC.
// This is not a general-purpose output on modules with external flash.
const LED: u8 = 10;
const IR: u8 = 9;

/// Open the original StickC emitter with 1 us envelope ticks and 38 kHz marks.
pub fn infrared() -> hal::Result<esp32_rmt::Rmt> {
    use hal::pinmux::PinConfig;
    let gpio = Esp32Gpio::instance();
    let mut tx = esp32_rmt::Rmt::on_pin(0, 80, IR, PinConfig::PUSH_PULL.with_input())?;
    route_emitter(IR)?;
    tx.enable_carrier(38_000, 33)?;
    gpio.set_mode(IR, PinMode::Output)?;
    Ok(tx)
}

// Both LEDs sink current. Invert the complete RMT waveform so idle is high.
// https://docs.m5stack.com/en/arduino/m5stickc/ir
fn route_emitter(pin: u8) -> BusResult<()> {
    use hal::pinmux::Signal;
    use soc_esp32::gpio_matrix;
    let signal = gpio_matrix::signal_index(Signal::PulseOut(0)).ok_or(BusError::InvalidConfig)?;
    // SAFETY: only the two onboard LED outputs are routed here.
    unsafe { gpio_matrix::connect_output(pin, signal, true, true) }
}

/// Temporarily mirror the carrier onto the red LED for electrical readback.
/// GPIO9 reads high even when driven low on the tested original StickC.
pub fn mirror_infrared(enable: bool) -> BusResult<()> {
    if enable {
        route_emitter(LED)
    } else {
        use soc_esp32::gpio_matrix;
        red_led(false)?;
        // SAFETY: restore the onboard red LED to ordinary GPIO output.
        unsafe { gpio_matrix::connect_output(LED, gpio_matrix::SIG_GPIO_OUT, false, false) }
    }
}

/// Count rising edges on the red LED mirror, independently of optical output.
///
/// # Safety
/// The caller must reserve PCNT unit 0 exclusively.
pub unsafe fn infrared_counter() -> BusResult<esp32_pcnt::PcntUnit> {
    use esp32_pcnt::{ChannelMode, Filter, PcntUnit};
    // SAFETY: the caller reserves unit 0.
    let unit = unsafe { PcntUnit::new(0, ChannelMode::UP_DOWN_ON_RISING, Filter::Off)? };
    unit.route_signal(LED)?;
    unit.route_control_level(true)?;
    Ok(unit)
}

pub fn mirror_idle() -> BusResult<bool> {
    Ok(Esp32Gpio::instance().read(LED)? == PinLevel::High)
}

const A: u8 = 37;
const B: u8 = 39;
use esp32_gpio::{Esp32Gpio, PinLevel, PinMode};

pub fn setup_controls() -> BusResult<()> {
    let gpio = Esp32Gpio::instance();
    gpio.set_mode(A, PinMode::Input)?;
    gpio.set_mode(B, PinMode::Input)?;
    gpio.write(LED, PinLevel::High)?;
    gpio.set_mode(LED, PinMode::Output)
}

fn led_level(on: bool) -> PinLevel {
    if on {
        PinLevel::Low
    } else {
        PinLevel::High
    }
}

pub fn red_led(on: bool) -> BusResult<()> {
    Esp32Gpio::instance().write(LED, led_level(on))
}

/// Front button, side button, LED pad, all active low. This reads the
/// physical input registers even for the LED output.
pub fn controls() -> BusResult<(bool, bool, bool)> {
    let gpio = Esp32Gpio::instance();
    Ok((
        gpio.read(A)? == PinLevel::Low,
        gpio.read(B)? == PinLevel::Low,
        gpio.read(LED)? == PinLevel::Low,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stickc_uses_the_small_display_and_dedicated_reset() {
        let lcd = BOARD.display.unwrap();
        assert_eq!(lcd.panel, crate::Panel::St7735s);
        assert_eq!(
            (lcd.port.cfg.mosi, lcd.port.cfg.sck, lcd.dc, lcd.cs, RESET),
            (15, 13, 23, 5, 18)
        );
    }

    #[test]
    fn controls_are_active_low_on_the_stickc_pads() {
        assert_eq!((IR, LED, A, B), (9, 10, 37, 39));
        assert_eq!(led_level(true), PinLevel::Low);
        assert_eq!(led_level(false), PinLevel::High);
    }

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
