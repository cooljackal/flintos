// SPDX-License-Identifier: Apache-2.0

//! MAX31855 SPI thermocouple converter. Use mode 0, up to 5 MHz.
//! [Serial interface, table 2](https://www.analog.com/media/en/technical-documentation/data-sheets/MAX31855.pdf).

#![no_std]

use api::bus::{BusError, BusHandle, BusKind};

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    /// Signed counts of 0.25 degrees Celsius.
    pub thermocouple_quarters: i16,
    /// Signed counts of 0.0625 degrees Celsius.
    pub junction_sixteenths: i16,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Bus(BusError),
    InvalidFrame,
    Fault {
        open: bool,
        short_ground: bool,
        short_supply: bool,
    },
}

/// Read one complete conversion under a single chip select.
///
/// ```no_run
/// fn example(spi: api::BusHandle<'_>) {
///     let reading = max31855::read(spi).unwrap();
/// }
/// ```
pub fn read<'a>(bus: impl Into<BusHandle<'a>>) -> Result<Reading, Error> {
    let bus = bus.into();
    if bus.kind() != BusKind::Spi || bus.max_transfer() < 4 {
        return Err(Error::Bus(BusError::InvalidConfig));
    }
    let mut bytes = [0; 4];
    bus.read(&mut bytes).map_err(Error::Bus)?;
    decode(bytes)
}

/// Interpret a big-endian wire sample, checking reserved and fault bits.
///
/// ```rust
/// assert!(max31855::decode([0; 4]).is_ok());
/// ```
pub fn decode(bytes: [u8; 4]) -> Result<Reading, Error> {
    let raw = u32::from_be_bytes(bytes);
    if raw & 0x0002_0008 != 0 || (raw & 0x10000 != 0) != (raw & 7 != 0) {
        return Err(Error::InvalidFrame);
    }
    if raw & 7 != 0 {
        return Err(Error::Fault {
            open: raw & 1 != 0,
            short_ground: raw & 2 != 0,
            short_supply: raw & 4 != 0,
        });
    }
    Ok(Reading {
        thermocouple_quarters: i16::from_be_bytes([bytes[0], bytes[1]]) >> 2,
        junction_sixteenths: i16::from_be_bytes([bytes[2], bytes[3]]) >> 4,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::bus::{Bus, BusResult, Op};

    struct Spi(usize, BusResult<[u8; 4]>);
    impl Bus for Spi {
        fn kind(&self) -> BusKind {
            BusKind::Spi
        }
        fn max_transfer(&self) -> usize {
            self.0
        }
        fn transfer(&self, ops: &mut [Op]) -> BusResult<()> {
            assert_eq!(ops.len(), 1);
            assert!(ops[0].tx.is_none());
            ops[0].rx.as_deref_mut().unwrap().copy_from_slice(&self.1?);
            Ok(())
        }
    }

    #[test]
    fn one_read_sign_extends_both_fields() {
        let bus = Spi(4, Ok([0xff, 0xfc, 0xff, 0xe0]));
        assert_eq!(
            read(&bus),
            Ok(Reading {
                thermocouple_quarters: -1,
                junction_sixteenths: -2
            })
        );
        assert_eq!(
            read(&Spi(3, Err(BusError::Timeout))),
            Err(Error::Bus(BusError::InvalidConfig))
        );
        assert_eq!(
            read(&Spi(4, Err(BusError::Timeout))),
            Err(Error::Bus(BusError::Timeout))
        );
    }

    #[test]
    fn faults_and_bad_frames_never_report_a_temperature() {
        for bit in [1, 2, 4] {
            assert_eq!(
                decode([0, 1, 0, bit]),
                Err(Error::Fault {
                    open: bit == 1,
                    short_ground: bit == 2,
                    short_supply: bit == 4
                })
            );
        }
        for raw in [0x20000u32, 8, 1, 0x10000] {
            assert_eq!(decode(raw.to_be_bytes()), Err(Error::InvalidFrame));
        }
    }
}
