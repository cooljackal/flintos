// SPDX-License-Identifier: Apache-2.0
//! ESP-IDF v4.4 esp_phy/esp32s2/include/phy_init_data.h
//! Copyright 2016-2021 Espressif Systems (Shanghai) CO LTD
pub const PHY_INIT_DATA_LEN: usize = 128;
pub fn init_data(dbm: i32) -> [u8; PHY_INIT_DATA_LEN] {
    let mut params = [0; 128];
    params[..58].copy_from_slice(&[
        3, 0, 4, 5, 4, 5, 5, 4, 6, 6, 6, 5, 6, 0, 0, 0, 0, 5, 9, 6, 5, 3, 6, 5, 0, 0, 0, 0, 0, 0,
        0, 0, 244, 248, 248, 240, 240, 240, 224, 224, 224, 24, 24, 24, 0, 0, 0, 0, 0, 0, 0, 1, 1,
        2, 2, 3, 4, 5,
    ]);
    for (slot, limit) in params[44..50].iter_mut().zip([84, 72, 66, 60, 56, 52]) {
        *slot = dbm.saturating_mul(4).clamp(0, limit) as u8;
    }
    params
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s2_power_limits_and_rate_table() {
        let full = init_data(20);
        assert_eq!(&full[44..50], &[80, 72, 66, 60, 56, 52]);
        assert_eq!(&full[50..58], &[0, 1, 1, 2, 2, 3, 4, 5]);
        assert_eq!(&init_data(9)[44..50], &[36; 6]);
        assert_eq!(&init_data(-1)[44..50], &[0; 6]);
        assert_eq!(init_data(30)[44], 84);
    }
}
