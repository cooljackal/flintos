// SPDX-License-Identifier: Apache-2.0
//! Single-core BLE-only interface for Espressif's classic ESP32 controller.
//! ABI from ESP-IDF v4.4 components/bt/controller/esp32/bt.c (osi_funcs_t)
//! and esp_bt.h. No modem sleep, high-level interrupts or Wi-Fi coexistence.

pub mod host;
use super::*;
use crate::interrupts;
use core::ffi::{c_char, CStr};
use soc_esp32::{dport, reg};

extern "C" {
    fn btdm_osi_funcs_register(table: *const Osi) -> i32;
    fn btdm_controller_get_compile_version() -> *const c_char;
    fn btdm_lpclk_select_src(src: u32) -> bool;
    fn btdm_lpclk_set_div(div: u32) -> bool;
    fn btdm_controller_set_sleep_mode(mode: u8);
    fn btdm_controller_init(mask: u32, cfg: *mut Config) -> i32;
    fn btdm_rf_bb_init_phase2();
    fn btdm_controller_enable(mode: u32) -> i32;
    static _data_start_btdm_rom: u32;
    static _sdata: u8;
}

#[repr(C)]
struct Config {
    stack: u16,
    priority: u8,
    uart: u8,
    baud: u32,
    duplicate_mode: u8,
    duplicate_type: u8,
    normal_adv: u16,
    mesh_adv: u16,
    send_adv: u16,
    debug: u32,
    mode: u8,
    ble_connections: u8,
    classic_connections: u8,
    sco: u8,
    latency: u8,
    legacy: u8,
    sync: u8,
    sca: u8,
    pcm_role: u8,
    pcm_polarity: u8,
    hli: u8,
    magic: u32,
}
static mut CONFIG: Config = Config {
    stack: 6144,
    priority: 23,
    uart: 1,
    baud: 921600,
    duplicate_mode: 0,
    duplicate_type: 0,
    normal_adv: 20,
    mesh_adv: 0,
    send_adv: 1000,
    debug: 0,
    mode: 1,
    ble_connections: 1,
    classic_connections: 0,
    sco: 0,
    latency: 0,
    legacy: 0,
    sync: 0,
    sca: 1,
    pcm_role: 0,
    pcm_polarity: 0,
    hli: 0,
    magic: 0x20200622,
};

// The controller requests software interrupt 7, already owned by the
// scheduler. Deliver the callback via a spare CPU signal on the same core.
use soc_esp32::crosscore::{self, Signal::FromCpu2};
fn software() {
    unsafe {
        crosscore::clear(FromCpu2);
    }
    interrupts::TRAMPOLINES[7]();
}
unsafe extern "C" fn isr(n: i32, handler: *mut c_void, arg: *mut c_void) -> *mut c_void {
    if let Some(&trampoline) = interrupts::TRAMPOLINES.get(n as usize) {
        let old = interrupts::installed_handler(n as usize);
        interrupts::set_isr(n, handler, arg);
        if n == 7 {
            if old == 0 && kernel::interrupt::connect(FromCpu2.source(), software).is_err() {
                panic!("BLE signal conflict");
            }
            return old as *mut c_void;
        }
        if old == 0 && !kernel::interrupt::register(n as u8, trampoline) {
            panic!("BLE interrupt conflict");
        }
        return old as *mut c_void;
    }
    core::ptr::null_mut()
}

// The controller's disable/restore pair has no saved-state argument.
// The controller is pinned to core zero. Nesting preserves the outer PS.
static mut DEPTH: u32 = 0;
static mut SAVED: u32 = 0;
unsafe extern "C" fn disable() {
    let ps = kernel::arch::cs_enter();
    if DEPTH == 0 {
        SAVED = ps;
    }
    DEPTH += 1;
}
unsafe extern "C" fn restore() {
    assert!(DEPTH > 0);
    DEPTH -= 1;
    if DEPTH == 0 {
        kernel::arch::cs_exit(SAVED);
    }
}
unsafe extern "C" fn yield_task() {
    api::task::yield_now();
}
unsafe extern "C" fn take_isr(s: *mut c_void, _: *mut c_void) -> i32 {
    osi_semphr_take(s, 0)
}
unsafe extern "C" fn give_isr(s: *mut c_void, _: *mut c_void) -> i32 {
    osi_semphr_give(s)
}
unsafe extern "C" fn recv_isr(q: *mut c_void, item: *mut c_void, _: *mut c_void) -> i32 {
    osi_queue_recv(q, item, 0)
}
unsafe extern "C" fn mac(p: *mut u8) -> i32 {
    read_mac(p, 2)
}
extern "C" fn idle() {}
extern "C" fn zero() -> u32 {
    0
}
extern "C" fn ignore(_: u32) {}
extern "C" fn disabled() -> bool {
    false
}
extern "C" fn sleep_check(_: *mut u32) -> bool {
    false
}
extern "C" fn cycles(us: u32) -> u32 {
    us / 2
}
extern "C" fn micros(c: u32) -> u32 {
    c.saturating_mul(2)
}
unsafe extern "C" fn signal(core: i32, n: i32) -> i32 {
    if core != 0 || n != 7 {
        return -1;
    }
    crosscore::raise(FromCpu2);
    0
}
extern "C" fn request(_: u32, _: u32, _: u32) -> i32 {
    0
}
extern "C" fn release(_: u32) -> i32 {
    0
}
extern "C" fn register(_: *mut c_void) -> i32 {
    0
}
extern "C" fn status(_: u32, _: u32) {}
extern "C" fn channel(_: *mut u8, _: *mut u8) -> i32 {
    -1
}
extern "C" fn phase() -> *mut c_void {
    core::ptr::null_mut()
}
extern "C" fn period() -> u8 {
    1
}
#[repr(C)]
struct Osi {
    version: u32,
    slots: [*const (); 59],
    magic: u32,
}
const _: () = assert!(core::mem::size_of::<Osi>() == 244 && core::mem::size_of::<Config>() == 36);

