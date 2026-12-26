// SPDX-License-Identifier: Apache-2.0

//! Poll a UART for complete particulate measurements. Keep the same [`Pms5003`]
//! between polls so a partial frame survives until the next read.
//!
//! Plantower PMS5003 active mode, 9600 baud 8N1.
//! [Appendix I](https://cdn-shop.adafruit.com/product-files/3686/plantower-pms5003-manual_v2-3.pdf).

#![no_std]

use api::{frames::Frames, ByteStream, StreamErrors};

pub struct Pms5003<'a>(Frames<'a, 32>);

impl<'a> Pms5003<'a> {
    /// ```no_run
    /// fn example(uart: &dyn api::ByteStream) {
    ///     let device = pms5003::Pms5003::new(uart);
    /// }
    /// ```
    pub fn new(port: &'a dyn ByteStream) -> Self {
        Self(Frames::new(port))
    }

    /// Read at most one frame's worth of bytes. Poll again after noise,
    /// checksum failures or an incomplete sample return `Ok(None)`.
    ///
    /// ```no_run
    /// fn example(device: &mut pms5003::Pms5003<'_>) {
    ///     let next_sample = device.poll().unwrap();
    /// }
    /// ```
    pub fn poll(&mut self) -> Result<Option<Reading>, StreamErrors> {
        Ok(self.0.poll(valid)?.map(decode))
    }
}

/// Atmospheric concentrations in micrograms per cubic metre.
#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    pub pm1: u16,
    pub pm2_5: u16,
    pub pm10: u16,
}

fn valid(b: &[u8; 32]) -> bool {
    b.starts_with(&[0x42, 0x4d, 0, 28])
        && b[..30].iter().map(|&v| u16::from(v)).sum::<u16>() == u16::from_be_bytes([b[30], b[31]])
}

fn decode(b: [u8; 32]) -> Reading {
    Reading {
        pm1: u16::from_be_bytes([b[10], b[11]]),
        pm2_5: u16::from_be_bytes([b[12], b[13]]),
        pm10: u16::from_be_bytes([b[14], b[15]]),
    }
}

#[test]
fn atmospheric_fields_and_full_checksum() {
    let mut b = [0; 32];
    b[..16].copy_from_slice(&[0x42, 0x4d, 0, 28, 0, 99, 0, 99, 0, 99, 0, 5, 1, 2, 1, 3]);
    b[30..].copy_from_slice(&480u16.to_be_bytes());
    assert!(valid(&b));
    assert_eq!(
        decode(b),
        Reading {
            pm1: 5,
            pm2_5: 258,
            pm10: 259
        }
    );
    b[29] = 1;
    assert!(!valid(&b));
    b[3] = 27;
    assert!(!valid(&b));
}
