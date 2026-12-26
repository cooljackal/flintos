// SPDX-License-Identifier: Apache-2.0
//! Run on ESP32-S2 with no external wiring. TIMG1/T0 supplies real IRQ traffic.
#![no_std]
#![no_main]

use api::{
    mutex::{lock, Mutex},
    prelude::*,
    queue::{self, Queue},
};
use portable_atomic::{AtomicU32, Ordering};

kernel::flint_app!(main, abi = 2);

static LOCK: Mutex<u32> = Mutex::new(0);
static EVENTS: Queue<u32, 16> = Queue::new();
static TICKET: AtomicU32 = AtomicU32::new(0);
static SENT: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
const COUNT: u32 = if cfg!(feature = "race-test") {
    10_000
} else {
    1000
};
static DELIVERED: api::debug::metrics::Counter = api::debug::metrics::Counter::new("irq_delivered");

// Synthetic samples. UART1 loops back internally at the test baud rate.
// No external SPI pins are assigned, so only decode the thermocouple word.
fn check_sensors(port: &dyn api::ByteStream) {
    let mut dust = pms5003::Pms5003::new(port);
    let mut frame = [0; 32];
    frame[..4].copy_from_slice(&[0x42, 0x4d, 0, 28]);
    frame[10..16].copy_from_slice(&[0, 5, 0, 12, 0, 30]);
    frame[31] = 218;
    assert_eq!(port.write(&frame[..13]), 13);
    sleep_ms(5);
    assert!(dust.poll().unwrap().is_none());
    assert_eq!(port.write(&frame[13..]), 19);
    sleep_ms(5);
    let pm = dust.poll().unwrap().unwrap();
    assert_eq!((pm.pm1, pm.pm2_5, pm.pm10), (5, 12, 30));

    let mut lidar = tfmini_s::TfminiS::new(port);
    let mut packet = [0x59, 0x59, 44, 1, 0x34, 0x12, 0, 9, 0];
    assert_eq!(port.write(&packet), 9);
    packet[8] = 46;
    assert_eq!(port.write(&packet), 9);
    sleep_ms(5);
    assert!(lidar.poll().unwrap().is_none());
    let sample = lidar.poll().unwrap().unwrap();
    assert_eq!(sample.distance, tfmini_s::Distance::Centimetres(300));
    assert_eq!(sample.strength, 0x1234);
    log_info!("PASS UART1 PMS5003 split frame and TFmini-S checksum recovery");

    let temp = max31855::decode([0x01, 0x90, 0xff, 0xf0]).unwrap();
    assert_eq!(
        (temp.thermocouple_quarters, temp.junction_sixteenths),
        (100, -1)
    );
    log_info!("PASS MAX31855 sample decoding");
}

fn main() {
    unsafe { kernel::watchdog::arm() };
    Task::new("s2-test", run)
        .priority(Priority::Normal(9))
        .stack(8192)
        .spawn()
        .unwrap();
}

// Raw mutex key only. No protected Rust value is left half-updated.
static EXIT_KEY: u8 = 0;
// ESP32-S2 TRM chapter 14 and ESP-IDF sensitive_reg.h. SRAM blocks
// starting at 0x3ffb8000 share one split, covering kernel data and all
// task stacks in esp32s2.ld. Never change permissions or set a lock here.
#[cfg(feature = "protection-audit")]
fn protection_sample() -> [u32; 3] {
    const PMS: *const u32 = 0x3f4c_1000 as *const u32;
    // SAFETY: read only the IRAM0 and DRAM0 lock bits and DRAM0 SRAM policy.
    unsafe {
        [
            PMS.add(0x10 / 4).read_volatile() & 1,
            PMS.add(0x28 / 4).read_volatile() & 1,
            PMS.add(0x2c / 4).read_volatile(),
        ]
    }
}

#[cfg(feature = "protection-audit")]
static WAITER_POLICY: AtomicU32 = AtomicU32::new(0);

