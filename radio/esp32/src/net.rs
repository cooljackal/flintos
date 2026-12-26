// SPDX-License-Identifier: Apache-2.0

//! The smoltcp link layer for an associated Wi-Fi station.
//!
//! Phase 6 of `doc/plan-radio.md`, issue #68. `smoltcp` is the TCP/IP stack —
//! Rust, `no_std`, and heapless: it never allocates on its own, working instead
//! from buffers we hand it. The RX ring is static, socket buffers live on
//! the network task stack, and TLS record buffers use the radio heap.
//!
//! # What this file is
//!
//! The **device seam** — the boundary smoltcp's [`phy::Device`] trait sits on.
//! An associated station moves raw Ethernet frames two ways:
//!
//! - **Transmit** hands a frame straight to the blob's `esp_wifi_internal_tx`,
//!   the same raw-L2 path the 4-way handshake sends EAPOL through
//!   ([`crate::supplicant`]). smoltcp writes the frame into the token's buffer;
//!   [`TxToken::consume`] passes it down.
//! - **Receive** drains an [`RxQueue`] the MAC's receive callback fills. Each
//!   frame the blob delivers is copied into a free ring slot on the driver's
//!   task; [`phy::Device::receive`] hands the oldest one to smoltcp.
//!
//! # Status
//!
//! **6.2/6.3/6.4: the stack reaches the internet.** The [`RxQueue`] and
//! [`WifiDevice`] carry traffic both ways; [`rx_trampoline`] is the MAC's
//! receive callback filling the ring. [`obtain_dhcp_lease`] runs DHCP to a
//! lease, and [`dns_tcp_probe`] takes it further — one interface running DHCP,
//! then a DNS resolution, then a TCP connection with a byte exchange.
//! Validated on an ESP32-DevKitC against a real AP: a DHCP lease, `example.com`
//! resolved, a TCP connection to it, and an `HTTP/1.1 200 OK` read back, all
//! within a second of association. The ring behaviour is host-tested besides.
//!
//! Enable the https feature for the pinned TLS 1.3 probe.

use portable_atomic::{AtomicUsize, Ordering};

use kernel::smp::Spinlock;
use smoltcp::phy::{self, DeviceCapabilities, Medium};
use smoltcp::time::Instant;

/// Largest Ethernet II frame smoltcp will build or accept, headers included and
/// FCS excluded (the MAC appends and strips the FCS). 14-byte header + 1500 MTU.
pub const MTU: usize = 1514;

#[cfg(all(feature = "xarxa", any(test, target_os = "none")))]
pub mod experimental;

#[cfg(all(feature = "dhcp-trace", any(test, target_os = "none")))]
pub(crate) mod trace;

/// Flush an incomplete acquisition after a probe error.
#[cfg(all(feature = "dhcp-trace", target_os = "none"))]
pub fn report_pending_dhcp() {
    trace::finish(false);
}

/// How many received frames the queue holds before it refuses new frames. Sized
/// to ride out a poll interval's worth of arrivals without stalling the MAC;
/// one slot is reserved to distinguish full from empty. Storage is static.
pub const RX_SLOTS: usize = 16;

/// `WIFI_IF_STA` — the interface index the station's frames ride, matching
/// [`crate::supplicant`]'s `IF_STA`.
#[cfg(target_os = "none")]
const IF_STA: u32 = 0;

#[cfg(target_os = "none")]
extern "C" {
    /// `int esp_wifi_internal_tx(wifi_interface_t, void*, uint16_t)`. Declared
    /// in [`crate::supplicant`]; redeclared here so this module stands alone.
    /// Sends a raw L2 frame — the caller supplies the Ethernet header.
    fn esp_wifi_internal_tx(ifx: u32, buffer: *const core::ffi::c_void, len: u16) -> i32;

    /// `esp_err_t esp_wifi_internal_reg_rxcb(wifi_interface_t, wifi_rxcb_t)`.
    /// Registers the callback the MAC delivers received frames to. Signature
    /// from esp-idf `esp_private/wifi.h` at v4.4.
    fn esp_wifi_internal_reg_rxcb(ifx: u32, cb: RxCb) -> i32;

    /// `void esp_wifi_internal_free_rx_buffer(void* buffer)`. Returns the
    /// buffer handle (`eb`) the MAC lent the callback back to the driver; the
    /// frame's storage is the MAC's, not ours, so it is freed once copied.
    fn esp_wifi_internal_free_rx_buffer(eb: *mut core::ffi::c_void);

    /// `int esp_wifi_get_macaddr_internal(uint8_t if_index, uint8_t*)` — the
    /// station's own MAC, which smoltcp needs as its Ethernet hardware address.
    fn esp_wifi_get_macaddr_internal(ifx: u8, mac: *mut u8) -> i32;
}

/// `typedef esp_err_t (*wifi_rxcb_t)(void *buffer, uint16_t len, void *eb)` —
/// the shape [`esp_wifi_internal_reg_rxcb`] expects.
#[cfg(target_os = "none")]
type RxCb = unsafe extern "C" fn(buffer: *mut core::ffi::c_void, len: u16, eb: *mut core::ffi::c_void) -> i32;

