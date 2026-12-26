// SPDX-License-Identifier: Apache-2.0
//! S2 radio register bindings per ESP-IDF esp32s2 clk_gate_ll.h,
//! syscon_reg.h, rtc_cntl_reg.h and efuse_reg.h.
pub mod dport {
    const CLK: u32 = 0x3f426090;
    const RST: u32 = CLK + 4;
    pub const RADIO_CLK_COMMON: u32 = 0x3c9;
    // S2 has no separate common-clock callbacks in the Wi-Fi adapter.
    pub const RADIO_CLK_WIFI: u32 = 0x7cf;
    pub unsafe fn read(reg: u32) -> u32 {
        (reg as *const u32).read_volatile()
    }
    unsafe fn modify(reg: u32, clear: u32, set: u32) {
        (reg as *mut u32).write_volatile((read(reg) & !clear) | set)
    }
    pub unsafe fn radio_clock_enable(mask: u32) {
        modify(CLK, 0, mask)
    }
    pub unsafe fn radio_clock_disable(mask: u32) {
        modify(CLK, mask, 0)
    }
    pub unsafe fn wifi_mac_reset() {
        modify(RST, 0, 4);
        modify(RST, 4, 0)
    }
}
pub mod efuse {
    pub unsafe fn base_mac() -> [u8; 6] {
        let lo = super::dport::read(0x3f41a044).to_be_bytes();
        let hi = super::dport::read(0x3f41a048).to_be_bytes();
        [hi[2], hi[3], lo[0], lo[1], lo[2], lo[3]]
    }
}
pub mod rtc {
    pub const XTAL_40_MHZ: u32 = 40;
    pub unsafe fn xtal_freq_mhz() -> Option<u32> {
        Some(XTAL_40_MHZ)
    }
    pub unsafe fn counter(_: u32) -> Option<u64> {
        (0x3f40800c as *mut u32).write_volatile(1 << 31);
        let lo = super::dport::read(0x3f408010);
        let hi = super::dport::read(0x3f408014);
        Some((u64::from(hi & 0xffff) << 32) | u64::from(lo))
    }
}
pub mod appcpu {
    pub unsafe fn is_running() -> bool {
        false
    }
}
