// SPDX-License-Identifier: Apache-2.0

//! TWAI (CAN 2.0): the ESP32's CAN controller, an SJA1000-style core.
//!
//! Standard and extended data frames at 125 kbit/s. Single-shot
//! transmission, polling and a single PeliCAN acceptance filter.
//!
//! # How the loopback works, without a wire or a transceiver
//!
//! Two mechanisms combine:
//!
//! - **Self-test mode** (`MODE.STM`) lets a transmission *complete* with no
//!   acknowledgement — normally another node must ACK or the frame is retried
//!   forever. A **self-reception request** (`CMD.SRR`) transmits and receives
//!   the same frame at once.
//! - The transmitted bits still have to reach the RX input. Routed through the
//!   GPIO matrix, the controller's TX **output** and RX **input** signals land
//!   on the *same pad*, so what it drives it reads back. Real analog path
//!   (pad → pad), no internal register loopback.
//!
//! So a single ESP32, one pin, tests the whole controller: bit timing, framing,
//! CRC, the TX and RX buffers.
//!
//! External arbitration and acknowledgement need a transceiver and peer.
//!
//! # Register facts
//!
//! `DR_REG_CAN_BASE` = `0x3FF6B000`, from esp-idf `soc/soc.h`. The register
//! layout is `soc/twai_struct.h` (each 8-bit SJA1000 register in the low byte
//! of a 32-bit word); the sequences are `hal/twai_ll.h`.
//!
//! | Register | Offset | Fields |
//! |---|---|---|
//! | `MODE` | `0x00` | `RM` 0, `LOM` 1, `STM` 2, `AFM` 3 |
//! | `CMD` | `0x04` | `TR` 0, `AT` 1, `RRB` 2, `CDO` 3, `SRR` 4 |
//! | `STATUS` | `0x08` | `RBS` 0, `DOS` 1, `TBS` 2, `TCS` 3, `RS` 4, `TS` 5, `ES` 6, `BS` 7 |
//! | `INT_ENA` | `0x10` | interrupt enables, all cleared |
//! | `BUS_TIMING_0` | `0x18` | `BRP` `[5:0]`, `SJW` `[7:6]` |
//! | `BUS_TIMING_1` | `0x1C` | `TSEG1` `[3:0]`, `TSEG2` `[6:4]`, `SAM` 7 |
//! | `DATA[0..13]` | `0x40..0x74` | TX/RX buffer; ACR/AMR in reset mode |
//! | `CLOCK_DIVIDER` | `0x7C` | `CD` `[2:0]`, `CO` 3, `CM` 7 (PeliCAN) |

#![no_std]

use hal::bus::BusResult;
use hal::pinmux::{PinConfig, PinMux, Signal};
use soc_esp32::{dport, poll, reg, Esp32PinMux};

const CAN_BASE: u32 = 0x3FF6_B000;

#[allow(clippy::identity_op)]
const MODE: u32 = CAN_BASE + 0x00;
const CMD: u32 = CAN_BASE + 0x04;
const STATUS: u32 = CAN_BASE + 0x08;
const INT_ENA: u32 = CAN_BASE + 0x10;
const BUS_TIMING_0: u32 = CAN_BASE + 0x18;
const BUS_TIMING_1: u32 = CAN_BASE + 0x1C;
const DATA0: u32 = CAN_BASE + 0x40;
const CLOCK_DIVIDER: u32 = CAN_BASE + 0x7C;

// MODE bits.
const MODE_RM: u32 = 1 << 0;
const MODE_LOM: u32 = 1 << 1;
const MODE_STM: u32 = 1 << 2;
const MODE_AFM: u32 = 1 << 3;

// CMD bits.
const CMD_RRB: u32 = 1 << 2;
const CMD_CDO: u32 = 1 << 3;
const CMD_SRR: u32 = 1 << 4;

// STATUS bits.
const STATUS_RBS: u32 = 1 << 0;

