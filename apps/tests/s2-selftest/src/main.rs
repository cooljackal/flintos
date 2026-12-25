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
static SENT: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
const COUNT: u32 = 1000;

fn main() {
    unsafe { kernel::watchdog::arm() };
    Task::new("s2-test", run)
        .priority(Priority::Normal(9))
        .stack(8192)
        .spawn()
        .unwrap();
}

fn waiter() {
    *lock(&LOCK) += 1;
    DONE.store(1, Ordering::Release);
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
    let guard = lock(&LOCK);
    Task::new("waiter", waiter)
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

    let start = timer::now_ms();
    while timer::now_ms() - start < 100 {
        assert_eq!(windows(core::hint::black_box(64)), 2080);
    }
    let used =
        kernel::scheduler::with(|s| s.tasks[s.current() as usize].as_ref().unwrap().stack_hwm);
    assert!(used > 0 && used < 8192);
    log_info!("PASS preempted windows, stack used {}", used);
    unsafe {
        api::interrupt::connect(19, timer_irq).unwrap();
        // ESP-IDF esp32s2 timer_group_reg.h: 1 MHz, alarm each millisecond.
        T.write_volatile(0);
        T.add(4).write_volatile(1000);
        T.add(5).write_volatile(0);
        T.add(6).write_volatile(0);
        T.add(7).write_volatile(0);
        T.add(8).write_volatile(1);
        T.add(0xa4 / 4).write_volatile(1);
        T.add(0x98 / 4).write_volatile(1);
        T.write_volatile(CONFIG);
    }
    for expected in 0..COUNT {
        assert_eq!(queue::recv(&EVENTS, 100).unwrap(), expected);
    }
    assert_eq!(SENT.load(Ordering::Relaxed), COUNT);
    log_info!("PASS 1000 ordered ISR queue deliveries");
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
    #[cfg(feature = "flash-test")]
    check_flash();
    log_info!("S2 PASS");
}

const T: *mut u32 = 0x3f420000 as *mut u32;
const CONFIG: u32 = (7 << 29) | (80 << 13) | (1 << 11) | (1 << 10);

fn timer_irq() {
    let seq = SENT.fetch_add(1, Ordering::Relaxed);
    unsafe {
        T.add(0xa4 / 4).write_volatile(1);
        T.write_volatile(if seq + 1 < COUNT { CONFIG } else { 0 });
    }
    assert!(EVENTS.send_isr(seq).is_ok());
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
