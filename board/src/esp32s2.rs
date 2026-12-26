// SPDX-License-Identifier: Apache-2.0
//! Generic 4 MiB ESP32-S2 with UART0 on the default pins.
/// The espflash default NVS partition, between the table and PHY data.
pub const NVS_PARTITION: (u32, u32) = (0x9000, 0x6000);
pub const TICK_PERIOD_US: u32 = 1000;
pub const BOARD: crate::Board = crate::Board {
    name: BOARD_NAME,
    rgb_led: None,
    grove: None,
    console: crate::ConsolePins {
        tx: 43,
        rx: 44,
        baud: 115200,
    },
    selftest: crate::SelftestPads {
        scratch: None,
        aux: None,
        spi_slave: None,
        pcnt: None,
        touch: None,
        mcpwm: None,
        adc_external_high: None,
    },
};
pub fn console_init() -> bool {
    true
}
pub fn console() -> Option<&'static dyn hal::stream::ByteStream> {
    #[cfg(target_os = "none")]
    {
        Some(&esp32s2_uart::CONSOLE)
    }
    #[cfg(not(target_os = "none"))]
    {
        None
    }
}

use hal::bus::{BusConfig, BusDevice, BusKind, BusMapping, PeripheralMapping};
pub const HAS_WIFI: bool = true;
pub const HAS_BT: bool = false;
pub const PHY_MAX_TX_POWER_DBM: i32 = 20;
pub const BOARD_NAME: &str = "ESP32-S2";
pub const TARGET_BUSES: &[BusMapping] = &[BusMapping {
    name: "uart0",
    kind: BusKind::Uart,
    base_addr: 0x3f400000,
    irq: 37,
    dma_capable: false,
    dma_pool_bytes: 0,
    config: BusConfig::uart_8n1(43, 44, 115200),
}];
pub const TARGET_DEVICES: &[BusDevice] = &[];
pub const TARGET_PERIPHERALS: &[PeripheralMapping] = &[];

// GPIO1 is reserved only by these stand-alone examples. Leave it open.
// Both drivers keep the pin for the image lifetime.
pub const PWM_EXAMPLE: Option<(u8, u8)> = Some((1, 10));
pub const SPI_LOOPBACK_PIN: Option<u8> = Some(1);
static PAD: api::CsCell<bool> = api::CsCell::new(false);

fn claim_pad(pin: u8) -> hal::Result<esp32s2_io::Pin> {
    if pin != 1 {
        return Err(hal::Error::Other("expected S2 example pad"));
    }
    let pad = esp32s2_io::Pin::new(pin)?;
    if PAD.with(|taken| core::mem::replace(taken, true)) {
        return Err(hal::Error::Other("S2 example pad already in use"));
    }
    Ok(pad)
}

pub fn uart_loopback() -> hal::Result<&'static dyn hal::stream::ByteStream> {
    static PORT: api::Once<esp32s2_uart::Port> = api::Once::new();
    // UART1 is dedicated to internal loopback, with no pad routing.
    if let Some(port) = PORT.get() {
        return Ok(port);
    }
    let port = PORT.get_or_try_init(|| unsafe {
        esp32s2_uart::Port::uart1(115200, true).ok_or(hal::Error::Other("UART1 setup"))
    })?;
    Ok(port)
}

type LoopbackBus = spi_bus::SpiBus<esp32s2_io::spi::Spi>;
static SPI: api::Once<LoopbackBus> = api::Once::new();

pub fn loopback_spi() -> hal::Result<&'static LoopbackBus> {
    if let Some(bus) = SPI.get() {
        return Ok(bus);
    }
    SPI.get_or_try_init(|| {
        let pad = claim_pad(1)?;
        // SPI2 has no other owner. Route both data signals before
        // publishing the bus. Its clock stays internal.
        unsafe {
            let spi = esp32s2_io::spi::Spi::start();
            pad.route(Some(110), false, false)?;
            pad.connect_input(109);
            Ok(spi_bus::SpiBus::new(spi))
        }
    })
}

pub fn fold_spi_loopback() -> hal::Result<()> {
    loopback_spi().map(|_| ())
}

pub struct PwmChannel(api::CsCell<esp32s2_io::pwm::Pwm>);
impl PwmChannel {
    pub fn set_percent(&self, pct: u8) -> Option<()> {
        self.0.with(|p| p.set(pwm_duty_for_percent(pct, 10)).ok())
    }
    pub fn duty(&self) -> u32 {
        self.0.with(|p| p.duty())
    }
}

pub fn pwm(pin: u8, hz: u32, bits: u8) -> hal::Result<PwmChannel> {
    pwm_divider_for(hz, bits).ok_or(hal::Error::Other("unsupported PWM timing"))?;
    let pad = claim_pad(pin)?;
    // Only this owner can start LEDC timer and channel zero.
    unsafe {
        let timer = esp32s2_io::pwm::Pwm::start(hz)?;
        pad.route(Some(79), false, false)?;
        Ok(PwmChannel(api::CsCell::new(timer)))
    }
}

pub fn read_pwm_pin(pin: u8) -> bool {
    pin == 1 && esp32s2_io::Pin::new(pin).is_ok_and(|pad| pad.high())
}

pub fn pwm_divider_for(hz: u32, bits: u8) -> Option<u32> {
    if bits != 10 {
        return None;
    }
    esp32s2_io::pwm::divider_for(hz)
}
pub fn pwm_freq_for(div: u32, bits: u8) -> u32 {
    if bits != 10 || div == 0 {
        return 0;
    }
    20_000_000 / div
}
pub fn pwm_duty_for_percent(pct: u8, bits: u8) -> u32 {
    if bits != 10 {
        return 0;
    }
    (u32::from(pct.min(100)) * 1024 + 50) / 100
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn example_timing_matches_ten_bit_timer() {
        let div = pwm_divider_for(5000, 10).unwrap();
        assert_eq!(pwm_freq_for(div, 10), 5000);
        assert_eq!(pwm_divider_for(5000, 13), None);
        assert_eq!(pwm_divider_for(0, 10), None);
        assert_eq!(pwm_duty_for_percent(25, 10), 256);
        assert_eq!(pwm_duty_for_percent(100, 10), 1024);
        assert!(console().is_none());
    }
}