/// One frame's worth of storage: the bytes plus how many are valid.
struct Slot {
    len: usize,
    bytes: [u8; MTU],
}

impl Slot {
    const fn new() -> Self {
        Self { len: 0, bytes: [0; MTU] }
    }
}

/// A single-producer/single-consumer ring of received frames.
///
/// The MAC receive callback is the producer, on the driver's task; the
/// interface poll is the consumer, on the network task. A full ring drops the
/// incoming frame rather than blocking the MAC — TCP recovers from a loss, a
/// wedged receive path does not. The [`Spinlock`] is held only for the index
/// arithmetic and the copy, never across a call out.
pub struct RxQueue {
    slots: Spinlock<[Slot; RX_SLOTS]>,
    /// Next slot the producer writes; only the producer advances it.
    head: AtomicUsize,
    /// Next slot the consumer reads; only the consumer advances it.
    tail: AtomicUsize,
    /// Frames dropped because the ring was full when they arrived. A counter,
    /// not an error: it is diagnostic, read back when a link looks lossy.
    dropped: AtomicUsize,
}

impl RxQueue {
    /// An empty queue. `const`, so it can back a `static` and be filled by the
    /// receive callback without a heap allocation for the ring itself.
    #[allow(clippy::declare_interior_mutable_const)]
    pub const fn new() -> Self {
        const EMPTY: Slot = Slot::new();
        Self {
            slots: Spinlock::new([EMPTY; RX_SLOTS]),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            dropped: AtomicUsize::new(0),
        }
    }

    /// Copy a received frame into the ring. Called by the MAC receive callback.
    /// Returns `false` and bumps [`Self::dropped`] if the ring is full or the
    /// frame is too long to be one this MAC should have delivered.
    pub fn push(&self, frame: &[u8]) -> bool {
        if frame.len() > MTU {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        let head = self.head.load(Ordering::Relaxed);
        let next = (head + 1) % RX_SLOTS;
        if next == self.tail.load(Ordering::Acquire) {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        self.slots.with(|slots| {
            let slot = &mut slots[head];
            slot.bytes[..frame.len()].copy_from_slice(frame);
            slot.len = frame.len();
        });
        self.head.store(next, Ordering::Release);
        true
    }

    /// Take the oldest frame out, calling `f` with its bytes. Returns `None`
    /// when the ring is empty.
    fn pop_with<R>(&self, f: impl FnOnce(&[u8]) -> R) -> Option<R> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }
        let r = self.slots.with(|slots| {
            let slot = &slots[tail];
            f(&slot.bytes[..slot.len])
        });
        self.tail.store((tail + 1) % RX_SLOTS, Ordering::Release);
        Some(r)
    }

    /// Discard the current backlog when starting a fresh network session.
    /// Publish only the sampled head so concurrent arrivals are retained.
    #[cfg(any(test, target_os = "none"))]
    fn discard_pending(&self) {
        self.tail.store(self.head.load(Ordering::Acquire), Ordering::Release);
    }

    /// How many frames the ring has dropped, cumulative.
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Default for RxQueue {
    fn default() -> Self {
        Self::new()
    }
}

/// smoltcp's view of the associated station: an Ethernet device whose transmit
/// goes to the blob and whose receive drains an [`RxQueue`].
///
/// Zero-copy is not worth it here — the blob owns the receive buffer only for
/// the duration of its callback, so a frame is copied into the ring on arrival
/// regardless. The device borrows the queue rather than owning it: the queue is
/// a `static` the receive callback also names.
pub struct WifiDevice<'q> {
    rx: &'q RxQueue,
}

impl<'q> WifiDevice<'q> {
    /// Wrap a receive queue as a smoltcp device.
    pub fn new(rx: &'q RxQueue) -> Self {
        Self { rx }
    }
}

impl phy::Device for WifiDevice<'_> {
    type RxToken<'a>
        = WifiRxToken
    where
        Self: 'a;
    type TxToken<'a>
        = WifiTxToken
    where
        Self: 'a;

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = MTU;
        // One frame in flight: transmit hands straight to the blob, which has
        // its own queueing, so smoltcp need not burst.
        caps.max_burst_size = Some(1);
        caps
    }

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        // A frame smoltcp receives may prompt an immediate reply (an ARP or a
        // TCP ACK), so a receive yields a transmit token alongside it.
        let mut frame = [0u8; MTU];
        let len = self.rx.pop_with(|bytes| {
            frame[..bytes.len()].copy_from_slice(bytes);
            bytes.len()
        })?;
        Some((WifiRxToken { frame, len }, WifiTxToken))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        Some(WifiTxToken)
    }
}

/// A received frame, owned by the token for the length of the `consume` call.
pub struct WifiRxToken {
    frame: [u8; MTU],
    len: usize,
}

impl phy::RxToken for WifiRxToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.frame[..self.len])
    }
}

/// The right to transmit one frame: smoltcp fills the buffer, and `consume`
/// hands it to the blob.
pub struct WifiTxToken;

