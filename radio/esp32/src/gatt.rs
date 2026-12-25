// SPDX-License-Identifier: Apache-2.0
//! One-link, fixed-MTU LE attribute server for the BLE probe. The one-byte
//! test value is public and volatile. There is no pairing or privileged action.
//! Bluetooth Core, Vol 3, Part F (ATT) and Part G (GATT).

pub const MTU: usize = 23;
pub const NAME: &[u8] = b"FlintOS";
pub const SERVICE: [u8; 16] = [
    0x01, 0x00, 0x69, 0x6c, 0x66, 0x00, 0x94, 0xb8, 0xab, 0x4c, 0x87, 0x57, 0x41, 0x1d, 0x33, 0x72,
];
pub const VALUE: [u8; 16] = [
    0x02, 0x00, 0x69, 0x6c, 0x66, 0x00, 0x94, 0xb8, 0xab, 0x4c, 0x87, 0x57, 0x41, 0x1d, 0x33, 0x72,
];

const PRIMARY: &[u8] = &[0, 0x28];
const CHAR: &[u8] = &[3, 0x28];
const TYPES: [&[u8]; 7] = [PRIMARY, CHAR, &[0, 0x2a], PRIMARY, PRIMARY, CHAR, &VALUE];
const VALUE_HANDLE: u16 = 7;

fn error(out: &mut [u8; MTU], op: u8, h: u16, code: u8) -> usize {
    let [lo, hi] = h.to_le_bytes();
    out[..5].copy_from_slice(&[1, op, lo, hi, code]);
    5
}

fn attribute(h: u16, value: u8, out: &mut [u8]) -> usize {
    let bytes: &[u8] = match h {
        1 => &[0, 0x18], // GAP
        2 => &[2, 3, 0, 0, 0x2a],
        3 => NAME,
        4 => &[1, 0x18], // GATT
        5 => &SERVICE,
        6 => {
            out[..3].copy_from_slice(&[0x0a, 7, 0]);
            out[3..19].copy_from_slice(&VALUE);
            return 19;
        }
        7 => &[value],
        _ => return 0,
    };
    out[..bytes.len()].copy_from_slice(bytes);
    bytes.len()
}

#[derive(Default)]
pub struct Server {
    pub value: u8,
    pub wrote: bool,
    pub read_back: bool,
}
impl Server {
    /// Process one ATT PDU. Discovery returns a single complete entry at
    /// a time so 128-bit characteristic declarations fit the default MTU.
    pub fn respond(&mut self, pdu: &[u8], out: &mut [u8; MTU]) -> usize {
        let Some(&op) = pdu.first() else {
            return 0;
        };
        if op & 0x40 != 0 || op == 0x1e {
            return 0;
        } // commands and confirmations
        if pdu.len() > MTU || pdu.len() < 3 {
            return error(out, op, 0, 4);
        }
        let start = u16::from_le_bytes([pdu[1], pdu[2]]);
        if op == 2 && pdu.len() == 3 {
            out[..3].copy_from_slice(&[3, MTU as u8, 0]);
            return 3;
        }
        if start == 0 {
            return error(out, op, start, 1);
        }
        match op {
            0x0a if pdu.len() == 3 => {
                let size = attribute(start, self.value, &mut out[1..]);
                if size == 0 {
                    return error(out, op, start, 1);
                }
                if start == VALUE_HANDLE && self.wrote {
                    self.read_back = true;
                }
                out[0] = 0x0b;
                1 + size
            }
            0x12 => {
                if start != VALUE_HANDLE {
                    return error(out, op, start, if start > VALUE_HANDLE { 1 } else { 3 });
                }
                if pdu.len() != 4 {
                    return error(out, op, start, 0x0d);
                }
                self.value = pdu[3];
                self.wrote = true;
                self.read_back = false;
                out[0] = 0x13;
                1
            }
            4 | 6 | 8 | 0x10 if pdu.len() >= 5 => {
                let end = u16::from_le_bytes([pdu[3], pdu[4]]);
                if end < start {
                    return error(out, op, start, 1);
                }
                let ty = &pdu[5..];
                if op == 0x10 && ty != PRIMARY {
                    return error(out, op, start, 0x10);
                }
                for h in start..=end.min(VALUE_HANDLE) {
                    let kind = TYPES[h as usize - 1];
                    let group_end = match h {
                        1 => 3,
                        4 => 4,
                        _ => 7,
                    };
                    let [lo, hi] = h.to_le_bytes();
                    match op {
                        4 if ty.is_empty() => {
                            out[..4].copy_from_slice(&[
                                5,
                                if kind.len() == 2 { 1 } else { 2 },
                                lo,
                                hi,
                            ]);
                            out[4..4 + kind.len()].copy_from_slice(kind);
                            return 4 + kind.len();
                        }
                        6 if kind == PRIMARY && ty.starts_with(PRIMARY) => {
                            let mut uuid = [0; 16];
                            let n = attribute(h, self.value, &mut uuid);
                            if uuid[..n] == ty[2..] {
                                out[..5].copy_from_slice(&[7, lo, hi, group_end, 0]);
                                return 5;
                            }
                        }
                        8 if ty == kind => {
                            let n = attribute(h, self.value, &mut out[4..]);
                            out[..4].copy_from_slice(&[9, (n + 2) as u8, lo, hi]);
                            return 4 + n;
                        }
                        0x10 if kind == PRIMARY => {
                            let n = attribute(h, self.value, &mut out[6..]);
                            out[..6].copy_from_slice(&[0x11, (n + 4) as u8, lo, hi, group_end, 0]);
                            return 6 + n;
                        }
                        _ => {}
                    }
                }
                error(out, op, start, 0x0a)
            }
            _ => error(out, op, start, 6),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discover_write_read_and_reject_oversize() {
        let mut server = Server::default();
        let mut out = [0; MTU];
        assert_eq!(
            server.respond(&[0x10, 5, 0, 255, 255, 0, 0x28], &mut out),
            22
        );
        assert_eq!(out[6..22], SERVICE);
        assert_eq!(server.respond(&[8, 5, 0, 7, 0, 3, 0x28], &mut out), 23);
        assert_eq!(out[7..], VALUE);
        assert_eq!(server.respond(&[0x12, 7, 0, 42], &mut out), 1);
        assert_eq!(server.respond(&[0x12, 7, 0, 1, 2], &mut out), 5);
        assert_eq!(out[4], 0x0d);
        assert_eq!(server.respond(&[0x0a, 7, 0], &mut out), 2);
        assert_eq!(out[..2], [11, 42]);
        assert!(server.read_back);
    }

    #[test]
    fn invalid_handles_and_commands_cannot_change_the_value() {
        let mut server = Server::default();
        let mut out = [0; MTU];
        for pdu in [
            &[0x12, 3, 0, 99][..],
            &[0x12, 8, 0, 99],
            &[0x52, 7, 0, 99],
            &[0x12],
            &[],
        ] {
            server.respond(pdu, &mut out);
        }
        assert!(!server.wrote);
    }
}