// CLOCK_DIVIDER: PeliCAN layout (CM, bit 7) with CLKOUT disabled (CO, bit 3).
const CDR_PELICAN_NO_CLKOUT: u32 = (1 << 7) | (1 << 3);

/// Bus timing for 125 kbit/s at the 80 MHz APB source. Encoded as the SJA1000
/// wants it: every field is its value minus one, `brp` additionally halved.
///
/// From `TWAI_TIMING_CONFIG_125KBITS`: brp 32, sjw 3, tseg1 15, tseg2 4. Bit
/// time = brp·(1+tseg1+tseg2)/80 MHz = 32·20/80 MHz = 8 µs.
const BTR0_125K: u32 = (32 / 2 - 1) | ((3 - 1) << 6); // brp=15, sjw=2 -> 0x8F
const BTR1_125K: u32 = (15 - 1) | ((4 - 1) << 4); // tseg1=14, tseg2=3 -> 0x3E

/// Poll timeout for a self-reception. A 125 kbit/s standard frame is well under
/// a millisecond; this absorbs interrupts and still fails a dead controller.
const RX_TIMEOUT_US: u64 = 200_000;

/// Data frame. The original self-reception API defaults to an 11-bit ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Frame<I = u16> {
    pub id: I,
    pub len: u8,
    pub data: [u8; 8],
}

/// Operating mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Requires a peer to acknowledge every frame.
    Normal,
    /// Transmits without an acknowledgement, and can receive its own frame.
    SelfTest,
    /// Receives only, never acknowledges or transmits.
    ListenOnly,
}

