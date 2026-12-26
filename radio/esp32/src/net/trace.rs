// SPDX-License-Identifier: Apache-2.0
//! Capture DHCP timing in RAM. No network identifiers or packet contents are printed.

// Ethernet, IPv4, UDP and the fixed BOOTP header precede DHCP options.
// Ignore truncated packets, unrelated UDP traffic and fragmented datagrams.
fn message(frame: &[u8], tx: bool) -> Option<(u8, u32)> {
    if frame.get(12..14)? != [8, 0] {
        return None;
    }
    let ip = &frame[14..];
    let h = (ip.first()? & 15) as usize * 4;
    if ip[0] >> 4 != 4 || h < 20 || *ip.get(9)? != 17 || ip[6] & 63 != 0 || ip[7] != 0 {
        return None;
    }
    let udp = ip.get(h..u16::from_be_bytes([ip[2], ip[3]]) as usize)?;
    let ports = if tx { [0, 68, 0, 67] } else { [0, 67, 0, 68] };
    if udp.get(..4)? != ports {
        return None;
    }
    let b = udp.get(8..u16::from_be_bytes(udp.get(4..6)?.try_into().ok()?) as usize)?;
    if b.get(236..240)? != [99, 130, 83, 99] {
        return None;
    }
    let xid = u32::from_be_bytes(b[4..8].try_into().ok()?);
    let mut options = &b[240..];
    while let Some((&code, rest)) = options.split_first() {
        match code {
            0 => options = rest,
            255 => break,
            _ => {
                let (&len, data) = rest.split_first()?;
                if code == 53 && len == 1 {
                    return Some((*data.first()?, xid));
                }
                options = data.get(len as usize..)?;
            }
        }
    }
    None
}

#[cfg(target_os = "none")]
pub(crate) use target::*;

#[cfg(target_os = "none")]
mod target {
    use api::time::now_us;
    use kernel::smp::Spinlock;

    #[derive(Copy, Clone)]
    struct Entry {
        us: u32,
        kind: u8,
        tx: bool,
        matched: bool,
        len: u16,
        result: i32,
    }
    const EMPTY: Entry = Entry {
        us: 0,
        kind: 0,
        tx: false,
        matched: false,
        len: 0,
        result: 0,
    };
    struct Trace {
        origin: Option<u64>,
        xid: Option<u32>,
        ready: u32,
        poll: u32,
        n: usize,
        events: [Entry; 16],
    }
    const INIT: Trace = Trace {
        origin: None,
        xid: None,
        ready: 0,
        poll: 0,
        n: 0,
        events: [EMPTY; 16],
    };
    static TRACE: Spinlock<Trace> = Spinlock::new(INIT);

    pub(crate) fn associated() {
        let at = now_us();
        TRACE.with(|t| {
            *t = INIT;
            t.origin = Some(at);
        });
    }
    pub(crate) fn registered() {
        TRACE.with(|t| {
            if let Some(start) = t.origin {
                t.ready = (now_us() - start) as u32
            }
        });
    }
    pub(crate) fn before_poll() {
        let Some(start) = TRACE.with(|t| t.origin) else {
            return;
        };
        if cfg!(feature = "dhcp-delay") {
            while now_us() - start < 25_000 {
                api::task::sleep_ms(1);
            }
        }
        TRACE.with(|t| t.poll = (now_us() - start) as u32);
    }
    pub(crate) fn packet(at: u64, frame: &[u8], tx: bool, result: i32) {
        let Some((kind, xid)) = super::message(frame, tx) else {
            return;
        };
        TRACE.with(|t| {
            let Some(start) = t.origin else {
                return;
            };
            if at < start {
                return;
            }
            if tx {
                t.xid = Some(xid);
            }
            if let Some(e) = t.events.get_mut(t.n) {
                *e = Entry {
                    us: (at - start) as u32,
                    kind,
                    tx,
                    matched: t.xid == Some(xid),
                    len: frame.len() as u16,
                    result,
                };
            }
            t.n += 1;
        });
    }
    pub(crate) fn finish(ok: bool) {
        let end = now_us();
        let t = TRACE.with(|t| core::mem::replace(t, INIT));
        let Some(start) = t.origin else {
            return;
        };
        api::log_info!(
            "[dh] delay={} ready={} poll={} end={} ok={} n={}",
            cfg!(feature = "dhcp-delay") as u8,
            t.ready,
            t.poll,
            end.saturating_sub(start),
            ok as u8,
            t.n
        );
        for e in t.events.iter().take(t.n) {
            api::log_info!(
                "[dh] us={} tx={} type={} match={} len={} rc={}",
                e.us,
                e.tx as u8,
                e.kind,
                e.matched as u8,
                e.len,
                e.result
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn classify_dhcp_without_overreading_truncated_options() {
        let mut f = [0u8; 290];
        f[12..18].copy_from_slice(&[8, 0, 0x45, 0, 1, 20]);
        f[23] = 17;
        f[34..40].copy_from_slice(&[0, 68, 0, 67, 1, 0]);
        f[46..50].copy_from_slice(&[1, 2, 3, 4]);
        f[278..].copy_from_slice(&[99, 130, 83, 99, 0, 1, 1, 0, 53, 1, 1, 255]);
        assert_eq!(message(&f, true), Some((1, 0x01020304)));
        assert_eq!(message(&f, false), None);
        for i in 0..f.len() {
            assert_eq!(message(&f[..i], true), None);
        }
        f[34..38].copy_from_slice(&[0, 67, 0, 68]);
        f[288] = 2;
        assert_eq!(message(&f, false), Some((2, 0x01020304)));
        f[284] = 200;
        assert_eq!(message(&f, false), None);
    }
}
