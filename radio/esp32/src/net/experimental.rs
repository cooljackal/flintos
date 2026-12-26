// SPDX-License-Identifier: Apache-2.0
//! Experimental Xarxa station. Only the packet adapter depends on the radio.
use super::{tx_raw, RxQueue, MTU};
use xarxa::driver::{Capabilities, Driver, DriverBuf, HardwareAddress, RxWanted};

struct Port<'a> {
    mac: [u8; 6],
    queue: &'a RxQueue,
    spare: Option<DriverBuf>,
}

impl Driver for Port<'_> {
    fn hardware_address(&self) -> HardwareAddress {
        HardwareAddress::Ethernet(self.mac)
    }
    fn capabilities(&self) -> Capabilities {
        let mut c = Capabilities::default();
        c.max_transmission_unit = MTU;
        c
    }
    fn rx_wanted(&mut self) -> RxWanted {
        let starved = self.spare.is_none();
        RxWanted {
            count: usize::from(starved),
            starved,
        }
    }
    fn rx_give(&mut self, buf: DriverBuf) {
        self.spare = Some(buf);
    }
    fn receive(&mut self) -> Option<DriverBuf> {
        let buf = self.spare.as_mut()?;
        self.queue.pop_with(|frame| {
            buf.set_len(frame.len());
            buf.copy_from_slice(frame);
        })?;
        self.spare.take()
    }
    fn can_transmit(&mut self) -> bool {
        true
    }
    fn transmit(&mut self, buf: DriverBuf) -> Result<(), DriverBuf> {
        tx_raw(&buf);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xarxa::{Pool, StaticPool};
    #[test]
    fn starvation_preserves_frames_and_empty_reads_keep_the_spare() {
        static POOL: StaticPool<MTU, 1> = StaticPool::new();
        let q = RxQueue::new();
        let mut port = Port {
            mac: [2; 6],
            queue: &q,
            spare: None,
        };
        assert!(q.push(&[9; MTU]));
        assert!(port.receive().is_none());
        port.rx_give(POOL.alloc().unwrap());
        let packet = port.receive().unwrap();
        assert_eq!(&*packet, &[9; MTU]);
        assert!(POOL.alloc().is_none());
        drop(packet);
        port.rx_give(POOL.alloc().unwrap());
        assert!(port.receive().is_none());
        assert_eq!(port.rx_wanted().count, 0);
        assert!(q.push(&[7; 42]));
        assert_eq!(&*port.receive().unwrap(), &[7; 42]);
        assert!(port.rx_wanted().starved);
    }
}

#[cfg(target_os = "none")]
pub use target::{Client, Resources};

#[cfg(target_os = "none")]
mod target {
    use super::super::{
        esp_wifi_internal_reg_rxcb, gateway_request, rx_trampoline, station_mac, status_ready,
        Lease, Probe, IF_STA, RX_QUEUE,
    };
    use super::*;
    use api::timer::now_ms;
    use xarxa::wire::IpAddr;
    use xarxa::{
        dns::{DnsClient, GetQueryResultError},
        iface::{dhcpv4::DhcpConfig, IfaceHandle},
        tcp::TcpHandle,
        time::Instant,
        wire::DnsType,
        Stack, StaticPool,
    };

    pub struct Resources {
        port: Port<'static>,
        rx: [u8; 2048],
        tx: [u8; 512],
    }

    impl Resources {
        pub fn station() -> Self {
            Self {
                port: Port {
                    mac: station_mac(),
                    queue: &RX_QUEUE,
                    spare: None,
                },
                rx: [0; 2048],
                tx: [0; 512],
            }
        }
    }

