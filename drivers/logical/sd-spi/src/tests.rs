// SPDX-License-Identifier: Apache-2.0

extern crate std;
use super::*;
use std::{collections::VecDeque, sync::Mutex, vec, vec::Vec};

#[derive(Default)]
struct Script {
    replies: Mutex<VecDeque<u8>>,
    sent: Mutex<Vec<u8>>,
    speeds: Mutex<Vec<u32>>,
}

impl Script {
    fn feed(&self, bytes: &[u8]) {
        self.replies.lock().unwrap().extend(bytes);
    }

    fn reply(&self, r1: u8, tail: &[u8]) {
        self.feed(&[0xff; 7]); // command and one-byte turnaround
        self.feed(&[r1]);
        self.feed(tail);
        self.feed(&[0xff]); // trailing clocks after CS release
    }

    fn mount(&self) {
        self.feed(&[0xff; 10]);
        self.reply(1, &[]);
        self.reply(1, &[0, 0, 1, 0xaa]);
        self.reply(1, &[]);
        self.reply(1, &[]);
        self.reply(1, &[]);
        self.reply(1, &[]);
        self.reply(0, &[]);
        self.reply(0, &[0xc0, 0xff, 0x80, 0]);
        let csd = ((1u128 << 126) | (15 << 48)).to_be_bytes();
        self.payload(&csd);
    }

    fn payload(&self, bytes: &[u8]) {
        let mut tail = vec![0xff, 0xfe];
        tail.extend(bytes);
        tail.extend(crc16(bytes).to_be_bytes());
        self.reply(0, &tail);
    }
}

impl PhysicalTransfer for Script {
    fn exchange(&self, tx: &[u8], rx: &mut [u8]) -> BusResult<()> {
        assert_eq!(tx.len(), rx.len());
        assert!(tx.len() <= 64);
        self.sent.lock().unwrap().extend(tx);
        let mut q = self.replies.lock().unwrap();
        for b in rx {
            *b = q.pop_front().unwrap_or(0xff);
        }
        Ok(())
    }

    fn set_speed(&self, speed: BusSpeed) -> BusResult<()> {
        self.speeds.lock().unwrap().push(speed.hz());
        Ok(())
    }
}

#[test]
fn wire_checksums() {
    assert_eq!(packet(0, 0), [0x40, 0, 0, 0, 0, 0x95]);
    assert_eq!(packet(8, 0x1aa), [0x48, 0, 0, 1, 0xaa, 0x87]);
    assert_eq!(crc16(b"123456789"), 0x31c3);
}

#[test]
fn byte_and_block_address_limits() {
    let csd = (9u128 << 80 | 3 << 62 | 2 << 47).to_be_bytes();
    let small = Geometry::decode(csd, false).unwrap();
    assert_eq!(small.sectors, 64);
    assert_eq!(small.address(63, BLOCK), Ok(63 * 512));
    assert_eq!(small.address(63, BLOCK * 2), Err(Error::Range));
    assert!(Geometry::decode(csd, true).is_err());
    let large = Geometry::decode(((1u128 << 126) | (0x3f_ffff << 48)).to_be_bytes(), true).unwrap();
    assert_eq!(large.sectors, 1 << 32);
    assert_eq!(large.address(u32::MAX, BLOCK), Ok(u32::MAX));
    assert_eq!(large.address(u32::MAX, 2 * BLOCK), Err(Error::Range));
}