impl phy::TxToken for WifiTxToken {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut frame = [0u8; MTU];
        let capped = len.min(MTU);
        let result = f(&mut frame[..capped]);
        tx_raw(&frame[..capped]);
        result
    }
}

/// Hand a built frame to the MAC. The blob copies it out synchronously, so the
/// borrow ends when this returns.
#[cfg(target_os = "none")]
fn tx_raw(frame: &[u8]) {
    #[cfg(feature = "loss-test")]
    if frame.get(12..14) == Some(&[8, 0]) && frame.get(23) == Some(&17)
        && frame.get(34..38) == Some(&[0, 68, 0, 67])
        && !DISCARDED.swap(true, Ordering::Relaxed)
    {
        api::log_info!("[stress] suppressed one DHCP request");
        return;
    }
    // SAFETY: the blob reads `len` bytes from `frame` and copies them before
    // returning; the pointer is valid for that read and outlives the call.
    #[cfg(feature = "dhcp-trace")]
    let at = api::time::now_us();
    let rc = unsafe {
        esp_wifi_internal_tx(
            IF_STA,
            frame.as_ptr() as *const core::ffi::c_void,
            frame.len() as u16,
        )
    };
    #[cfg(feature = "dhcp-trace")]
    trace::packet(at, frame, true, rc);
    if rc != 0 {
        // A transmit failure is the link's problem to recover from, not this
        // seam's; smoltcp will retransmit. Recorded, not propagated.
        TX_ERRORS.fetch_add(1, Ordering::Relaxed);
        api::log_debug!("wifi tx dropped a frame: rc={}", rc);
    }
}

/// Host stand-in: there is no blob to transmit through. The frame is dropped,
/// which is what lets the ring and token logic be exercised off-target.
#[cfg(not(target_os = "none"))]
fn tx_raw(_frame: &[u8]) {}

// ── The receive path and a DHCP-driven interface (6.2 / 6.3) ─────────────────

/// The one receive queue, filled by [`rx_trampoline`] and drained by the
/// interface poll. A `static` because the MAC's callback is a bare `extern "C"`
/// function with no place to carry a handle — it reaches the queue by name.
#[cfg(target_os = "none")]
static RX_QUEUE: RxQueue = RxQueue::new();
#[cfg(target_os = "none")]
static TX_ERRORS: AtomicUsize = AtomicUsize::new(0);
#[cfg(all(target_os = "none", feature = "loss-test"))]
static DISCARDED: portable_atomic::AtomicBool = portable_atomic::AtomicBool::new(false);

/// Cumulative refused receive frames and unsuccessful MAC transmissions.
#[cfg(target_os = "none")]
pub fn drops() -> (usize, usize) {
    (RX_QUEUE.dropped(), TX_ERRORS.load(Ordering::Relaxed))
}

// Run only before registering the MAC callback for the first time.
#[cfg(all(feature = "loss-test", target_os = "none"))]
fn stress_rx() {
    static RAN: portable_atomic::AtomicBool = portable_atomic::AtomicBool::new(false);
    if RAN.swap(true, Ordering::Relaxed) { return; }
    for round in 0..64 {
        for seq in 0..RX_SLOTS-1 {
            assert!(RX_QUEUE.push(&[round, seq as u8]));
        }
        assert!(!RX_QUEUE.push(&[0xff]));
        for seq in 0..RX_SLOTS-1 {
            assert_eq!(RX_QUEUE.pop_with(|frame| frame == [round, seq as u8]), Some(true));
        }
    }
    api::log_info!("[stress] 64 full rings recovered, drops={}", RX_QUEUE.dropped());
}

// The station probe only uses IPv4 and ARP, with no multicast memberships.
// Preserve broadcasts (including DHCP and ARP) and avoid filling the ring
// with unrelated multicast traffic while TLS is computing a signature check.
#[cfg(any(test, target_os = "none"))]
fn probe_frame(frame: &[u8]) -> bool {
    frame.len() >= 14
        && (frame[0] & 1 == 0 || frame[..6] == [0xff; 6])
        && matches!(&frame[12..14], [8, 0] | [8, 6])
}

/// The callback the MAC calls for every received frame, on the driver's task.
///
/// The frame lives in a buffer the MAC owns only until this returns, so it is
/// copied into the ring here and the buffer handed straight back. Returning
/// `ESP_OK` (0) is what the blob expects; there is no failure it acts on.
#[cfg(target_os = "none")]
unsafe extern "C" fn rx_trampoline(
    buffer: *mut core::ffi::c_void,
    len: u16,
    eb: *mut core::ffi::c_void,
) -> i32 {
    if !buffer.is_null() && len != 0 {
        // SAFETY: the MAC guarantees `len` valid bytes at `buffer` for the
        // duration of this call; `push` copies them out before returning.
        let frame = core::slice::from_raw_parts(buffer as *const u8, len as usize);
        if probe_frame(frame) {
            #[cfg(feature = "dhcp-trace")]
            trace::packet(api::time::now_us(), frame, false, 0);
            RX_QUEUE.push(frame);
        }
    }
    // The buffer handle is the MAC's to reclaim. A NULL `eb` means the frame
    // was one the MAC will not take back (already copied on its side), so free
    // only a real handle.
    if !eb.is_null() {
        esp_wifi_internal_free_rx_buffer(eb);
    }
    0
}