fn waiter() {
    #[cfg(feature = "protection-audit")]
    WAITER_POLICY.store(protection_sample()[2], Ordering::Release);
    *lock(&LOCK) += 1;
    assert!(kernel::mutex::lock(core::ptr::addr_of!(EXIT_KEY) as usize));
    DONE.store(1, Ordering::Release);
    kernel::dynobj::delete_self();
}

// Descend past the physical register file while the timer preempts this task.
#[inline(never)]
fn windows(n: u32) -> u32 {
    if n == 0 {
        return 0;
    }
    core::hint::black_box(windows(n - 1)) + n
}

fn run() {
    assert_eq!(kernel::smp::cores(), 1);
    #[cfg(feature = "protection-audit")]
    let policy = protection_sample();
    let a = api::CsCell::new(1);
    let b = api::CsCell::new(2);
    a.with(|x| b.with(|y| *x += *y));
    assert_eq!(a.with(|x| *x), 3);
    log_info!("PASS nested distinct cells and reacquire");
    let guard = lock(&LOCK);
    let victim = Task::new("waiter", waiter)
        .priority(Priority::Critical(1))
        .stack(4096)
        .spawn()
        .unwrap();
    let start = timer::now_ms();
    while kernel::scheduler::with(|s| s.current_priority()) != Priority::Critical(1).numeric() {
        assert!(timer::now_ms() - start < 100, "priority inheritance");
    }
    drop(guard);
    sleep_ms(2);
    assert_eq!(DONE.load(Ordering::Acquire), 1);
    assert_eq!(*lock(&LOCK), 1);
    assert_eq!(
        kernel::scheduler::with(|s| s.current_priority()),
        Priority::Normal(9).numeric()
    );
    log_info!("PASS priority inheritance and restoration");
    kernel::dynobj::reap_deleted();
    assert!(kernel::scheduler::with(
        |s| s.tasks[victim.0 as usize].is_none()
    ));
    let key = core::ptr::addr_of!(EXIT_KEY) as usize;
    assert!(kernel::mutex::lock(key));
    kernel::mutex::unlock(key);
    log_info!("PASS self-delete released mutex and task slot");

    let start = timer::now_ms();
    while timer::now_ms() - start < 100 {
        assert_eq!(windows(core::hint::black_box(64)), 2080);
    }
    let used =
        kernel::scheduler::with(|s| s.tasks[s.current() as usize].as_ref().unwrap().stack_hwm);
    assert!(used > 0 && used < 8192);
    log_info!("PASS preempted windows, stack used {}", used);
    // Simulate two DMA engines, with the first completing via a timer IRQ.
    let first = api::dma::begin(&api::dma::alloc(4).unwrap()).unwrap();
    let second = api::dma::begin(&api::dma::alloc(4).unwrap()).unwrap();
    kernel::dma_broker::signal_complete(second);
    TICKET.store(first.raw(), Ordering::Release);
    unsafe {
        api::interrupt::connect(19, timer_irq).unwrap();
        // ESP-IDF esp32s2 timer_group_reg.h: 1 MHz, drift past tick boundaries in race mode.
        T.write_volatile(0);
        T.add(4).write_volatile(if cfg!(feature = "race-test") {
            1050
        } else {
            1000
        });
        T.add(5).write_volatile(0);
        T.add(6).write_volatile(0);
        T.add(7).write_volatile(0);
        T.add(8).write_volatile(1);
        T.add(0xa4 / 4).write_volatile(1);
        T.add(0x98 / 4).write_volatile(1);
        T.write_volatile(CONFIG);
    }
    api::dma::await_transfer(first, 100).unwrap();
    api::dma::await_transfer(second, 0).unwrap();
    log_info!("PASS reversed DMA tickets via timer IRQ");
    let mut timeouts = 0;
    for expected in 0..COUNT {
        let event = match queue::recv(&EVENTS, if cfg!(feature = "race-test") { 1 } else { 100 }) {
            Ok(event) => event,
            Err(queue::RecvError::Timeout) if cfg!(feature = "race-test") => {
                timeouts += 1;
                queue::recv(&EVENTS, 100).unwrap()
            }
            _ => panic!("event delivery failed"),
        };
        assert_eq!(event, expected);
    }
    assert_eq!(SENT.load(Ordering::Relaxed), COUNT);
    assert_eq!(DELIVERED.read(), COUNT);
    if cfg!(feature = "race-test") {
        assert!(timeouts > 0 && timeouts < COUNT)
    }
    assert!(queue::recv(&EVENTS, 2).is_err());
    log_info!("PASS {} ISR deliveries, {} timeouts", COUNT, timeouts);
    if cfg!(feature = "panic-test") {
        panic!("intentional S2 recovery test");
    }
    let mut bytes = [0u8; 257];
    kernel::rng::fill(&mut bytes);
    assert!(bytes.iter().any(|&b| b != bytes[0]));
    log_info!("PASS RNG activity");
    let src: [u32; 128] = core::array::from_fn(|i| 0xabcd0000 + i as u32);
    let mut dst = [0; 129];
    for len in [1, 7, 128] {
        unsafe { soc_esp32s2::dma::copy(&src[..len], &mut dst[..len]).unwrap() };
        assert_eq!(&src[..len], &dst[..len]);
        assert_eq!(dst[len], 0);
    }
    log_info!("PASS DMA copies and guard word");
    #[cfg(feature = "occupied-nvs-test")]
    check_occupied();
    #[cfg(feature = "flash-test")]
    check_flash();
    use hal::stream::ByteStream;
    let port = unsafe { esp32s2_uart::Port::uart1(115200, true).unwrap() };
    // Fill the 128-byte receiver without draining it. Each burst takes
    // about 5.6 ms at 115200 baud. Repeat to check that new errors latch.
    for _ in 0..2 {
        for _ in 0..3 {
            assert_eq!(port.write(&[0x55; 64]), 64);
            sleep_ms(10);
        }
        assert!(port.errors().overrun);
        assert!(!port.errors().any());
        let mut discarded = [0; 192];
        let received = port.read(&mut discarded);
        assert!(received > 0 && received < discarded.len());
    }
    log_info!("PASS UART1 overrun reported once per burst");
    let pattern = [0, 0xff, 0x55, 0xaa, 0x81, 0x42];
    assert_eq!(port.write(&pattern), pattern.len());
    let mut rx = [0; 6];
    let mut count = 0;
    for _ in 0..100000 {
        count += port.read(&mut rx[count..]);
        if count == rx.len() {
            break;
        }
    }
    assert_eq!(rx, pattern);
    log_info!("PASS UART1 internal loopback");
    check_sensors(&port);
    let mut pwm = unsafe { esp32s2_io::pwm::Pwm::start(1000).unwrap() };
    for duty in [256, 768, 0] {
        pwm.set(duty).unwrap();
        sleep_ms(4);
        assert_eq!(pwm.duty(), duty);
        let start = pwm.count();
        assert!((0..1000).any(|_| pwm.count() != start));
    }
    log_info!("PASS PWM counter and duty readback");
    #[cfg(feature = "serial-test")]
    {
        let pin = esp32s2_io::Pin::new(44).unwrap();
        let mut states = 0;
        let mut data = [0; 4];
        let mut n = 0;
        log_info!("SEND NOW");
        for _ in 0..2000000 {
            states |= 1 << u32::from(pin.high());
            n += esp32s2_uart::CONSOLE.read(&mut data[n..]);
            if n == 4 {
                break;
            }
        }
        log_info!("RX {:?} states {}", data, states);
        assert_eq!(data, *b"S2RX");
        assert_eq!(states, 3);
        log_info!("PASS GPIO44 transitions and console RX");
        // Borrow the already driven UART TX pad only while the console is quiet.
        sleep_ms(25);
        let tx = esp32s2_io::Pin::new(43).unwrap();
        let gpio = 0x3f404000usize;
        let regs = [
            0x3f409004 + 43 * 4,
            gpio + 0x554 + 43 * 4,
            gpio + 0x154 + 109 * 4,
            gpio + 0x74 + 43 * 4,
        ];
        let read = |a: usize| unsafe { (a as *const u32).read_volatile() };
        let write = |a: usize, v: u32| unsafe { (a as *mut u32).write_volatile(v) };
        let saved = regs.map(read);
        let en = read(gpio + 0x2c) & (1 << 11);
        let old = read(gpio + 0x10) & (1 << 11);
        unsafe { tx.route(Some(256), false, false).unwrap() };
        let mut levels = 0;
        for high in [false, true] {
            tx.set(high).unwrap();
            for _ in 0..100 {
                core::hint::spin_loop()
            }
            levels = (levels << 1) | u32::from(tx.high());
        }
        unsafe { tx.route(Some(79), false, false).unwrap() };
        pwm.set(512).unwrap();
        let mut edges = 0;
        let mut last = tx.high();
        let t = soc_esp32s2::micros();
        while soc_esp32s2::micros() - t < 10000 {
            let state = tx.high();
            edges += u32::from(state != last);
            last = state;
        }
        pwm.set(0).unwrap();
        use hal::bus::PhysicalTransfer;
        let spi = unsafe { esp32s2_io::spi::Spi::start() };
        unsafe {
            tx.route(Some(110), false, false).unwrap();
            tx.connect_input(109)
        }
        let mut response = [0; 6];
        let result = spi.exchange(&pattern, &mut response);
        // Use the BOOT line only as an open-drain clock, then restore it.
        let boot = esp32s2_io::Pin::new(0).unwrap();
        let boot_regs = [0x3f409004, gpio + 0x554, gpio + 0x74];
        let boot_saved = boot_regs.map(read);
        let enabled = read(gpio + 0x20) & 1;
        let scl = gpio + 0x154 + 29 * 4;
        let sda = scl + 4;
        let inputs = [read(scl), read(sda)];
        let i2c = unsafe { esp32s2_io::i2c::I2c::start() };
        unsafe {
            boot.route(Some(29), true, true).unwrap();
            boot.connect_input(29);
            tx.route(Some(30), true, true).unwrap();
            tx.connect_input(30);
        }
        let probe = i2c.exchange(&[0x50], &mut []);
        // Model a slave by switching only the master's SDA input while
        // SCL is low. Capture the actual address from the TX pad.
        let mut last_clk = true;
        let mut rises = 0;
        let mut address = 0u8;
        let mut reply = [0; 2];
        let expected = [0xa5u8, 0x36];
        let i2c = unsafe { esp32s2_io::i2c::I2c::start() };
        // Keep the 280 us exchange free of preemption while sampling edges.
        let transfer = api::CsCell::new(()).with(|_| {
            i2c.exchange_with(&[0x50], &mut reply, || {
                let clk = boot.high();
                if clk && !last_clk {
                    if rises < 8 {
                        address = (address << 1) | u8::from(tx.high())
                    }
                    rises += 1;
                } else if !clk && last_clk {
                    match rises {
                        8 => write(sda, 0xbc),
                        9..=16 | 18..=25 => {
                            let bit = (expected[(rises / 9 - 1) as usize] >> (7 - rises % 9)) & 1;
                            write(sda, if bit != 0 { 0xb8 } else { 0xbc });
                        }
                        _ => write(sda, 0x80 | 43),
                    }
                }
                last_clk = clk;
            })
        });
        write(gpio + 0x28, 1);
        for (a, v) in boot_regs.into_iter().zip(boot_saved) {
            write(a, v)
        }
        write(gpio + 0x24, enabled);
        write(scl, inputs[0]);
        write(sda, inputs[1]);
        tx.set(old != 0).unwrap();
        for (a, v) in regs.into_iter().zip(saved) {
            write(a, v)
        }
        write(gpio + if en == 0 { 0x34 } else { 0x30 }, 1 << 11);
        sleep_ms(5);
        log_info!("GPIO {} PWM edges {} SPI {:?}", levels, edges, response);
        log_info!("I2C probe {:?}", probe);
        log_info!("I2C sim {:?} {} {:x} {:?}", transfer, rises, address, reply);
        assert_eq!(probe, Err(hal::bus::BusError::DeviceNotResponding));
        transfer.unwrap();
        assert_eq!(address, 0xa1);
        assert_eq!(reply, expected);
        assert_eq!(levels, 1);
        assert!((16..=22).contains(&edges));
        result.unwrap();
        assert_eq!(response, pattern);
        log_info!("PASS pad output, PWM edges and SPI2 loopback");
    }
    #[cfg(feature = "adc-test")]
    {
        use esp32s2_io::adc::{sample, Bias};
        let samples = [
            Bias::Ground,
            Bias::WeakDown,
            Bias::WeakUp,
            Bias::WeakDown,
            Bias::Ground,
        ]
        .map(|b| unsafe { sample(1, b).unwrap() });
        log_info!("ADC1 samples {:?}", samples);
        assert!(
            samples[0] < 1000
                && samples[1] < 1000
                && samples[2] > 7000
                && samples[3] < 1000
                && samples[4] < 1000
        );
    }
    #[cfg(feature = "analog-loopback")]
    for (pin, codes) in [(17, [0, 40, 80, 120, 160, 0]), (18, [128, 146, 164, 182, 200, 128])] {
        use esp32s2_io::{adc::{sample, Bias}, dac::Dac};
        // Unloaded pads only. GPIO18 on the test board reads high at low
        // codes, so verify its upper range below ADC saturation.
        let mut dac = unsafe { Dac::new(pin, codes[0]).unwrap() };
        let values = codes.map(|code| {
            dac.set(code);
            sleep_ms(2);
            unsafe { sample(pin, Bias::Floating).unwrap() }
        });
        log_info!("DAC to ADC2 GPIO{} {:?}", pin, values);
        assert!(values[..5].windows(2).all(|w| w[1] > w[0] + 300));
        assert!(values[4] < 8191 && values[5].abs_diff(values[0]) < 400);
    }
    #[cfg(feature = "twai-test")]
    {
        // GPIO2 carries both the transmitted signal and the sampled bus.
        for (id, bytes) in [(0, &[][..]), (0x321, &[0xaa, 0, 0x55]), (0x7ff, &[0x96; 8])] {
            let mut rx = [0; 8];
            let received = unsafe { esp32s2_io::twai::self_reception(2, id, bytes, &mut rx) };
            assert_eq!(received, Ok((id, bytes.len())));
            assert_eq!(&rx[..bytes.len()], bytes);
        }
        log_info!("PASS TWAI GPIO2 self-reception 0/3/8 bytes");
    }
    #[cfg(feature = "i2s-test")]
    {
        let mut tx = [0u32; 32];
        let mut rx = [0u32; 34];
        for seed in [0x1234_5678u32, 0xfedc_ba98] {
            for (index, value) in tx.iter_mut().enumerate() {
                *value = seed.rotate_left(index as u32) ^ index as u32;
            }
            rx.fill(0xdead_beef);
            // GPIO3 is the only data connection. The clocks stay on-chip.
            let result = unsafe { esp32s2_io::i2s::loopback(3, &tx, &mut rx[1..33]) };
            log_info!("I2S {:?} first {:x} last {:x}", result, rx[1], rx[32]);
            assert_eq!(result, Ok(()));
            assert_eq!((rx[0], rx[33]), (0xdead_beef, 0xdead_beef));
            assert!(rx[1..33] == tx);
        }
        log_info!("PASS I2S GPIO3 DMA 2 x 128 bytes and guards");
    }
    #[cfg(feature = "usb-test")]
    let serial = {
        use hal::usb::{DeviceController, EndpointType, Error};
        let opened = unsafe { esp32s2_io::usb::Usb::open() };
        let reg = |offset: usize| unsafe { ((0x60080000 + offset) as *const u32).read_volatile() };
        log_info!(
            "USB core {:x} cap {:x} reset {:x} ep {:x}",
            reg(64),
            reg(76),
            reg(16),
            reg(0xb00)
        );
        let mut dev = opened.unwrap();
        assert_eq!(reg(0x804) & 2, 2);
        dev.set_address(17);
        assert_eq!((reg(0x800) >> 4) & 127, 17);
        dev.configure(129, EndpointType::Interrupt).unwrap();
        dev.configure(130, EndpointType::Bulk).unwrap();
        dev.configure(2, EndpointType::Bulk).unwrap();
        dev.set_stall(130, true).unwrap();
        assert!(dev.stalled(130));
        dev.set_stall(130, false).unwrap();
        assert!(!dev.stalled(130));
        assert_eq!(dev.write_in(130, &[0; 65]), Err(Error::PacketTooLarge));
        dev.arm_out(2).unwrap();
        let free = reg(0x958);
        dev.write_in(130, b"FlintOS").unwrap();
        log_info!(
            "USB FIFO {} -> {} IN {:x} len {:x} OUT {:x}",
            free,
            reg(0x958),
            reg(0x940),
            reg(0x950),
            reg(0xb40)
        );
        assert_eq!(free, 32);
        assert_eq!(reg(0x958), free - 2);
        assert_ne!(reg(0x940) & (1 << 31), 0);
        assert_ne!(reg(0xb40) & (1 << 31), 0);
        dev.poll().unwrap();
        dev.close_data_endpoints();
        assert_eq!(reg(0xb40) & (1 << 31), 0);
        for _ in 0..32 {
            dev.configure(129, EndpointType::Interrupt).unwrap();
            dev.configure(130, EndpointType::Bulk).unwrap();
            dev.configure(2, EndpointType::Bulk).unwrap();
            assert_eq!(reg(0x938), 32);
            assert_eq!(reg(0x958), 32);
            dev.arm_out(2).unwrap();
            dev.write_in(129, b"status").unwrap();
            dev.write_in(130, &[0x55; 64]).unwrap();
            assert_eq!(reg(0x958), 16);
            dev.close_data_endpoints();
        }
        assert_eq!(reg(0x958), 32);
        log_info!("PASS USB 32 endpoint cancellations, both TX FIFOs reclaimed");
        let serial = board::usb_init(board::UsbIdentity {
            vid: 0x1209,
            pid: 1,
            manufacturer: "FlintOS",
            product: "FlintOS S2 USB test",
            serial: None,
            allow_reset: false,
        })
        .unwrap();
        assert_eq!(reg(0x804) & 2, 0);
        for _ in 0..100 {
            serial.service().unwrap();
            sleep_ms(1)
        }
        log_info!(
            "PASS USB service, configured={}",
            serial.status().configured
        );
        serial
    };
    #[cfg(feature = "rmt-test")]
    {
        let pulses = [(40, 80), (120, 60), (200, 90)];
        let mut rx = [0u32; 3];
        unsafe { esp32s2_io::rmt::transmit(4, &pulses, Some(&mut rx)).unwrap() };
        log_info!("RMT GPIO4 {:x?}", rx);
        for (i, &(high, low)) in pulses.iter().enumerate() {
            assert_eq!(rx[i] & 0x8000_8000, 0x8000);
            assert!(((rx[i] as u16) & 0x7fff).abs_diff(high) <= 2);
            if i + 1 < pulses.len() {
                assert!(((rx[i] >> 16) as u16).abs_diff(low) <= 2);
            }
        }
        unsafe { esp32s2_io::rmt::transmit(4, &[(4, 8); 63], None).unwrap() };
        log_info!("PASS RMT GPIO4");
    }
    #[cfg(any(feature = "ulp-test", feature = "ulp-riscv-test"))]
    unsafe {
        use soc_esp32s2::ulp;
        #[cfg(feature = "ulp-riscv-test")]
        use ulp::start_riscv as launch;
        #[cfg(not(feature = "ulp-riscv-test"))]
        use ulp::start as launch;
        #[cfg(not(feature = "ulp-riscv-test"))]
        let (image, index, expected) = {
            // esp32s2ulp-elf-as counter.s, linked at zero. Data starts at word 16.
            let mut image = [0; 17];
            image[..10].copy_from_slice(&[
                0x74800101, 0xd0000004, 0x74000010, 0x68000184, 0x80140003,
                0x29cc0033, 0x800c0001, 0x1ffc003e, 0x90000001, 0xb0000000,
            ]);
            (image, 16, ulp::FSM_WAKE)
        };
        #[cfg(feature = "ulp-riscv-test")]
        let (image, index, expected) = {
            // counter-rv.s, RV32 instructions linked at zero.
            let mut words = [0; 65];
            words[..30].copy_from_slice(&[
                0x000082b7, 0x1002a303, 0xfdc003b7, 0xfff38393, 0x00737333,
                0x1062a023, 0x10002303, 0x00130313, 0x10602023, 0x00300393,
                0x02736263, 0x0cc2a303, 0x000803b7, 0x00737333, 0x00030a63,
                0x0e02ac23, 0x0182a303, 0x00136313, 0x0062ac23, 0x1002a303,
                0xffc043b7, 0xfff38393, 0x00737333, 0x020fc3b7, 0x00736333,
                0x1062a023, 0x004003b7, 0x00736333, 0x1062a023, 0x0000006f,
            ]);
            (words, 64, ulp::RISCV_WAKE)
        };
        if let Some(cause) = ulp::wake_cause() {
            ulp::stop();
            let counter = ulp::read(index).unwrap() as u16;
            log_info!("ULP wake {:x} counter {}", cause, counter);
            assert_eq!(cause, expected);
            assert!(counter >= 3);
        } else {
            launch(&image, 1000).unwrap();
            sleep_ms(60);
            ulp::stop();
            let count = ulp::read(index).unwrap() as u16;
            log_info!("ULP awake count {}", count);
            assert!(count >= 2);
            sleep_ms(20);
            launch(&image, 6000).unwrap();
            ulp::deep_sleep(300000).unwrap();
        }
    }
    #[cfg(feature = "system-test")]
    {
        use soc_esp32s2::efuse;
        let chip = efuse::identity();
        log_info!("S2 rev {:?} MAC {:02x?}", chip.revision, chip.mac);
        assert!(chip.mac != [0; 6] && chip.mac[0] & 1 == 0);
        match efuse::calibration().expect("factory ADC data") {
            efuse::Calibration::V2 { init, high } => {
                log_info!("ADC V2 init {:?}", init);
                log_info!("ADC V2 high {:?}", high);
                assert!(init.iter().all(|v| (1..4096).contains(v)));
                assert!(high.iter().all(|v| (1..8192).contains(v)));
            }
            efuse::Calibration::V1 { low, high } => {
                assert!(low.iter().zip(high).all(|(&lo, hi)| lo < hi));
            }
        }
        assert!(soc_esp32s2::brownout_armed());
        log_info!("PASS brownout reset configuration");
        use soc_esp32s2::clock::Frequency::*;
        for rate in [Mhz160, Mhz240, Mhz80, Mhz240, Mhz160, Mhz80] {
            assert!(unsafe { kernel::power::set_cpu_frequency(rate) });
            let start = soc_esp32s2::micros();
            let cycles = unsafe { kernel::arch::registers::read_ccount() };
            let tick = api::timer::now_ms();
            sleep_ms(50);
            let elapsed = soc_esp32s2::micros() - start;
            let diff = unsafe { kernel::arch::registers::read_ccount() }.wrapping_sub(cycles);
            let mhz = (u64::from(diff) + elapsed / 2) / elapsed;
            let ticks = api::timer::now_ms() - tick;
            log_info!("DFS {} MHz {} us {} ticks", mhz, elapsed, ticks);
            assert_eq!(mhz, u64::from(rate.mhz()));
            assert!(elapsed.abs_diff(ticks * 1000) <= 1500);
            assert!((49..=52).contains(&ticks));
        }
    }
    #[cfg(feature = "protection-audit")]
    {
        assert_eq!(WAITER_POLICY.load(Ordering::Acquire), policy[2]);
        assert_eq!(protection_sample(), policy);
        let [iram_lock, dram_lock, dram] = policy;
        log_info!("LX7 IRAM lock {iram_lock} DRAM lock {dram_lock} DRAM policy {dram:#x}");
    }
    log_info!("S2 PASS");
    #[cfg(feature = "usb-test")]
    loop {
        serial.service().unwrap();
        let mut buf = [0; 64];
        let n = serial.read(&mut buf);
        let mut pos = 0;
        while pos < n {
            pos += serial.write(&buf[pos..n]);
            serial.service().unwrap();
            sleep_ms(1);
        }
        sleep_ms(1);
    }
}

