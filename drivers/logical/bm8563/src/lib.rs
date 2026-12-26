// SPDX-License-Identifier: Apache-2.0

//! Use [`Bm8563`] to keep calendar time across resets. Supply the addressed
//! I²C device, then read or set all calendar fields together.
//!
//! BM8563 calendar at I2C address 0x51. As in M5Unified's PCF8563_Class,
//! century bit set means 19xx. Read all seven registers together so that
//! the seconds cannot roll over between individual fields.
#![no_std]

use api::bus::{BusError, BusHandle};

pub const ADDR: u8 = 0x51;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    /// Sunday = 0 through Saturday = 6.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Bus(BusError),
    VoltageLow,
    InvalidCalendar,
}

fn decimal(v: u8) -> Result<u8, Error> {
    if v & 15 > 9 || v >> 4 > 9 {
        return Err(Error::InvalidCalendar);
    }
    Ok((v >> 4) * 10 + (v & 15))
}

fn bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}

impl DateTime {
    fn checked(self) -> Result<Self, Error> {
        let days = match self.month {
            2 if self.year != 1900 && self.year & 3 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        };
        if !(1900..=2099).contains(&self.year)
            || self.day == 0
            || self.day > days
            || self.weekday > 6
            || self.hour > 23
            || self.minute > 59
            || self.second > 59
        {
            return Err(Error::InvalidCalendar);
        }
        Ok(self)
    }
}

pub struct Bm8563<'a>(BusHandle<'a>);
impl<'a> Bm8563<'a> {
    /// ```no_run
    /// fn example(bus: api::BusHandle<'_>) {
    ///     let device = bm8563::Bm8563::new(bus);
    /// }
    /// ```
    pub fn new(bus: impl Into<BusHandle<'a>>) -> Self {
        Self(bus.into())
    }

    /// ```no_run
    /// fn example(device: &bm8563::Bm8563<'_>) {
    ///     let time = device.read().unwrap();
    /// }
    /// ```
    pub fn read(&self) -> Result<DateTime, Error> {
        let mut b = [0; 7];
        self.0.read_regs(2, &mut b).map_err(Error::Bus)?;
        if b[0] & 0x80 != 0 {
            return Err(Error::VoltageLow);
        }
        DateTime {
            year: (if b[5] & 0x80 != 0 { 1900 } else { 2000 }) + u16::from(decimal(b[6])?),
            month: decimal(b[5] & 31)?,
            day: decimal(b[3] & 63)?,
            weekday: b[4] & 7,
            hour: decimal(b[2] & 63)?,
            minute: decimal(b[1] & 127)?,
            second: decimal(b[0])?,
        }
        .checked()
    }

    /// Set all calendar fields together, clearing VL without touching alarms or timers.
    ///
    /// ```no_run
    /// fn example(device: &bm8563::Bm8563<'_>, time: bm8563::DateTime) {
    ///     device.set(time).unwrap();
    /// }
    /// ```
    pub fn set(&self, time: DateTime) -> Result<(), Error> {
        let t = time.checked()?;
        self.0
            .write(&[
                2,
                bcd(t.second),
                bcd(t.minute),
                bcd(t.hour),
                bcd(t.day),
                t.weekday,
                bcd(t.month) | if t.year < 2000 { 128 } else { 0 },
                bcd((t.year % 100) as u8),
            ])
            .map_err(Error::Bus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::testing::RegBus;
    const LEAP: DateTime = DateTime {
        year: 2000,
        month: 2,
        day: 29,
        weekday: 2,
        hour: 23,
        minute: 58,
        second: 59,
    };

    #[test]
    fn coherent_burst_and_century() {
        let bus = RegBus::new(&[
            (2, 0x59),
            (3, 0x58),
            (4, 0x23),
            (5, 0x29),
            (6, 2),
            (7, 2),
            (8, 0),
        ]);
        let rtc = Bm8563::new(&bus);
        assert_eq!(rtc.read(), Ok(LEAP));
        assert_eq!(bus.reads(), [2]);
        rtc.set(DateTime { year: 1996, ..LEAP }).unwrap();
        assert_eq!(
            bus.write_bytes(),
            [2, 0x59, 0x58, 0x23, 0x29, 2, 0x82, 0x96]
        );
    }

    #[test]
    fn setting_modern_calendar_clears_voltage_flag_and_century_bit() {
        let bus = RegBus::new(&[
            (2, 0x97), (3, 1), (4, 0x23), (5, 0x26), (6, 6), (7, 0x92), (8, 0x26),
        ]);
        let rtc = Bm8563::new(&bus);
        assert_eq!(rtc.read(), Err(Error::VoltageLow));
        let time = DateTime {
            year: 2026, month: 12, day: 26, weekday: 6, hour: 23, minute: 1, second: 17,
        };
        rtc.set(time).unwrap();
        let bytes = bus.write_bytes();
        assert_eq!(bytes, [2, 0x17, 1, 0x23, 0x26, 6, 0x12, 0x26]);
        // RegBus records multi-byte writes without applying auto-increment.
        let registers = core::array::from_fn::<_, 7, _>(|i| (bytes[0] + i as u8, bytes[i + 1]));
        let after_reset = RegBus::new(&registers);
        assert_eq!(Bm8563::new(&after_reset).read(), Ok(time));
    }

    #[test]
    fn reject_bad_dates_before_writing() {
        let bus = RegBus::new(&[]);
        for t in [
            DateTime { year: 1900, ..LEAP },
            DateTime { year: 2100, ..LEAP },
            DateTime { weekday: 7, ..LEAP },
            DateTime { hour: 24, ..LEAP },
            DateTime { month: 13, ..LEAP },
        ] {
            assert_eq!(Bm8563::new(&bus).set(t), Err(Error::InvalidCalendar));
        }
        assert!(bus.write_bytes().is_empty());
    }

    #[test]
    fn voltage_loss_precedes_invalid_bcd() {
        for (sec, error) in [
            (0xff, Error::VoltageLow),
            (0x1a, Error::InvalidCalendar),
            (0x60, Error::InvalidCalendar),
        ] {
            let bus = RegBus::new(&[(2, sec), (3, 0), (4, 0), (5, 1), (6, 0), (7, 1), (8, 0)]);
            assert_eq!(Bm8563::new(&bus).read(), Err(error));
        }
    }
}