/// The station's own MAC address, for smoltcp's Ethernet hardware address.
#[cfg(target_os = "none")]
pub fn station_mac() -> [u8; 6] {
    let mut mac = [0u8; 6];
    // SAFETY: writes exactly six bytes into a six-byte buffer.
    unsafe { esp_wifi_get_macaddr_internal(0, mac.as_mut_ptr()) };
    mac
}

/// A DHCP lease, in plain bytes so the caller needs no smoltcp types.
#[derive(Clone, Copy, Debug)]
pub struct Lease {
    /// The assigned address and its prefix length.
    pub ip: [u8; 4],
    pub prefix_len: u8,
    /// The default gateway, if the server offered one.
    pub router: Option<[u8; 4]>,
    /// The first DNS server offered, if any.
    pub dns: Option<[u8; 4]>,
}

/// Register the receive callback, bring up a smoltcp interface on the
/// associated station, and run DHCP until it configures or `timeout_ms`
/// elapses. Returns the lease on success.
///
/// This is the first thing that moves a frame both ways: DHCP DISCOVER leaves
/// through [`tx_raw`], the server's OFFER/ACK arrives through [`rx_trampoline`]
/// into the ring, and smoltcp's state machine closes the exchange. It must run
/// **after** the station reports `Connected` — before association the MAC drops
/// everything.
///
/// Call once per association: it registers the callback and owns the interface
/// for the length of the call.
#[cfg(target_os = "none")]
pub fn obtain_dhcp_lease(timeout_ms: u64) -> Option<Lease> {
    use smoltcp::iface::{Config, Interface, SocketSet, SocketStorage};
    use smoltcp::socket::dhcpv4;
    use smoltcp::wire::{EthernetAddress, HardwareAddress, IpCidr};

    let mac = station_mac();
    api::log_info!(
        "[net] station mac {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    );

    // SAFETY: `rx_trampoline` matches `wifi_rxcb_t`, and the station is
    // associated (the caller's contract), so the MAC has a control block to
    // attach it to.
    let rc = unsafe { esp_wifi_internal_reg_rxcb(IF_STA, rx_trampoline) };
    if rc != 0 {
        api::log_error!("[net] could not register the rx callback: rc={}", rc);
        return None;
    }

    let mut device = WifiDevice::new(&RX_QUEUE);

    let now = || smoltcp::time::Instant::from_millis(api::timer::now_ms() as i64);
    let mut config = Config::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
    // The DHCP transaction id must not repeat across boots; the uptime clock in
    // microseconds is the seed esp-idf's own examples use for the same reason.
    config.random_seed = api::time::now_us();
    let mut iface = Interface::new(config, &mut device, now());

    let mut sock_storage: [SocketStorage; 1] = [SocketStorage::EMPTY];
    let mut sockets = SocketSet::new(&mut sock_storage[..]);
    let dhcp = sockets.add(dhcpv4::Socket::new());

    crate::station::wait_for_dhcp().ok()?;
    let start = api::timer::now_ms();
    loop {
        let t = now();
        iface.poll(t, &mut device, &mut sockets);

        match sockets.get_mut::<dhcpv4::Socket>(dhcp).poll() {
            Some(dhcpv4::Event::Configured(cfg)) => {
                let addr = cfg.address;
                iface.update_ip_addrs(|addrs| {
                    let _ = addrs.push(IpCidr::Ipv4(addr));
                });
                if let Some(router) = cfg.router {
                    let _ = iface.routes_mut().add_default_ipv4_route(router);
                }
                let lease = Lease {
                    ip: addr.address().octets(),
                    prefix_len: addr.prefix_len(),
                    router: cfg.router.map(|r| r.octets()),
                    dns: cfg.dns_servers.first().map(|d| d.octets()),
                };
                return Some(lease);
            }
            Some(dhcpv4::Event::Deconfigured) => {}
            None => {}
        }

        if api::timer::now_ms().saturating_sub(start) > timeout_ms {
            api::log_warn!("[net] no DHCP lease within {} ms", timeout_ms);
            api::log_warn!("[net] frames dropped for a full ring: {}", RX_QUEUE.dropped());
            return None;
        }
        // Yield: DHCP has retransmit timers of its own, and a tight poll would
        // starve the driver task that fills the ring.
        api::task::sleep_ms(50);
    }
}

/// The outcome of [`dns_tcp_probe`]: the lease, the resolved address, whether
/// the TCP connection established, and the first bytes the peer sent back.
#[cfg(target_os = "none")]
pub struct Probe {
    pub lease: Lease,
    /// The IPv4 address `host` resolved to.
    pub resolved: [u8; 4],
    /// Whether the TCP three-way handshake completed.
    pub connected: bool,
    /// The first bytes received on the connection (e.g. an HTTP status line).
    pub resp: [u8; 64],
    pub resp_len: usize,
}

/// A `core::fmt::Write` into a fixed slice, for building the request line
/// without an allocator. Stops at the slice's end.
#[cfg(target_os = "none")]
struct BufWriter<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

#[cfg(target_os = "none")]
impl core::fmt::Write for BufWriter<'_> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        let end = self.pos.checked_add(b.len()).ok_or(core::fmt::Error)?;
        if end > self.buf.len() {
            return Err(core::fmt::Error);
        }
        self.buf[self.pos..end].copy_from_slice(b);
        self.pos = end;
        Ok(())
    }
}

