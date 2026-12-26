// SPDX-License-Identifier: Apache-2.0
//! TLS 1.3 probe using an out-of-band pin for example.com. No wall clock
//! or trust store is required. Rotate the pin when the server changes keys.
//! The peer must sign this handshake using the pinned key (RFC 8446 §4.4.3).
#[cfg(target_os = "none")]
use embedded_tls::CryptoProvider;
use embedded_tls::{
    Aes128GcmSha256 as Suite, CertificateRef, CertificateVerifyRef, SignatureScheme, TlsError,
    TlsVerifier,
};
use p256::ecdsa::{signature::Verifier, Signature, VerifyingKey};
use sha2::{Digest, Sha256};

// SEC1 uncompressed P-256 key from an OpenSSL verified example.com
// connection (2026-12-25, TLS 1.3 with ECDSA+SHA256).
const KEY: &[u8] = &[
    0x04, 0x2b, 0x55, 0xc7, 0x96, 0xa7, 0xbc, 0x4f, 0xf5, 0xf9, 0xea, 0xa7, 0xee, 0x97, 0xa7, 0x0e,
    0x60, 0x7a, 0x3f, 0x6f, 0x39, 0x4d, 0x37, 0x4b, 0x4d, 0xd2, 0x26, 0x3a, 0xc9, 0x88, 0xff, 0x1b,
    0xff, 0x86, 0xf6, 0x05, 0xfc, 0xea, 0xe5, 0x5b, 0xc3, 0xb0, 0x49, 0x1e, 0xfc, 0x9b, 0x19, 0xa8,
    0x2d, 0x64, 0x1c, 0x2a, 0x1e, 0x23, 0xb6, 0xd4, 0x12, 0x47, 0xa0, 0x05, 0xf0, 0x4e, 0x84, 0x5d,
    0xf7,
];
pub(super) const HOST: &str = "example.com";
#[derive(Default)]
struct Pin {
    named: bool,
    hash: Option<[u8; 32]>,
    verified: bool,
}
impl TlsVerifier<Suite> for Pin {
    fn set_hostname_verification(&mut self, name: &str) -> Result<(), TlsError> {
        *self = Self::default();
        self.named = name == HOST;
        self.named.then_some(()).ok_or(TlsError::InvalidCertificate)
    }
    fn verify_certificate(
        &mut self,
        transcript: &Sha256,
        cert: CertificateRef<'_>,
    ) -> Result<(), TlsError> {
        if !self.named || cert.entries.is_empty() {
            return Err(TlsError::InvalidCertificate);
        }
        // The certificate chain is untrusted. The verification key always
        // comes from the application, never from these certificates.
        self.hash = Some(transcript.clone().finalize().into());
        Ok(())
    }
    fn verify_signature(&mut self, proof: CertificateVerifyRef<'_>) -> Result<(), TlsError> {
        let hash = self.hash.take().ok_or(TlsError::InvalidCertificate)?;
        if proof.signature_scheme != SignatureScheme::EcdsaSecp256r1Sha256 {
            return Err(TlsError::InvalidSignatureScheme);
        }
        let mut msg = [0x20; 130];
        msg[64..98].copy_from_slice(b"TLS 1.3, server CertificateVerify\0");
        msg[98..].copy_from_slice(&hash);
        let key = VerifyingKey::from_sec1_bytes(KEY).map_err(|_| TlsError::InvalidCertificate)?;
        let signature =
            Signature::from_der(proof.signature).map_err(|_| TlsError::InvalidSignature)?;
        key.verify(&msg, &signature)
            .map_err(|_| TlsError::InvalidSignature)?;
        self.verified = true;
        Ok(())
    }
}

#[cfg(target_os = "none")]
struct Provider<R> {
    rng: R,
    pin: Pin,
}
#[cfg(target_os = "none")]
impl<R: embedded_tls::CryptoRngCore> CryptoProvider for Provider<R> {
    type CipherSuite = Suite;
    type Signature = [u8; 64];
    fn rng(&mut self) -> impl embedded_tls::CryptoRngCore {
        &mut self.rng
    }
    fn verifier(&mut self) -> Result<&mut impl TlsVerifier<Suite>, TlsError> {
        Ok(&mut self.pin)
    }
}

#[cfg(target_os = "none")]
pub(super) use target::{get, Stream};
#[cfg(target_os = "none")]
mod target {
    use super::*;
    use embedded_io::{ErrorKind, ErrorType, Read, Write};
    use smoltcp::{
        iface::{Interface, SocketHandle, SocketSet},
        socket::tcp,
    };