macro_rules! slots { ($($f:path),+ $(,)?)=>{[$($f as *const ()),+]}; }
static mut OSI: Osi = Osi {
    version: 0x10003,
    slots: slots![
        isr,
        ints_on,
        disable,
        restore,
        yield_task,
        osi_task_yield_from_isr,
        osi_semphr_create,
        osi_semphr_delete,
        take_isr,
        give_isr,
        osi_semphr_take,
        osi_semphr_give,
        osi_mutex_create,
        osi_mutex_delete,
        osi_mutex_lock,
        osi_mutex_unlock,
        osi_queue_create,
        osi_queue_delete,
        osi_queue_send,
        osi_queue_send_from_isr,
        osi_queue_recv,
        recv_isr,
        crate::tasks::create,
        crate::tasks::delete,
        osi_is_from_isr,
        signal,
        osi_malloc_uint,
        osi_malloc_uint,
        osi_free,
        mac,
        ignore,
        osi_rand,
        micros,
        cycles,
        sleep_check,
        ignore,
        idle,
        idle,
        idle,
        idle,
        disabled,
        idle,
        request,
        release,
        register,
        zero,
        ignore,
        register,
        status,
        status,
        zero,
        period,
        phase,
        channel,
        register,
        isr,
        disable,
        restore,
        osi_queue_create
    ],
    magic: 0xfadebead,
};

/// Initialize BLE once after heap startup.
/// # Safety
/// Requires the radio-bt linker layout, exclusive controller ownership,
/// a single active CPU and no Wi-Fi task.
pub unsafe fn init() -> Result<(), &'static str> {
    if !kernel::radio::BLE || (core::ptr::addr_of!(_sdata) as usize) < 0x3ffbdb5c {
        return Err("BLE disabled");
    }
    if btdm_osi_funcs_register(core::ptr::addr_of!(OSI)) != 0 {
        return Err("OSI");
    }
    let v = CStr::from_ptr(btdm_controller_get_compile_version());
    api::log_info!("BLE version {}", v.to_str().unwrap_or("?"));
    reg::clear(reg::at(0x3ff48000, 0x84), 1 << 17);
    reg::clear(reg::at(0x3ff48000, 0x88), 1 << 28);
    // esp_bt.h SOC_MEM_BT_* ranges within the reserved BT ROM arena.
    core::ptr::copy_nonoverlapping(
        _data_start_btdm_rom as *const u8,
        0x3ffae6e0 as *mut u8,
        0x1830,
    );
    for (start, len) in [
        (0x3ffb0000usize, 0x7cd8),
        (0x3ffb8000, 0x1a20),
        (0x3ffbdb28, 0x34),
    ] {
        core::ptr::write_bytes(start as *mut u8, 0, len);
    }
    dport::radio_clock_disable(dport::RADIO_CLK_WIFI | dport::RADIO_CLK_BT);
    dport::radio_clock_enable(dport::RADIO_CLK_BT);
    if !btdm_lpclk_select_src(0) || !btdm_lpclk_set_div(79) {
        return Err("BT clock");
    }
    btdm_controller_set_sleep_mode(0);
    if btdm_controller_init(0x18, core::ptr::addr_of_mut!(CONFIG)) != 0 {
        return Err("BT init");
    }
    api::log_info!("BLE initialized");
    crate::phy::enable(dport::RADIO_CLK_BT).map_err(|_| "PHY")?;
    btdm_rf_bb_init_phase2();
    if btdm_controller_enable(1) != 0 {
        return Err("BT enable");
    }
    Ok(())
}