// A TCP connect or a partial first segment does not prove HTTP success.
#[cfg(any(test, target_os = "none"))]
fn status_ready(bytes: &[u8]) -> Result<bool, &'static str> {
    if bytes.len() < 13 { return Ok(false); }
    if !(bytes.starts_with(b"HTTP/1.0 ") || bytes.starts_with(b"HTTP/1.1 "))
        || !bytes[9..12].iter().all(u8::is_ascii_digit)
        || !matches!(bytes[12], b' ' | b'\r')
    {
        return Err("invalid HTTP status");
    }
    if &bytes[9..12] != b"200" { return Err("HTTP status not 200"); }
    Ok(true)
}

/// Bring the interface up (DHCP), resolve `host` over DNS, open a TCP
/// connection to `host:port`, send a minimal HTTP request and read the peer's
/// first bytes. Phase 6.4 of the plan — DNS and TCP end to end.
///
/// This is one interface for the whole exchange rather than a lease followed by
/// a fresh stack: the DHCP lease, the ARP cache and the resolver all carry
/// forward into the connection. Runs a single poll loop over three sockets,
/// advancing a phase at a time; a whole-run `timeout_ms` bounds it. Must run
/// after the station reports `Connected`.
#[cfg(target_os = "none")]
pub fn dns_tcp_probe(host: &str, port: u16, timeout_ms: u64) -> Result<Probe, &'static str> {
    dns_tcp_service(host, port, timeout_ms, |_| false)
}

/// Keep the interface and DHCP client alive while `keep` returns true.
/// Called immediately after the probe and at each gateway refresh.
#[cfg(target_os = "none")]
pub fn dns_tcp_service(
    host: &str,
    port: u16,
    timeout_ms: u64,
    keep: impl FnMut(&Probe) -> bool,
) -> Result<Probe, &'static str> {
    service(host, port, timeout_ms, keep, false)
}

#[cfg(all(feature = "https", any(target_os = "none", test)))]
mod tls;

/// Fetch the pinned test site over TLS 1.3. Requires an associated station.
#[cfg(all(feature = "https", target_os = "none"))]
pub fn https_probe(timeout_ms: u64) -> Result<Probe, &'static str> {
    https_service(timeout_ms, |_| false)
}

/// Keep polling the lease after a successful pinned HTTPS exchange.
#[cfg(all(feature = "https", target_os = "none"))]
pub fn https_service(timeout_ms: u64, keep: impl FnMut(&Probe) -> bool) -> Result<Probe, &'static str> {
    service(tls::HOST, 443, timeout_ms, keep, true)
}

