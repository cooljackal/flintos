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