const T: *mut u32 = 0x3f420000 as *mut u32;
const CONFIG: u32 = (7 << 29) | (80 << 13) | (1 << 11) | (1 << 10);

fn timer_irq() {
    let seq = SENT.fetch_add(1, Ordering::Relaxed);
    unsafe {
        T.add(0xa4 / 4).write_volatile(1);
        T.write_volatile(if seq + 1 < COUNT { CONFIG } else { 0 });
    }
    if seq == 0 {
        kernel::dma_broker::signal_complete(api::dma::DmaTransferId::from_raw(
            TICKET.load(Ordering::Acquire),
        ));
    }
    DELIVERED.increment();
    assert!(EVENTS.send_isr(seq).is_ok());
}

// Only for a board with non-FlintOS settings in its default partition.
// Make an accidental program or erase fail before reaching the device.
#[cfg(feature = "occupied-nvs-test")]
fn check_occupied() {
    use kernel::nvs::FlashStorage;
    use kvstore::{Error, Storage};

    struct ReadOnly(FlashStorage);
    impl Storage for ReadOnly {
        const SECTOR_SIZE: u32 = FlashStorage::SECTOR_SIZE;

        fn capacity(&self) -> u32 {
            self.0.capacity()
        }
        fn read(&self, offset: u32, buf: &mut [u8]) -> core::result::Result<(), Error> {
            self.0.read(offset, buf).expect("NVS read failed");
            Ok(())
        }
        fn write(&mut self, _: u32, _: &[u8]) -> core::result::Result<(), Error> {
            panic!("attempted NVS write")
        }
        fn erase_all(&mut self) -> core::result::Result<(), Error> {
            panic!("attempted NVS erase")
        }
    }

    // No other user of this partition is running in this self-test.
    let mut store = kvstore::Store::open(ReadOnly(unsafe { FlashStorage::nvs() })).unwrap();
    assert_eq!(store.used(), 0);
    assert_eq!(store.set(b"s2.probe", b"reboot marker"), Err(Error::Io));
    assert_eq!(store.compact(&mut [0; 32]), Ok(0));
    log_info!("PASS refused occupied NVS before write or erase");
}