#[cfg(target_os = "none")]
fn service(
    host: &str,
    port: u16,
    timeout_ms: u64,
    mut keep: impl FnMut(&Probe) -> bool,
    _secure: bool,
) -> Result<Probe, &'static str> {
    use core::fmt::Write as _;
    use smoltcp::iface::{Config, Interface, SocketSet, SocketStorage};
    use smoltcp::socket::{dhcpv4, dns, tcp};
    use smoltcp::wire::{
        DnsQueryType, EthernetAddress, HardwareAddress, IpAddress, IpCidr, Ipv4Address,
    };

    let mac = station_mac();
    api::log_info!(
        "[net] station mac {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]
    );

    RX_QUEUE.discard_pending();
    #[cfg(feature = "loss-test")]
    stress_rx();
    // SAFETY: `rx_trampoline` matches `wifi_rxcb_t` and the station is
    // associated (the caller's contract).
    if unsafe { esp_wifi_internal_reg_rxcb(IF_STA, rx_trampoline) } != 0 {
        return Err("could not register the rx callback");
    }
    #[cfg(feature = "dhcp-trace")]
    trace::registered();

    let mut device = WifiDevice::new(&RX_QUEUE);
    let now = || smoltcp::time::Instant::from_millis(api::timer::now_ms() as i64);
    let mut config = Config::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
    config.random_seed = api::time::now_us();
    let mut iface = Interface::new(config, &mut device, now());

    // Three sockets share one set; their backing storage is declared first so it
    // outlives the borrows the set takes.
    let mut sock_storage: [SocketStorage; 3] = [SocketStorage::EMPTY; 3];
    let mut dns_queries: [Option<dns::DnsQuery>; 1] = [None];
    let mut tcp_rx = [0u8; 2048];
    let mut tcp_tx = [0u8; 512];
    // smoltcp normally suppresses unchanged renewals. Request ACK metadata
    // in the hardware test so it can distinguish a renewal from link uptime.
    #[cfg(feature = "short-lease")]
    let mut ack = [0u8; 576];
    let mut sockets = SocketSet::new(&mut sock_storage[..]);
    let dhcp_h = sockets.add(dhcpv4::Socket::new());
    #[cfg(feature = "short-lease")]
    {
        let dhcp = sockets.get_mut::<dhcpv4::Socket>(dhcp_h);
        dhcp.set_max_lease_duration(Some(smoltcp::time::Duration::from_secs(40)));
        dhcp.set_receive_packet_buffer(&mut ack);
    }
    let dns_h = sockets.add(dns::Socket::new(&[], &mut dns_queries[..]));
    let tcp_h = sockets.add(tcp::Socket::new(
        tcp::SocketBuffer::new(&mut tcp_rx[..]),
        tcp::SocketBuffer::new(&mut tcp_tx[..]),
    ));

    // The request, built once. HTTP/1.0 with a Host header — the smallest thing
    // a name-based virtual host will answer.
    let mut req = [0u8; 128];
    let req = {
        let mut w = BufWriter { buf: &mut req, pos: 0 };
        write!(w, "GET / HTTP/1.0\r\nHost: {host}\r\n\r\n").map_err(|_| "request line too long")?;
        let end = w.pos;
        &req[..end]
    };

    #[derive(PartialEq)]
    enum Phase {
        Dhcp,
        Resolving,
        Connecting,
        Exchanging,
        Online,
    }
    let mut phase = Phase::Dhcp;
    let mut probe = Probe {
        lease: Lease { ip: [0; 4], prefix_len: 0, router: None, dns: None },
        resolved: [0; 4],
        connected: false,
        resp: [0; 64],
        resp_len: 0,
    };
    let mut query: Option<dns::QueryHandle> = None;
    crate::station::wait_for_dhcp()?;
    let mut start = api::timer::now_ms();
    let mut completed = 0u32;
    let mut secure = _secure;
    let mut remote = port;
    let mut refresh = 0u64;

    loop {
        if !crate::station::link_up() {
            return Err("link lost");
        }
        iface.poll(now(), &mut device, &mut sockets);

        match phase {
            Phase::Dhcp => {
                if let Some(dhcpv4::Event::Configured(cfg)) =
                    sockets.get_mut::<dhcpv4::Socket>(dhcp_h).poll()
                {
                    #[cfg(feature = "dhcp-trace")]
                    trace::finish(true);
                    let addr = cfg.address;
                    iface.update_ip_addrs(|a| {
                        let _ = a.push(IpCidr::Ipv4(addr));
                    });
                    if let Some(router) = cfg.router {
                        let _ = iface.routes_mut().add_default_ipv4_route(router);
                    }
                    probe.lease = Lease {
                        ip: addr.address().octets(),
                        prefix_len: addr.prefix_len(),
                        router: cfg.router.map(|r| r.octets()),
                        dns: cfg.dns_servers.first().map(|d| d.octets()),
                    };
                    api::log_info!(
                        "[net] DHCP lease {}.{}.{}.{}/{}",
                        probe.lease.ip[0], probe.lease.ip[1], probe.lease.ip[2],
                        probe.lease.ip[3], probe.lease.prefix_len
                    );

                    // Hand the offered resolvers to the DNS socket, then ask for
                    // the host. Nothing resolves before this.
                    let mut servers = [IpAddress::Ipv4(Ipv4Address::new(0, 0, 0, 0)); 3];
                    let mut n = 0;
                    for d in cfg.dns_servers.iter() {
                        servers[n] = IpAddress::Ipv4(*d);
                        n += 1;
                    }
                    if n == 0 {
                        return Err("the lease named no DNS server");
                    }
                    let dns_sock = sockets.get_mut::<dns::Socket>(dns_h);
                    dns_sock.update_servers(&servers[..n]);
                    query = Some(
                        dns_sock
                            .start_query(iface.context(), host, DnsQueryType::A)
                            .map_err(|_| "the DNS query would not start")?,
                    );
                    api::log_info!("[net] resolving {}", host);
                    phase = Phase::Resolving;
                }
            }
            Phase::Resolving => {
                let dns_sock = sockets.get_mut::<dns::Socket>(dns_h);
                match dns_sock.get_query_result(query.unwrap()) {
                    Ok(addrs) => {
                        let v4 = addrs.iter().find_map(|a| match a {
                            IpAddress::Ipv4(v) => Some(*v),
                            #[allow(unreachable_patterns)]
                            _ => None,
                        });
                        let Some(v4) = v4 else {
                            return Err("DNS returned no A record");
                        };
                        probe.resolved = v4.octets();
                        api::log_info!(
                            "[net] {} is {}.{}.{}.{}",
                            host, probe.resolved[0], probe.resolved[1],
                            probe.resolved[2], probe.resolved[3]
                        );
                        // An ephemeral local port, varied by the uptime clock.
                        let local = 49152 + (api::time::now_us() as u16 & 0x3fff);
                        let tcp_sock = sockets.get_mut::<tcp::Socket>(tcp_h);
                        tcp_sock
                            .connect(iface.context(), (IpAddress::Ipv4(v4), remote), local)
                            .map_err(|_| "the TCP connection would not start")?;
                        api::log_info!("[net] connecting to port {}", remote);
                        phase = Phase::Connecting;
                    }
                    Err(dns::GetQueryResultError::Pending) => {}
                    Err(_) => return Err("DNS resolution failed"),
                }
            }
            Phase::Connecting => {
                let tcp_sock = sockets.get_mut::<tcp::Socket>(tcp_h);
                if tcp_sock.may_send() {
                    probe.connected = true;
                    api::log_info!("[net] TCP connected; sending request");
                    #[cfg(feature = "https")]
                    if secure {
                        let stream = tls::Stream {
                            iface: &mut iface, device: &mut device, sockets: &mut sockets,
                            handle: tcp_h, deadline: start.saturating_add(timeout_ms),
                        };
                        probe.resp_len = tls::get(stream, req, &mut probe.resp)?;
                        sockets.get_mut::<tcp::Socket>(tcp_h).close();
                        iface.poll(now(), &mut device, &mut sockets);
                        phase = Phase::Online;
                        continue;
                    }
                    if tcp_sock.send_slice(req) != Ok(req.len()) {
                        return Err("incomplete HTTP request");
                    }
                    phase = Phase::Exchanging;
                }
            }
            Phase::Exchanging => {
                let tcp_sock = sockets.get_mut::<tcp::Socket>(tcp_h);
                if tcp_sock.can_recv() {
                    let n = tcp_sock.recv_slice(&mut probe.resp[probe.resp_len..])
                        .map_err(|_| "HTTP receive")?;
                    probe.resp_len += n;
                    if status_ready(&probe.resp[..probe.resp_len])? {
                        tcp_sock.close();
                        iface.poll(now(), &mut device, &mut sockets);
                        phase = Phase::Online;
                        continue;
                    }
                }
                if !tcp_sock.may_recv() {
                    return Err("peer closed before HTTP status");
                }
            }
            Phase::Online => {
                let current = api::timer::now_ms();
                if refresh == 0 {
                    if !status_ready(&probe.resp[..probe.resp_len])? {
                        return Err("incomplete HTTP status");
                    }
                    completed = completed.saturating_add(1);
                    api::log_info!("[bench] exchange={} tls={} status=200 elapsed_ms={}",
                        completed, secure, current.saturating_sub(start));
                }
                match sockets.get_mut::<dhcpv4::Socket>(dhcp_h).poll() {
                    Some(dhcpv4::Event::Configured(cfg)) => {
                        api::log_info!("[health] lease renewed");
                        iface.update_ip_addrs(|a| {
                            a.clear();
                            let _ = a.push(IpCidr::Ipv4(cfg.address));
                        });
                        iface.routes_mut().remove_default_ipv4_route();
                        if let Some(router) = cfg.router {
                            let _ = iface.routes_mut().add_default_ipv4_route(router);
                        }
                        if cfg!(feature = "soak") && probe.lease.dns != cfg.dns_servers.first().map(|d| d.octets()) {
                            return Err("resolver changed");
                        }
                        probe.lease = Lease {
                            ip: cfg.address.address().octets(),
                            prefix_len: cfg.address.prefix_len(),
                            router: cfg.router.map(|r| r.octets()),
                            dns: cfg.dns_servers.first().map(|d| d.octets()),
                        };
                    }
                    Some(dhcpv4::Event::Deconfigured) => return Err("lease lost"),
                    None => {}
                }
                if current >= refresh {
                    if !keep(&probe) { return Ok(probe); }
                    if let Some(router) = probe.lease.router {
                        tx_raw(&gateway_request(mac, probe.lease.ip, router));
                    }
                    refresh = current.saturating_add(30_000);
                }
                // Exercise both protocols on the same association and lease.
                // Only the dedicated pinned test host may alternate ports.
                if cfg!(feature = "soak") && _secure && current.saturating_sub(start) >= 60_000 {
                    sockets.get_mut::<tcp::Socket>(tcp_h).abort();
                    iface.poll(now(), &mut device, &mut sockets);
                    secure = !secure;
                    remote = if secure { 443 } else { 80 };
                    probe.connected = false;
                    probe.resp_len = 0;
                    query = Some(sockets.get_mut::<dns::Socket>(dns_h)
                        .start_query(iface.context(), host, DnsQueryType::A)
                        .map_err(|_| "the DNS query would not start")?);
                    phase = Phase::Resolving;
                    start = current;
                    refresh = 0;
                }
                api::task::sleep_ms(20);
                continue;
            }
        }

        if api::timer::now_ms().saturating_sub(start) > timeout_ms {
            return Err(match phase {
                Phase::Dhcp => "timed out before a DHCP lease",
                Phase::Resolving => "timed out resolving the host",
                Phase::Connecting => "timed out connecting",
                Phase::Exchanging => "timed out awaiting a reply",
                Phase::Online => unreachable!(),
            });
        }
        api::task::sleep_ms(20);
    }

}

