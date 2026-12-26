// SPDX-License-Identifier: Apache-2.0
//! StickC diagnostics. The optional microphone clock also drives HAT GPIO0.
#![no_std]
#![no_main]
use api::prelude::*;
use board::active::{controls, red_led, setup_controls};

kernel::flint_app!(main, abi = 2);

fn main() {
    Task::new("stickprobe", run)
        .stack(8192)
        .spawn()
        .expect("spawn");
}

fn run() {
    let ctrl = board::active::rtc_bus().expect("RTC bus");
    let rtc = ctrl.device(0x51);
    let bus = api::bus::BusHandle::from(&rtc);
    for _ in 0..3 {
        match bus.read_reg(2) {
            Ok(v) => api::log_info!(
                "RTC seconds BCD={:02x} low_voltage={}",
                v & 0x7f,
                v & 0x80 != 0
            ),
            Err(e) => api::log_error!("RTC read {:?}", e),
        }
        sleep_ms(1000);
    }
    panel();
    setup_controls().expect("StickC GPIO");
    for _ in 0..3 {
        for on in [true, false] {
            red_led(on).expect("LED drive");
            sleep_ms(250);
            if controls().expect("read GPIO").2 != on {
                red_led(false).expect("LED off");
                api::log_error!("LED pad readback failed");
                return;
            }
        }
    }
    api::log_info!("LED pad passed 3 cycles; press front A or side B");
    #[cfg(feature = "mic-test")]
    microphone();
    #[cfg(feature = "ir-test")]
    let mut infrared = {
        let mut tx = board::active::infrared().expect("IR transmitter");
        // SAFETY: this single task owns PCNT0 for the lifetime of the probe.
        let counter = unsafe { board::active::infrared_counter() }.expect("IR counter");
        let mut probe = move || {
            use board::rmt::Entry;
            const BURST: [Entry; 1] = [Entry::new(true, 4000, false, 1000)];
            let mut min = i16::MAX;
            let mut max = i16::MIN;
            let mut idle = true;
            board::active::mirror_infrared(true).expect("LED mirror");
            for _ in 0..4 {
                counter.clear();
                counter.resume();
                assert!(tx.transmit(&BURST));
                sleep_ms(10);
                let edges = counter.count();
                min = min.min(edges);
                max = max.max(edges);
                sleep_ms(30);
                counter.pause();
                idle &= counter.count() == edges && board::active::mirror_idle().expect("LED mirror");
            }
            board::active::mirror_infrared(false).expect("restore LED");
            // Keep the visible LED off during the camera check.
            for _ in 0..48 {
                assert!(tx.transmit(&BURST));
                sleep_ms(40);
            }
            // 4 ms at 38 kHz gives 152 rising edges, allowing a partial cycle.
            let pass = min >= 151 && max <= 153 && idle;
            api::log_info!("IR mirror={}..{} idle_high={} pass={}", min, max, idle, pass);
        };
        probe();
        probe
    };
    let mut last = None;
    loop {
        let (a, b, _) = controls().expect("buttons");
        sleep_ms(20);
        let (a2, b2, _) = controls().expect("buttons");
        if (a, b) == (a2, b2) && last != Some((a, b)) {
            red_led(a || b).expect("LED");
            api::log_info!("buttons pressed A={} B={}", a, b);
            #[cfg(feature = "mic-test")]
            if a && !last.is_some_and(|(before, _)| before) {
                microphone();
            }
            #[cfg(feature = "ir-test")]
            if b && !last.is_some_and(|(_, before)| before) {
                infrared();
            }
            last = Some((a, b));
        }
    }
}

#[cfg(feature = "mic-test")]
fn microphone() {
    let mut peaks = [[0u16; 2]; 32];
    let start = api::time::now_us();
    let result = board::active::microphone::measure(|i, v| peaks[i - 1] = v);
    api::log_info!(
        "mic result={:?} elapsed_us={}",
        result,
        api::time::now_us() - start
    );
    if result.is_ok() {
        for (i, group) in peaks.chunks_exact(4).enumerate() {
            let levels = core::array::from_fn::<_, 4, _>(|j| group[j][0].max(group[j][1]));
            api::log_info!("mic group={} spans={:?}", i, levels);
        }
    }
}

fn panel() {
    use api::display::DisplayInterface;
    use board::axp192::{self, Axp192, Rail};
    let ctrl = board::pmic_bus().expect("PMIC bus");
    let dev = ctrl.device(axp192::ADDR);
    let pmic = Axp192::new(&dev);
    // M5StickC AXP192.cpp sets both LDOs to 3 V. Only the probe powers
    // the panel. Never write the whole enable register or touch DCDC1.
    for rail in [Rail::Ldo3, Rail::Ldo2] {
        if pmic.set_rail_millivolts(rail, 3000).is_err()
            || pmic.set_rail_enabled(rail, true).is_err()
        {
            api::log_error!("panel rail failed");
            return;
        }
    }
    let mut lcd = board::display_interface().expect("SPI display");
    board::active::panel_reset(true).expect("reset low");
    sleep_ms(20);
    board::active::panel_reset(false).expect("reset high");
    sleep_ms(150);
    lcd.start().expect("select");
    let result = bars(&mut lcd);
    let deselect = lcd.end();
    match result.and(deselect) {
        Ok(()) => api::log_info!("ST7735S sent 80x160 RGB565 bars"),
        Err(e) => api::log_error!("panel write {:?}", e),
    }
}

// Original StickC portrait offsets, BGR and inversion from M5Stack's
// ST7735_Rotation.h and ST7735_Init.h (GREENTAB160x80). Short FIFO writes
// need no DMA interrupt. The one-pixel frame makes cropping easy to see.
fn bars(
    lcd: &mut impl api::display::DisplayInterface,
) -> core::result::Result<(), api::display::DisplayError> {
    lcd.command(0x11)?;
    sleep_ms(150);
    lcd.command(0x3a)?;
    lcd.data(&[5])?;
    lcd.command(0x36)?;
    lcd.data(&[0xcc])?;
    lcd.command(0x21)?;
    lcd.command(0x13)?;
    sleep_ms(10);
    lcd.command(0x2a)?;
    lcd.data(&[0, 26, 0, 105])?;
    lcd.command(0x2b)?;
    lcd.data(&[0, 1, 0, 160])?;
    lcd.command(0x2c)?;
    let mut row = [0u8; 160];
    for y in 0..160 {
        for (x, px) in row.chunks_exact_mut(2).enumerate() {
            let color: u16 = if x == 0 || x == 79 || y == 0 || y == 159 {
                0xffff
            } else {
                [0xf800, 0x07e0, 0x001f, 0xffe0][y / 40]
            };
            px.copy_from_slice(&color.to_be_bytes());
        }
        lcd.data(&row)?;
    }
    lcd.command(0x29)?;
    Ok(())
}
