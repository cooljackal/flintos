// SPDX-License-Identifier: Apache-2.0

//! Read distance samples from a UART. Keep [`TfminiS`] across calls to
//! [`TfminiS::poll`] so a split frame can complete.
//!
//! Benewake TFmini-S, standard centimetre output, 115200 baud 8N1.
//! [Tables 7 and 8](https://en.benewake.com/uploadfiles/2024/04/20240426140053930.pdf).

#![no_std]

use api::{frames::Frames, ByteStream, StreamErrors};

pub struct TfminiS<'a>(Frames<'a, 9>);

impl<'a> TfminiS<'a> {
    /// ```no_run
    /// fn example(uart: &dyn api::ByteStream) {
    ///     let device = tfmini_s::TfminiS::new(uart);
    /// }
    /// ```
    pub fn new(port: &'a dyn ByteStream) -> Self {
        Self(Frames::new(port))
    }

    /// Read at most one frame's worth of bytes. Poll again after noise,
    /// checksum failures or an incomplete sample return `Ok(None)`.
    ///
    /// ```no_run
    /// fn example(device: &mut tfmini_s::TfminiS<'_>) {
    ///     let next_sample = device.poll().unwrap();
    /// }
    /// ```
    pub fn poll(&mut self) -> Result<Option<Reading>, StreamErrors> {
        Ok(self.0.poll(valid)?.map(decode))
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Distance {
    Centimetres(u16),
    WeakSignal,
    SignalSaturated,
    AmbientSaturated,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    pub distance: Distance,
    pub strength: u16,
}

fn valid(b: &[u8; 9]) -> bool {
    b.starts_with(&[0x59, 0x59]) && b[..8].iter().copied().fold(0u8, u8::wrapping_add) == b[8]
}

fn decode(b: [u8; 9]) -> Reading {
    Reading {
        distance: match u16::from_le_bytes([b[2], b[3]]) {
            0xffff => Distance::WeakSignal,
            0xfffe => Distance::SignalSaturated,
            0xfffc => Distance::AmbientSaturated,
            cm => Distance::Centimetres(cm),
        },
        strength: u16::from_le_bytes([b[4], b[5]]),
    }
}

#[test]
fn checksum_wraps_and_faults_are_not_distances() {
    let mut b = [0x59, 0x59, 0xff, 0xff, 0, 0, 0, 8, 0xb8];
    assert!(valid(&b));
    assert_eq!(decode(b).distance, Distance::WeakSignal);
    b[2] = 0xfe;
    assert!(!valid(&b));
    assert_eq!(decode(b).distance, Distance::SignalSaturated);
    b[2] = 0xfc;
    assert_eq!(decode(b).distance, Distance::AmbientSaturated);
}
