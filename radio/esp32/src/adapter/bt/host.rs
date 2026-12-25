// SPDX-License-Identifier: Apache-2.0
//! H4 over the ESP32 virtual HCI. The controller owns callbacks. Only the
//! probe task sends, with one command outstanding and one ATT bearer.
use crate::gatt::{Server, MTU, NAME, SERVICE};

#[repr(C)]
struct Callbacks {
    ready: extern "C" fn(),
    receive: unsafe extern "C" fn(*mut u8, u16) -> i32,
}
extern "C" {
    fn API_vhci_host_register_callback(cb: *const Callbacks) -> i32;
    fn API_vhci_host_check_send_available() -> bool;
    fn API_vhci_host_send_packet(data: *mut u8, len: u16);
}
type Packet = ([u8; 80], usize);
struct Queue {
    packets: [Packet; 8],
    head: usize,
    len: usize,
    overflow: bool,
}
static RX: api::CsCell<Queue> = api::CsCell::new(Queue {
    packets: [([0; 80], 0); 8],
    head: 0,
    len: 0,
    overflow: false,
});
extern "C" fn ready() {}
unsafe extern "C" fn receive(data: *mut u8, n: u16) -> i32 {
    let n = n as usize;
    RX.with(|q| {
        if n > 80 || q.len == q.packets.len() {
            q.overflow = true;
            return -1;
        }
        let i = (q.head + q.len) % q.packets.len();
        core::ptr::copy_nonoverlapping(data, q.packets[i].0.as_mut_ptr(), n);
        q.packets[i].1 = n;
        q.len += 1;
        0
    })
}
static CALLBACKS: Callbacks = Callbacks { ready, receive };
fn next() -> Result<Option<Packet>, &'static str> {
    RX.with(|q| {
        if q.overflow {
            return Err("VHCI queue overflow");
        }
        if q.len == 0 {
            return Ok(None);
        }
        let i = q.head;
        q.head = (i + 1) % q.packets.len();
        q.len -= 1;
        Ok(Some(q.packets[i]))
    })
}
fn send(packet: &mut [u8]) -> Result<(), &'static str> {
    for _ in 0..500 {
        // VHCI copies the packet before returning.
        unsafe {
            if API_vhci_host_check_send_available() {
                API_vhci_host_send_packet(packet.as_mut_ptr(), packet.len() as u16);
                return Ok(());
            }
        }
        api::task::sleep_ms(2);
    }
    Err("VHCI send timeout")
}
fn command(op: u16, args: &[u8]) -> Result<(), &'static str> {
    let [lo, hi] = op.to_le_bytes();
    let mut buf = [0; 36];
    buf[..4].copy_from_slice(&[1, lo, hi, args.len() as u8]);
    buf[4..4 + args.len()].copy_from_slice(args);
    send(&mut buf[..4 + args.len()])?;
    for _ in 0..500 {
        if let Some((p, n)) = next()? {
            match &p[..n] {
                [4, 14, _, _, a, b, status, ..] | [4, 15, _, status, _, a, b, ..]
                    if (*a, *b) == (lo, hi) =>
                {
                    if *status == 0 {
                        return Ok(());
                    }
                    api::log_error!("HCI {} status {}", op, status);
                    return Err("controller rejected command");
                }
                _ => continue,
            }
        }
        api::task::sleep_ms(2);
    }
    api::log_error!("HCI {} timeout", op);
    Err("command timeout")
}

/// Serve one unpaired connection at a time after controller startup.
pub fn run() -> Result<(), &'static str> {
    if unsafe { API_vhci_host_register_callback(&CALLBACKS) } != 0 {
        return Err("VHCI registration");
    }
    command(0x0c03, &[])?;
    command(0x0c01, &[0xff, 0xff, 0xfb, 0xff, 7, 0xf8, 0xbf, 0x3d])?;
    command(0x2001, &[0x1f, 0, 0, 0, 0, 0, 0, 0])?;
    command(0x2006, &[48, 0, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7, 0])?;
    let mut adv = [0; 32];
    adv[..6].copy_from_slice(&[30, 2, 1, 6, 17, 7]);
    adv[6..22].copy_from_slice(&SERVICE);
    adv[22..24].copy_from_slice(&[8, 9]);
    adv[24..31].copy_from_slice(NAME);
    command(0x2008, &adv)?;
    let mut scan = [0; 32];
    scan[..3].copy_from_slice(&[9, 8, 9]);
    scan[3..10].copy_from_slice(NAME);
    command(0x2009, &scan)?;
    loop {
        command(0x200a, &[1])?;
        api::log_info!("BLE advertising enabled for FlintOS");
        let mut server = Server::default();
        let mut link = None;
        loop {
            let Some((p, n)) = next()? else {
                api::task::sleep_ms(2);
                continue;
            };
            match &p[..n] {
                [4, 0x3e, _, 1 | 10, 0, a, b, ..] => {
                    link = Some((*a, *b));
                    api::log_info!("BLE connected");
                }
                [4, 5, _, 0, ..] => break,
                [2, a, b, len, 0, l2, 0, 4, 0, att @ ..]
                    if link == Some((*a, b & 15))
                        && b & 0x30 != 0x10
                        && *len as usize == att.len() + 4
                        && *l2 as usize == att.len() =>
                {
                    let mut payload = [0; MTU];
                    let size = server.respond(att, &mut payload);
                    if size == 0 {
                        continue;
                    }
                    let mut reply = [0; 9 + MTU];
                    reply[..9].copy_from_slice(&[
                        2,
                        *a,
                        b & 15,
                        size as u8 + 4,
                        0,
                        size as u8,
                        0,
                        4,
                        0,
                    ]);
                    reply[9..9 + size].copy_from_slice(&payload[..size]);
                    send(&mut reply[..9 + size])?;
                    if server.read_back {
                        api::log_info!("PASS BLE GATT value {}", server.value);
                        server.read_back = false;
                    }
                }
                _ => {}
            }
        }
    }
}