/// Refresh the gateway mapping on the local network without depending on
/// remote web servers for periodic traffic.
#[cfg(any(test, target_os = "none"))]
fn gateway_request(mac:[u8;6], ip:[u8;4], router:[u8;4])->[u8;42] {
    let mut frame = [0;42];
    frame[..6].fill(0xff);
    frame[6..12].copy_from_slice(&mac);
    frame[12..22].copy_from_slice(&[8,6,0,1,8,0,6,4,0,1]);
    frame[22..28].copy_from_slice(&mac);
    frame[28..32].copy_from_slice(&ip);
    frame[38..42].copy_from_slice(&router);
    frame

}

#[cfg(all(test, not(target_os = "none")))]
mod tests {
    use super::*;

    #[test]
    fn probe_keeps_unicast_and_broadcast_ipv4_and_arp() {
        let mut frame = [0u8; 14];
        for kind in [0, 6] {
            frame[12..].copy_from_slice(&[8, kind]);
            for first in [0, 2, 0xff] {
                frame[..6].fill(first);
                assert!(probe_frame(&frame));
            }
            frame[..6].copy_from_slice(&[1, 0, 0x5e, 0, 0, 1]);
            assert!(!probe_frame(&frame));
        }
        frame[..6].fill(0);
        frame[12..].copy_from_slice(&[0x86, 0xdd]);
        assert!(!probe_frame(&frame));
        assert!(!probe_frame(&frame[..13]));
    }

