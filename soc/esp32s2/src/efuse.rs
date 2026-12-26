// SPDX-License-Identifier: Apache-2.0
//! Read factory identity and ADC reference codes without accessing the
//! eFuse programming controller. ESP-IDF esp32s2 esp_efuse_table.csv (v5.3)
//! and esp_efuse_rtc_table.c (v4.4) define the bit positions and deltas.

#[derive(Debug, PartialEq, Eq)]
pub struct Identity {
    pub mac: [u8; 6],
    pub revision: (u8, u8),
}

/// Values are raw codes, ordered ADC1 then ADC2, each in attenuation order
/// 0, 2.5, 6 and 11 dB. V1 has a low reference, V2 a startup trim.
#[derive(Debug, PartialEq, Eq)]
pub enum Calibration {
    V1 { low: [u16; 8], high: [u16; 8] },
    V2 { init: [u16; 8], high: [u16; 8] },
}

#[cfg(target_arch = "xtensa")]
fn word(offset: usize) -> u32 {
    unsafe { ((0x3f41a000 + offset) as *const u32).read_volatile() }
}
fn decode_mac(lo: u32, hi: u32) -> [u8; 6] {
    let l = lo.to_be_bytes();
    let h = hi.to_be_bytes();
    [h[2], h[3], l[0], l[1], l[2], l[3]]
}
fn revision(w3: u32, w4: u32) -> (u8, u8) {
    (
        ((w3 >> 18) & 3) as u8,
        (((w3 >> 17) & 8) | ((w4 >> 4) & 7)) as u8,
    )
}
/// Read the station MAC and silicon major/minor revision on the S2.
#[cfg(target_arch = "xtensa")]
pub fn identity() -> Identity {
    Identity {
        mac: decode_mac(word(0x44), word(0x48)),
        revision: revision(word(0x50), word(0x54)),
    }
}
/// Read the factory data. Unknown block versions never produce synthetic codes.
#[cfg(target_arch = "xtensa")]
pub fn calibration() -> Option<Calibration> {
    if (word(0x50) >> 25) & 3 != 0 {
        return None;
    }
    let data = (0..4).fold(0u128, |v, i| v | ((word(0x6c + i * 4) as u128) << (32 * i)));
    decode(data)
}
fn delta(data: u128, bit: u32, width: u32) -> i32 {
    let raw = (data >> (bit - 128)) as i32;
    let sign = 1 << (width - 1);
    let mag = raw & (sign - 1);
    if raw & sign == 0 {
        mag
    } else {
        -mag
    }
}
fn decode(data: u128) -> Option<Calibration> {
    match (data >> 4) & 7 {
        1 => {
            let low = [2231, 1643, 1290, 701, 2305, 1693, 1343, 723];
            let high = [5775, 5693, 5723, 6209, 5817, 5703, 5731, 6157];
            Some(Calibration::V1 {
                low: core::array::from_fn(|i| {
                    (low[i] + 4 * delta(data, 208 + 6 * i as u32, 6)) as u16
                }),
                high: core::array::from_fn(|i| {
                    (high[i] + 4 * delta(data, 144 + 8 * i as u32, 8)) as u16
                }),
            })
        }
        2 => {
            let d = |b, w| 2 * delta(data, b, w);
            let i10 = 1519 + d(147, 8);
            let i11 = i10 + 88 + d(155, 6);
            let i12 = i11 + 8 + d(161, 5);
            let i20 = 1677 + d(172, 8);
            let i21 = i20 + 23 + d(180, 6);
            let i22 = i21 + 6 + d(186, 5);
            let h21 = 5815 + d(232, 10);
            let h12 = h21 + 126 + d(209, 9);
            Some(Calibration::V2 {
                init: [
                    i10,
                    i11,
                    i12,
                    i12 + 70 + d(166, 6),
                    i20,
                    i21,
                    i22,
                    i22 + 13 + d(191, 6),
                ]
                .map(|x| x as u16),
                high: [
                    h12 + 169 + d(197, 6),
                    h12 - 26 + d(203, 6),
                    h12,
                    h12 + 387 + d(218, 7),
                    h21 + 177 + d(225, 7),
                    h21,
                    h21 + 27 + d(242, 7),
                    h21 + 410 + d(249, 7),
                ]
                .map(|x| x as u16),
            })
        }
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_fields_ignore_neighbors() {
        assert_eq!(
            decode_mac(0x03c2bab8, 0xffff84f7),
            [0x84, 0xf7, 3, 0xc2, 0xba, 0xb8]
        );
        assert_eq!(revision(0b110 << 18, 0x50), (2, 13));
    }
    #[test]
    fn versions_sign_and_cross_word_deltas() {
        assert_eq!(decode(0), None);
        assert_eq!(decode(0x70), None);
        let Some(Calibration::V1 { low, high }) = decode(0x10 | (0x81 << 16) | (3 << 122)) else {
            panic!()
        };
        assert_eq!((low[7], high[0]), (735, 5771));
        let Some(Calibration::V2 { init, high }) =
            decode(0x20 | (0x21 << 27) | (0x22 << 63) | (1 << 104))
        else {
            panic!()
        };
        assert_eq!(init, [1519, 1605, 1613, 1683, 1677, 1700, 1706, 1715]);
        assert_eq!(high, [6112, 5917, 5943, 6330, 5994, 5817, 5844, 6227]);
    }
}