#[test]
fn removal_releases_cs_and_reinitialization_reads_consecutive_blocks() {
    let selected = core::cell::Cell::new(false);
    let mut card = Card::new(Script::default(), |on| {
        selected.set(on);
        Ok(())
    });
    assert_eq!(card.init(|_| {}), Err(Error::Timeout(0)));
    assert!(!selected.get());
    card.spi.mount();
    let mut delays = Vec::new();
    assert_eq!(card.init(|ms| delays.push(ms)), Ok(16384));
    assert_eq!(delays, [2, 10]);
    assert_eq!(*card.spi.speeds.lock().unwrap(), [400000, 400000, 4000000]);
    card.spi.payload(&[17; BLOCK]);
    card.spi.payload(&[23; BLOCK]);
    let mut data = [0; BLOCK * 2];
    card.read(10, &mut data).unwrap();
    assert_eq!(data[..BLOCK], [17; BLOCK]);
    assert_eq!(data[BLOCK..], [23; BLOCK]);
    for i in [10, 11] {
        assert!(card
            .spi
            .sent
            .lock()
            .unwrap()
            .windows(6)
            .any(|w| w == packet(17, i)));
    }
    assert_eq!(card.read(0, &mut data), Err(Error::Timeout(17)));
    assert_eq!(card.read(0, &mut data), Err(Error::NotReady));
    assert!(!selected.get());
    card.spi.mount();
    card.init(|_| {}).unwrap();
}

#[test]
fn crc_error_invalidates_card_and_range_checks_precede_io() {
    let mut card = Card::new(Script::default(), |_| Ok(()));
    card.spi.mount();
    card.init(|_| {}).unwrap();
    let before = card.spi.sent.lock().unwrap().len();
    for data in [&[][..], &[1], &[0; BLOCK * 2]] {
        assert_eq!(card.write(16383, data), Err(Error::Range));
    }
    assert_eq!(before, card.spi.sent.lock().unwrap().len());
    let mut bad = vec![0xfe];
    bad.extend([0; BLOCK]);
    bad.extend([0, 1]);
    card.spi.reply(0, &bad);
    assert_eq!(card.read(0, &mut [0; BLOCK]), Err(Error::Crc));
    assert_eq!(card.write(1, &[0; BLOCK]), Err(Error::NotReady));
}

#[test]
fn write_checks_token_busy_and_program_status() {
    for (token, status, expected) in [
        (5, 0, Ok(())),
        (0x0b, 0, Err(Error::Token(0x0b))),
        (5, 4, Err(Error::Response(13, 4))),
    ] {
        let mut card = Card::new(Script::default(), |_| Ok(()));
        card.spi.mount();
        card.init(|_| {}).unwrap();
        let mut reply = vec![0xff; 2 + BLOCK + 2];
        reply.push(token);
        if token == 5 {
            reply.extend([0; 64]);
            reply.extend([0xff; 64]);
        }
        card.spi.reply(0, &reply);
        if token == 5 {
            card.spi.reply(0, &[status]);
        }
        let data = [0xa5; BLOCK];
        assert_eq!(card.write(3, &data), expected);
        assert!(card.spi.replies.lock().unwrap().is_empty());
        let mut payload = vec![0xfe];
        payload.extend(data);
        payload.extend(crc16(&data).to_be_bytes());
        assert!(card
            .spi
            .sent
            .lock()
            .unwrap()
            .windows(payload.len())
            .any(|w| w == payload));
    }
}

#[test]
fn removal_mid_read_requires_fresh_init_and_replaces_partial_data() {
    let mut card = Card::new(Script::default(), |_| Ok(()));
    card.spi.mount();
    let count = card.init(|_| {}).unwrap();
    let mut data = [0; 2 * BLOCK];
    card.spi.payload(&[1; BLOCK]);
    assert_eq!(card.read(0, &mut data), Err(Error::Timeout(17)));
    assert_eq!(data[..BLOCK], [1; BLOCK]);
    assert_eq!(card.init(|_| {}), Err(Error::Timeout(0)));
    let sent = card.spi.sent.lock().unwrap().len();
    assert_eq!(card.read(0, &mut data), Err(Error::NotReady));
    assert_eq!(card.write(0, &data), Err(Error::NotReady));
    assert_eq!(card.spi.sent.lock().unwrap().len(), sent);

    card.spi.mount();
    assert_eq!(card.init(|_| {}), Ok(count));
    card.spi.payload(&[2; BLOCK]);
    card.spi.payload(&[3; BLOCK]);
    card.read(0, &mut data).unwrap();
    assert_eq!(data[..BLOCK], [2; BLOCK]);
    assert_eq!(data[BLOCK..], [3; BLOCK]);
}