    #[test]
    fn partial_and_failed_http_are_not_successes() {
        let ok = b"HTTP/1.1 200 OK\r\n";
        for n in 0..13 { assert_eq!(status_ready(&ok[..n]), Ok(false)); }
        assert_eq!(status_ready(ok), Ok(true));
        assert_eq!(status_ready(b"HTTP/1.0 200 OK"), Ok(true));
        for bad in [b"HTTP/1.1 502 ".as_slice(), b"HTTP/1.1 2000", b"bad response!"] {
            assert!(status_ready(bad).is_err());
        }
    }

    #[test]
    fn stale_frames_do_not_survive_reassociation() {
        let q = RxQueue::new();
        for _ in 0..64 {
            for _ in 1..RX_SLOTS { assert!(q.push(&[1])); }
            assert!(!q.push(&[2]));
            q.discard_pending();
            assert!(q.push(&[3]));
            assert_eq!(q.pop_with(|b| b[0]), Some(3));
            assert!(q.pop_with(|_| ()).is_none());
        }
        assert_eq!(q.dropped(), 64);
    }

    #[test]
    fn refresh_requests_the_leased_gateway() {
        use smoltcp::wire::{ArpPacket, ArpRepr, ArpOperation, EthernetFrame, EthernetAddress, Ipv4Address};
        let bytes = gateway_request([2;6], [192,0,2,4], [192,0,2,1]);
        let ethernet = EthernetFrame::new_checked(&bytes[..]).unwrap();
        assert_eq!(ethernet.dst_addr(), EthernetAddress::BROADCAST);
        let arp = ArpPacket::new_checked(ethernet.payload()).unwrap();
        assert_eq!(ArpRepr::parse(&arp).unwrap(), ArpRepr::EthernetIpv4 {
            operation: ArpOperation::Request, source_hardware_addr: EthernetAddress([2;6]),
            source_protocol_addr: Ipv4Address::new(192,0,2,4),
            target_hardware_addr: EthernetAddress([0;6]),
            target_protocol_addr: Ipv4Address::new(192,0,2,1),
        });
    }

    #[test]
    fn a_pushed_frame_comes_back_out_unchanged() {
        let q = RxQueue::new();
        assert!(q.push(&[1, 2, 3, 4]));
        let mut out = [0u8; MTU];
        let n = q.pop_with(|b| {
            out[..b.len()].copy_from_slice(b);
            b.len()
        });
        assert_eq!(n, Some(4));
        assert_eq!(&out[..4], &[1, 2, 3, 4]);
        // Drained: nothing left.
        assert!(q.pop_with(|_| ()).is_none());
    }

    #[test]
    fn the_ring_holds_one_fewer_than_its_slots_and_drops_the_rest() {
        let q = RxQueue::new();
        // A slot is spent on the full/empty distinction, so capacity is N-1.
        for i in 0..RX_SLOTS - 1 {
            assert!(q.push(&[i as u8]), "slot {i} should accept");
        }
        assert!(!q.push(&[0xff]), "the ring should now be full");
        assert_eq!(q.dropped(), 1);
        // The oldest frame is the first one pushed.
        assert_eq!(q.pop_with(|b| b[0]), Some(0));
    }

    #[test]
    fn an_oversize_frame_is_refused_not_truncated() {
        let q = RxQueue::new();
        let big = [0u8; MTU + 1];
        assert!(!q.push(&big));
        assert_eq!(q.dropped(), 1);
        assert!(q.pop_with(|_| ()).is_none());
    }

    #[test]
    fn the_ring_wraps_and_keeps_fifo_order() {
        let q = RxQueue::new();
        // Fill, drain, and refill so head and tail wrap past the end.
        for round in 0..3 {
            for i in 0..RX_SLOTS - 1 {
                assert!(q.push(&[(round * 10 + i) as u8]));
            }
            for i in 0..RX_SLOTS - 1 {
                assert_eq!(q.pop_with(|b| b[0]), Some((round * 10 + i) as u8));
            }
        }
    }
}