impl Mode {
    /// The `MODE` bits for this mode, always with the single-filter bit.
    const fn mode_bits(self) -> u32 {
        MODE_AFM
            | match self {
                Mode::Normal => 0,
                Mode::SelfTest => MODE_STM,
                Mode::ListenOnly => MODE_LOM,
            }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TwaiError {
    Timeout,
    BusOff,
    Failed,
    InvalidFrame,
    WrongMode,
    Overrun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Id {
    Standard(u16),
    Extended(u32),
}

impl Id {
    fn aligned(self) -> Result<u32, TwaiError> {
        match self {
            Id::Standard(n) if n <= 0x7ff => Ok(u32::from(n) << 21),
            Id::Extended(n) if n <= 0x1fff_ffff => Ok(n << 3),
            _ => Err(TwaiError::InvalidFrame),
        }
    }
}

/// Single hardware filter. The two formats share comparator bits, so a
/// matching prefix from the other format can pass. Check the received Id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    code: u32,
    mask: u32,
}
impl Filter {
    pub const ALL: Self = Self {
        code: 0,
        mask: u32::MAX,
    };
    /// Set a bit in compare for each identifier bit that must match.
    pub fn matching(id: Id, compare: u32) -> Result<Self, TwaiError> {
        let bits = match id {
            Id::Standard(_) if compare <= 0x7ff => compare << 21,
            Id::Extended(_) if compare <= 0x1fff_ffff => compare << 3,
            _ => return Err(TwaiError::InvalidFrame),
        };
        Ok(Self {
            code: id.aligned()?,
            mask: !bits,
        })
    }
}

fn encode(frame: &Frame<Id>) -> Result<([u8; 13], usize), TwaiError> {
    let len = usize::from(frame.len);
    if len > 8 {
        return Err(TwaiError::InvalidFrame);
    }
    let mut buf = [0; 13];
    let extended = matches!(frame.id, Id::Extended(_));
    let start = if extended { 5 } else { 3 };
    buf[0] = frame.len | if extended { 0x80 } else { 0 };
    buf[1..start].copy_from_slice(&frame.id.aligned()?.to_be_bytes()[..start - 1]);
    buf[start..start + len].copy_from_slice(&frame.data[..len]);
    Ok((buf, start + len))
}

fn decode(buf: &[u8; 13]) -> Result<Frame<Id>, TwaiError> {
    if buf[0] & 0x40 != 0 {
        return Err(TwaiError::InvalidFrame);
    }
    let len = (buf[0] & 15).min(8);
    let (id, start) = if buf[0] & 128 != 0 {
        (
            Id::Extended(u32::from_be_bytes([buf[1], buf[2], buf[3], buf[4]]) >> 3),
            5,
        )
    } else {
        (Id::Standard(u16::from_be_bytes([buf[1], buf[2]]) >> 5), 3)
    };
    let mut data = [0; 8];
    let n = usize::from(len);
    data[..n].copy_from_slice(&buf[start..start + n]);
    Ok(Frame { id, len, data })
}

const TBS: u32 = 4;
const TCS: u32 = 8;
const BUS_OFF: u32 = 128;
const OVERRUN: u32 = 2;

fn status_result(status: u32) -> Result<u32, TwaiError> {
    if status & BUS_OFF != 0 {
        Err(TwaiError::BusOff)
    } else {
        Ok(status)
    }
}

pub struct Twai {
    mode: Mode,
}

impl Twai {
    /// Bring the controller up in `mode`, with TX on `tx_pin` and RX on
    /// `rx_pin`. For an on-chip loopback pass the same pin for both and
    /// [`Mode::SelfTest`].
    ///
    /// # Safety
    /// Takes exclusive ownership of the TWAI registers and the two pads.
    pub unsafe fn new(tx_pin: u8, rx_pin: u8, mode: Mode) -> BusResult<Self> {
        Self::filtered(tx_pin, rx_pin, mode, Filter::ALL)
    }

    /// Set the acceptance filter while in reset.
    ///
    /// # Safety
    /// Same exclusive register and pad ownership as new.
    pub unsafe fn filtered(tx_pin: u8, rx_pin: u8, mode: Mode, filter: Filter) -> BusResult<Self> {
        let mux = Esp32PinMux::new();
        mux.can_route(Signal::CanTx, tx_pin)?;
        mux.can_route(Signal::CanRx, rx_pin)?;
        dport::enable(dport::ClockBit::TWAI);
        mux.route(Signal::CanTx, tx_pin, PinConfig::PUSH_PULL)?;
        mux.route(Signal::CanRx, rx_pin, PinConfig::PUSH_PULL)?;

        // Everything below is configured in reset mode; the core only accepts
        // it there.
        write8(MODE, MODE_RM);
        // PeliCAN register layout; without it the acceptance filter and buffers
        // are laid out the older BasicCAN way and none of the offsets match.
        write8(CLOCK_DIVIDER, CDR_PELICAN_NO_CLKOUT);
        write8(BUS_TIMING_0, BTR0_125K);
        write8(BUS_TIMING_1, BTR1_125K);
        for (i, b) in filter
            .code
            .to_be_bytes()
            .into_iter()
            .chain(filter.mask.to_be_bytes())
            .enumerate()
        {
            write8(DATA0 + i as u32 * 4, u32::from(b));
        }
        // No interrupts — this driver polls.
        write8(INT_ENA, 0);
        // Mode bits (self-test / listen-only / single filter), still in reset.
        write8(MODE, MODE_RM | mode.mode_bits());

        // Leave reset: the controller is now on the bus (or its own pad).
        write8(MODE, mode.mode_bits());

        // Never release an empty RX buffer. Only consume after STATUS_RBS.
        write8(CMD, CMD_CDO);

        Ok(Self { mode })
    }

    /// Transmit `frame` as a self-reception and return the copy the controller
    /// receives. Requires [`Mode::SelfTest`].
    ///
    /// Safe: drives the TWAI TX/RX buffers a held `Twai` owns; `frame` encodes
    /// to a bounded buffer.
    pub fn self_reception(&self, frame: &Frame) -> Result<Frame, TwaiError> {
        if self.mode != Mode::SelfTest {
            return Err(TwaiError::WrongMode);
        }
        self.send(&Frame {
            id: Id::Standard(frame.id),
            len: frame.len,
            data: frame.data,
        })?;
        let f = self.receive()?;
        let Id::Standard(id) = f.id else {
            return Err(TwaiError::InvalidFrame);
        };
        Ok(Frame {
            id,
            len: f.len,
            data: f.data,
        })
    }

    fn wait(&self, bits: u32) -> Result<u32, TwaiError> {
        let mut status = 0;
        poll::until_us(RX_TIMEOUT_US, || {
            status = unsafe { read8(STATUS) };
            status & (bits | BUS_OFF) != 0
        })
        .map_err(|_| TwaiError::Timeout)?;
        status_result(status)
    }

    /// One attempt. SelfTest additionally requests a local copy through the filter.
    pub fn send(&self, frame: &Frame<Id>) -> Result<(), TwaiError> {
        let cmd = match self.mode {
            Mode::ListenOnly => return Err(TwaiError::WrongMode),
            Mode::SelfTest => CMD_SRR | 2,
            Mode::Normal => 3,
        };
        let (bytes, n) = encode(frame)?;
        self.wait(TBS)?;
        unsafe {
            for (i, b) in bytes[..n].iter().enumerate() {
                write8(DATA0 + i as u32 * 4, u32::from(*b));
            }
            write8(CMD, cmd);
        }
        if self.wait(TBS)? & TCS == 0 {
            return Err(TwaiError::Failed);
        }
        Ok(())
    }

    /// Wait up to 200 ms. Consume and reject remote frames.
    pub fn receive(&self) -> Result<Frame<Id>, TwaiError> {
        let status = self.wait(STATUS_RBS | OVERRUN)?;
        let mut buf = [0; 13];
        unsafe {
            if status & OVERRUN != 0 {
                write8(CMD, CMD_CDO);
                return Err(TwaiError::Overrun);
            }
            for (i, b) in buf.iter_mut().enumerate() {
                *b = read8(DATA0 + i as u32 * 4) as u8;
            }
            write8(CMD, CMD_RRB);
        }
        decode(&buf)
    }
}

#[inline]
unsafe fn write8(addr: u32, val: u32) {
    reg::write(addr as *mut u32, val & 0xFF);
}

unsafe fn read8(addr: u32) -> u32 {
    reg::read(addr as *mut u32) & 0xFF
}

// ── Into the application's one error type (#103) ────────────────────────────

impl From<TwaiError> for hal::Error {
    fn from(e: TwaiError) -> Self {
        match e {
            TwaiError::Timeout => Self::Other("twai: timeout"),
            TwaiError::BusOff => Self::Other("twai: bus off"),
            TwaiError::Failed => Self::Other("twai: transmission failed"),
            TwaiError::WrongMode => Self::Other("twai: wrong mode"),
            TwaiError::InvalidFrame => Self::Other("twai: invalid data frame"),
            TwaiError::Overrun => Self::Other("twai: RX overrun"),
        }
    }
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_addresses_match_the_struct() {
        assert_eq!(MODE, 0x3FF6_B000);
        assert_eq!(CMD, 0x3FF6_B004);
        assert_eq!(STATUS, 0x3FF6_B008);
        assert_eq!(BUS_TIMING_0, 0x3FF6_B018);
        assert_eq!(BUS_TIMING_1, 0x3FF6_B01C);
        assert_eq!(DATA0, 0x3FF6_B040);
        assert_eq!(CLOCK_DIVIDER, 0x3FF6_B07C);
    }

    #[test]
    fn the_125k_timing_encodes_value_minus_one() {
        // brp 32 -> 32/2-1 = 15; sjw 3 -> 2 at `[7:6]`; so 0x8F.
        assert_eq!(BTR0_125K, 0x8F);
        // tseg1 15 -> 14; tseg2 4 -> 3 at `[6:4]`; sam 0; so 0x3E.
        assert_eq!(BTR1_125K, 0x3E);
    }

    #[test]
    fn pelican_mode_is_bit_seven_and_clkout_is_off() {
        // Getting CM wrong leaves the core in BasicCAN, where the buffer and
        // filter live at different offsets and every frame is malformed.
        assert_eq!(CDR_PELICAN_NO_CLKOUT, 0x88);
    }

    #[test]
    fn self_test_mode_sets_stm_and_the_single_filter_bit() {
        assert_eq!(Mode::SelfTest.mode_bits(), MODE_STM | MODE_AFM);
        assert_eq!(Mode::Normal.mode_bits(), MODE_AFM);
        assert_eq!(Mode::ListenOnly.mode_bits(), MODE_LOM | MODE_AFM);
        assert_eq!(MODE_STM, 1 << 2);
    }

    #[test]
    fn a_standard_frame_round_trips_through_the_buffer_format() {
        // The identifier is left-justified: top eight bits in byte 1, low three
        // in bits `[7:5]` of byte 2. A right-justified encoding would move every
        // ID by three bits and still look like a valid frame.
        let f = Frame {
            id: Id::Standard(0x2AB),
            len: 5,
            data: [0x11, 0x22, 0x33, 0x44, 0x55, 0, 0, 0],
        };
        let (buf, n) = encode(&f).unwrap();
        assert_eq!(n, 8);
        assert_eq!(buf[0] & 0x0F, 5); // DLC
        assert_eq!(buf[1], (0x2AB >> 3) as u8);
        assert_eq!(
            buf[2] & 0x1F,
            0,
            "the low five bits of byte 2 are not the ID"
        );
        assert_eq!(decode(&buf).unwrap(), f);
    }

    #[test]
    fn the_max_length_frame_does_not_run_off_the_buffer() {
        let f = Frame {
            id: Id::Standard(0x7FF),
            len: 8,
            data: [1, 2, 3, 4, 5, 6, 7, 8],
        };
        let (buf, n) = encode(&f).unwrap();
        assert_eq!(n, 11);
        assert_eq!(decode(&buf).unwrap(), f);
        // A DLC claiming more than 8 must be clamped, not read past the buffer.
        let mut over = buf;
        over[0] = 0x0F; // DLC 15
        assert_eq!(decode(&over).unwrap().len, 8);
    }

    #[test]
    fn the_command_bits_are_distinct() {
        assert_eq!(CMD_SRR, 1 << 4);
        assert_eq!(CMD_RRB, 1 << 2);
        assert_eq!(CMD_CDO, 1 << 3);
        assert_eq!(STATUS_RBS, 1 << 0);
    }

    #[test]
    fn extended_wire_order_and_bounds() {
        let mut f = Frame {
            id: Id::Extended(0x1234567),
            len: 8,
            data: [9; 8],
        };
        let (mut b, n) = encode(&f).unwrap();
        assert_eq!(n, 13);
        assert_eq!(&b[..5], &[0x88, 0x09, 0x1a, 0x2b, 0x38]);
        assert_eq!(decode(&b), Ok(f));
        b[0] |= 64;
        assert_eq!(decode(&b), Err(TwaiError::InvalidFrame));
        f.len = 9;
        assert!(encode(&f).is_err());
        assert!(Id::Extended(1 << 29).aligned().is_err());
        assert!(Id::Standard(2048).aligned().is_err());
    }

    #[test]
    fn filters_and_bus_off() {
        assert_eq!(
            Filter::matching(Id::Extended(1), 0x1fff_ffff).unwrap(),
            Filter { code: 8, mask: 7 }
        );
        assert_eq!(
            Filter::matching(Id::Standard(3), 0x7fe).unwrap().mask,
            0x3fffff
        );
        assert!(Filter::matching(Id::Standard(0), 2048).is_err());
        assert_eq!(
            status_result(BUS_OFF | TBS | TCS | STATUS_RBS),
            Err(TwaiError::BusOff)
        );
    }
}
