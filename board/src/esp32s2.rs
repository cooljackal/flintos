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