    pub struct Client<'a> {
        stack: Stack<'a>,
        iface: IfaceHandle,
        tcp: TcpHandle,
    }

    impl<'a> Client<'a> {
        pub fn new(res: &'a mut Resources) -> Result<Self, &'static str> {
            // Xarxa needs a permanent pool. Allocate once per boot after radio
            // initialization and retain the stack across reconnects.
            use portable_atomic::{AtomicBool, Ordering};
            static TAKEN: AtomicBool = AtomicBool::new(false);
            if TAKEN.swap(true, Ordering::AcqRel) {
                return Err("station already initialized");
            }
            type Packets = StaticPool<MTU, 4>;
            // SAFETY: one aligned allocation, written before use, never freed or
            // exposed again. Stack owns the only mutable reference.
            let pool = unsafe {
                let p = kernel::heap::alloc(size_of::<Packets>(), align_of::<Packets>())
                    .cast::<Packets>();
                if p.is_null() {
                    return Err("no heap for packet pool");
                }
                p.write(Packets::new());
                &mut *p
            };
            let mut stack = Stack::new(pool, api::time::now_us());
            let iface = stack
                .add_iface_borrowed(&mut res.port)
                .map_err(|_| "interface")?;
            let tcp = stack
                .add_tcp_socket_with_bufs(&mut res.rx, &mut res.tx)
                .map_err(|_| "TCP capacity")?;
            Ok(Self { stack, iface, tcp })
        }

        fn poll(&mut self, deadline: u64) -> Result<(), &'static str> {
            if !crate::station::link_up() {
                return Err("link lost");
            }
            if now_ms() >= deadline {
                return Err("Xarxa timeout");
            }
            self.stack.poll(clock());
            Ok(())
        }

        fn lease(&mut self) -> Option<Lease> {
            let iface = self.stack.iface(self.iface);
            let l = iface.dhcpv4_lease()?;
            Some(Lease {
                ip: l.address.address().octets(),
                prefix_len: l.address.prefix_len(),
                router: l.router.map(|a| a.octets()),
                dns: l.dns_servers.first().map(|a| a.octets()),
            })
        }

        pub fn service(
            &mut self,
            mut keep: impl FnMut(&Probe) -> bool,
        ) -> Result<Probe, &'static str> {
            RX_QUEUE.discard_pending();
            #[cfg(feature = "loss-test")]
            super::super::stress_rx();
            // SAFETY: the associated station uses the same permanent callback
            // and bounded receive ring as the default backend.
            if unsafe { esp_wifi_internal_reg_rxcb(IF_STA, rx_trampoline) } != 0 {
                return Err("rx callback");
            }
            #[cfg(feature = "dhcp-trace")]
            super::super::trace::registered();
            self.stack.tcp_socket(self.tcp).abort();
            let mut cfg = DhcpConfig::default();
            if cfg!(feature = "short-lease") {
                cfg.max_lease_duration = Some(xarxa::time::Duration::from_millis(40000));
            }
            self.stack
                .iface(self.iface)
                .set_dhcpv4(Some(cfg))
                .map_err(|_| "DHCP configuration")?;
            let mut secure = cfg!(feature = "https");
            #[cfg(feature = "dhcp-trace")]
            super::super::trace::before_poll();
            let mut start = now_ms();
            let mut completed = 0u32;
            loop {
                let deadline = start
                    + if cfg!(feature = "https") {
                        45000
                    } else {
                        20000
                    };
                let lease = loop {
                    self.poll(deadline)?;
                    if let Some(lease) = self.lease() {
                        break lease;
                    }
                    api::task::sleep_ms(20);
                };
                #[cfg(feature = "dhcp-trace")]
                if completed == 0 { super::super::trace::finish(true); }
                api::log_info!("[xarxa] DHCP configured");
                let server = lease.dns.ok_or("no DNS server")?;
                let mut dns = DnsClient::new(&mut self.stack, &[IpAddr::V4(server.into())])
                    .map_err(|_| "DNS capacity")?;
                let result = self.exchange(&mut dns, lease, secure, deadline);
                dns.remove(&mut self.stack);
                let mut probe = result?;
                self.stack.tcp_socket(self.tcp).close();
                self.poll(deadline)?;
                completed = completed.saturating_add(1);
                api::log_info!(
                    "[bench] exchange={} tls={} status=200 elapsed_ms={}",
                    completed,
                    secure,
                    now_ms() - start
                );
                let mut refresh = 0;
                loop {
                    self.poll(u64::MAX)?;
                    probe.lease = self.lease().ok_or("lease lost")?;
                    if now_ms() >= refresh {
                        if !keep(&probe) {
                            return Ok(probe);
                        }
                        if let Some(router) = probe.lease.router {
                            tx_raw(&gateway_request(station_mac(), probe.lease.ip, router));
                        }
                        refresh = now_ms() + 30000;
                    }
                    if cfg!(feature = "soak") && now_ms() - start >= 60000 {
                        break;
                    }
                    api::task::sleep_ms(20);
                }
                self.stack.tcp_socket(self.tcp).abort();
                self.poll(u64::MAX)?;
                secure = !secure;
                start = now_ms();
            }
        }

        fn exchange(
            &mut self,
            dns: &mut DnsClient,
            lease: Lease,
            secure: bool,
            deadline: u64,
        ) -> Result<Probe, &'static str> {
            let q = dns
                .start_query(&mut self.stack, "example.com", DnsType::A)
                .map_err(|_| "DNS start")?;
            let ip = loop {
                self.poll(deadline)?;
                let _ = dns.poll(&mut self.stack, clock());
                match dns.get_query_result(q) {
                    Ok(addrs) => {
                        break addrs
                            .into_iter()
                            .next()
                            .map(|IpAddr::V4(v)| v)
                            .ok_or("no A record")?
                    }
                    Err(GetQueryResultError::Pending) => api::task::sleep_ms(20),
                    Err(_) => return Err("DNS failed"),
                }
            };
            api::log_info!("[xarxa] DNS resolved");
            let local = 49152 + (api::time::now_us() as u16 & 0x3fff);
            self.stack
                .tcp_socket(self.tcp)
                .connect((ip, if secure { 443 } else { 80 }), local)
                .map_err(|_| "TCP start")?;
            loop {
                self.poll(deadline)?;
                if self.stack.tcp_socket(self.tcp).may_send() {
                    break;
                }
                api::task::sleep_ms(20);
            }
            api::log_info!("[xarxa] TCP connected");
            let mut probe = Probe {
                lease,
                resolved: ip.octets(),
                connected: true,
                resp: [0; 64],
                resp_len: 0,
            };
            let req = b"GET / HTTP/1.0\r\nHost: example.com\r\n\r\n";
            #[cfg(feature = "https")]
            if secure {
                probe.resp_len =
                    super::super::tls::get(Stream(self, deadline), req, &mut probe.resp)?;
                if !status_ready(&probe.resp[..probe.resp_len])? {
                    return Err("short HTTPS response");
                }
                return Ok(probe);
            }
            if self.stack.tcp_socket(self.tcp).send_slice(req) != Ok(req.len()) {
                return Err("HTTP send");
            }
            loop {
                self.poll(deadline)?;
                let mut s = self.stack.tcp_socket(self.tcp);
                if s.can_recv() {
                    probe.resp_len += s
                        .recv_slice(&mut probe.resp[probe.resp_len..])
                        .map_err(|_| "HTTP receive")?;
                    if status_ready(&probe.resp[..probe.resp_len])? {
                        return Ok(probe);
                    }
                }
                if !s.may_recv() {
                    return Err("early EOF");
                }
                api::task::sleep_ms(20);
            }
        }
    }

    fn clock() -> Instant {
        Instant::from_millis(now_ms() as u32)
    }

    #[cfg(feature = "https")]
    use embedded_io::ErrorKind;
    #[cfg(feature = "https")]
    struct Stream<'p, 'a>(&'p mut Client<'a>, u64);
    #[cfg(feature = "https")]
    impl embedded_io::ErrorType for Stream<'_, '_> {
        type Error = ErrorKind;
    }
    #[cfg(feature = "https")]
    impl embedded_io::Read for Stream<'_, '_> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, ErrorKind> {
            if buf.is_empty() {
                return Ok(0);
            }
            loop {
                self.0
                    .poll(self.1)
                    .map_err(|_| ErrorKind::ConnectionAborted)?;
                let mut s = self.0.stack.tcp_socket(self.0.tcp);
                if s.can_recv() {
                    return s.recv_slice(buf).map_err(|_| ErrorKind::Other);
                }
                if !s.may_recv() {
                    return Ok(0);
                }
                api::task::sleep_ms(1);
            }
        }
    }
    #[cfg(feature = "https")]
    impl embedded_io::Write for Stream<'_, '_> {
        fn write(&mut self, buf: &[u8]) -> Result<usize, ErrorKind> {
            if buf.is_empty() {
                return Ok(0);
            }
            loop {
                self.flush()?;
                let mut s = self.0.stack.tcp_socket(self.0.tcp);
                if !s.may_send() {
                    return Err(ErrorKind::BrokenPipe);
                }
                if s.can_send() {
                    return s.send_slice(buf).map_err(|_| ErrorKind::Other);
                }
                api::task::sleep_ms(1);
            }
        }
        fn flush(&mut self) -> Result<(), ErrorKind> {
            self.0
                .poll(self.1)
                .map_err(|_| ErrorKind::ConnectionAborted)
        }
    }
}