    pub(crate) struct Stream<'a, 's> {
        pub iface: &'a mut Interface,
        pub device: &'a mut super::super::WifiDevice<'static>,
        pub sockets: &'a mut SocketSet<'s>,
        pub handle: SocketHandle,
        pub deadline: u64,
    }
    impl ErrorType for Stream<'_, '_> {
        type Error = ErrorKind;
    }
    impl<'s> Stream<'_, 's> {
        fn poll(&mut self) -> Result<&mut tcp::Socket<'s>, ErrorKind> {
            let now = api::timer::now_ms();
            if !crate::station::link_up() {
                return Err(ErrorKind::ConnectionAborted);
            }
            if now >= self.deadline {
                return Err(ErrorKind::TimedOut);
            }
            self.iface.poll(
                smoltcp::time::Instant::from_millis(now as i64),
                self.device,
                self.sockets,
            );
            Ok(self.sockets.get_mut::<tcp::Socket>(self.handle))
        }
    }
    impl Read for Stream<'_, '_> {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, ErrorKind> {
            if buf.is_empty() {
                return Ok(0);
            }
            loop {
                let s = self.poll()?;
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
    impl Write for Stream<'_, '_> {
        fn write(&mut self, buf: &[u8]) -> Result<usize, ErrorKind> {
            if buf.is_empty() {
                return Ok(0);
            }
            loop {
                let s = self.poll()?;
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
            self.poll()?;
            Ok(())
        }
    }

    // Wi-Fi is active. Space reads at least 16 APB clocks apart as in
    // ESP-IDF v4.4 esp_hw_support/hw_random.c.
    struct RadioRandom;
    impl rand_core::CryptoRng for RadioRandom {}
    impl rand_core::RngCore for RadioRandom {
        fn next_u32(&mut self) -> u32 {
            let start = api::time::now_us();
            while api::time::now_us().wrapping_sub(start) < 2 {
                core::hint::spin_loop();
            }
            kernel::rng::read_u32()
        }
        fn next_u64(&mut self) -> u64 {
            rand_core::impls::next_u64_via_u32(self)
        }
        fn fill_bytes(&mut self, b: &mut [u8]) {
            rand_core::impls::fill_bytes_via_next(self, b)
        }
        fn try_fill_bytes(&mut self, b: &mut [u8]) -> Result<(), rand_core::Error> {
            self.fill_bytes(b);
            Ok(())
        }
    }
    struct Buffers(*mut u8);
    impl Drop for Buffers {
        fn drop(&mut self) {
            unsafe {
                kernel::heap::free(self.0, kernel::heap::Caps::Internal);
            }
        }
    }
    pub(crate) fn get(
        stream: impl Read<Error = ErrorKind> + Write<Error = ErrorKind>,
        req: &[u8],
        resp: &mut [u8],
    ) -> Result<usize, &'static str> {
        use embedded_tls::blocking::{TlsConfig, TlsConnection, TlsContext};
        const SIZE: usize = 16640 + 1024;
        let p = unsafe { kernel::heap::alloc(SIZE, 4) };
        if p.is_null() {
            return Err("no heap for TLS records");
        }
        let mem = Buffers(p);
        let data = unsafe {
            core::ptr::write_bytes(mem.0, 0, SIZE);
            core::slice::from_raw_parts_mut(mem.0, SIZE)
        };
        let (rx, tx) = data.split_at_mut(16640);
        let mut tls = TlsConnection::<_, Suite>::new(stream, rx, tx);
        let config = TlsConfig::new().with_server_name(HOST);
        let mut provider = Provider {
            pin: Pin::default(),
            rng: RadioRandom,
        };
        tls.open(TlsContext::new(&config, &mut provider))
            .map_err(|e| {
                api::log_error!("TLS handshake {:?}", e);
                "TLS handshake failed"
            })?;
        if !provider.pin.verified {
            return Err("missing server authentication");
        }
        api::log_info!("TLS 1.3 server authenticated");
        tls.write_all(req).map_err(|_| "TLS send")?;
        tls.flush().map_err(|_| "TLS flush")?;
        let mut used = 0;
        while used < resp.len() {
            let n = tls.read(&mut resp[used..]).map_err(|_| "TLS receive")?;
            if n == 0 {
                break;
            }
            used += n;
            if resp[..used].contains(&b'\n') {
                break;
            }
        }
        let _ = tls.close();
        if used == 0 {
            return Err("empty HTTPS response");
        }
        Ok(used)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn require_pinned_name_and_server_certificate() {
        let mut pin = Pin::default();
        assert!(pin.set_hostname_verification("other.example").is_err());
        pin.set_hostname_verification(HOST).unwrap();
        assert!(pin
            .verify_certificate(&Sha256::new(), CertificateRef::with_context(&[]))
            .is_err());
        assert!(!pin.verified);
    }

    #[test]
    fn reject_unverified_handshake_and_consume_transcript_once() {
        assert!(VerifyingKey::from_sec1_bytes(KEY).is_ok());
        let mut pin = Pin::default();
        pin.set_hostname_verification(HOST).unwrap();
        let mut cert = CertificateRef::with_context(&[]);
        assert!(cert
            .entries
            .push(embedded_tls::CertificateEntryRef::X509(&[0]))
            .is_ok());
        pin.verify_certificate(&Sha256::new(), cert).unwrap();
        assert!(pin
            .verify_signature(CertificateVerifyRef {
                signature_scheme: SignatureScheme::EcdsaSecp256r1Sha256,
                signature: &[],
            })
            .is_err());
        assert!(!pin.verified);
        assert!(pin.hash.is_none());
    }
}