// Never overwrite an occupied sector. The last NVS sector must be blank.
#[cfg(feature = "flash-test")]
fn check_flash() {
    use hal::flash::NorFlash;
    let region = esp32s2_flash::FlashRegion::new(0xe000, 4096).unwrap();
    let mut page = [0u32; 64];
    // Recognize only our exact marker on a later boot. A different, occupied
    // sector must never be erased, even when its first record matches.
    let mut existing = [0u8; 32];
    {
        let storage = unsafe {
            kernel::nvs::FlashStorage::from_region(
                esp32s2_flash::FlashRegion::new(0xe000, 4096).unwrap(),
            )
        };
        let store = kvstore::Store::open(storage).unwrap();
        if let Ok(n) = store.get(b"s2.probe", &mut existing) {
            assert_eq!(&existing[..n], b"reboot marker");
            log_info!("PASS key/value marker survived reset");
            return;
        }
    }
    unsafe {
        for offset in (0..4096).step_by(256) {
            region.read(offset, &mut page).unwrap();
            assert!(page.iter().all(|&v| v == u32::MAX), "occupied test sector");
        }
        for (i, v) in page.iter_mut().enumerate() {
            *v = 0xdead0000 | i as u32;
        }
        region.write(252, &page).unwrap();
        let mut back = [0u32; 64];
        region.read(252, &mut back).unwrap();
        assert_eq!(page, back);
        region.erase_all().unwrap();
        region.read(252, &mut back).unwrap();
        assert!(back.iter().all(|&v| v == u32::MAX));
    }
    log_info!("PASS flash page split and erase");
    let storage = unsafe { kernel::nvs::FlashStorage::from_region(region) };
    let mut store = kvstore::Store::open(storage).unwrap();
    store.set(b"s2.probe", b"reboot marker").unwrap();
    log_info!("Key/value marker written, reset to verify");
}
