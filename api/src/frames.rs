// SPDX-License-Identifier: Apache-2.0

//! Fixed-length UART frames. A driver supplies its own header and checksum.

use crate::{ByteStream, StreamErrors};

/// Single-reader buffer. Partial frames survive between polls.
pub struct Frames<'a, const N: usize> {
    port: &'a dyn ByteStream,
    bytes: [u8; N],
    used: usize,
}

impl<'a, const N: usize> Frames<'a, N> {
    /// ```no_run
    /// fn example(uart: &dyn api::ByteStream) {
    ///     let mut frames = api::frames::Frames::<9>::new(uart);
    ///     let reading = frames.poll(|frame| frame.starts_with(&[0x59, 0x59]));
    /// }
    /// ```
    pub fn new(port: &'a dyn ByteStream) -> Self {
        Self {
            port,
            bytes: [0; N],
            used: 0,
        }
    }

    /// Consume at most N bytes, stopping at the first valid frame. Slide
    /// past corrupt data one byte at a time so overlapping headers survive.
    /// A line error invalidates the pending frame and is reported once.
    ///
    /// ```no_run
    /// fn example(uart: &dyn api::ByteStream) {
    ///     let mut frames = api::frames::Frames::<9>::new(uart);
    ///     let reading = frames.poll(|frame| frame.starts_with(&[0x59, 0x59]));
    /// }
    /// ```
    pub fn poll(&mut self, valid: fn(&[u8; N]) -> bool) -> Result<Option<[u8; N]>, StreamErrors> {
        self.check_line()?;
        let mut budget = N;
        while budget > 0 {
            let end = N.min(self.used + budget);
            let count = self.port.read(&mut self.bytes[self.used..end]);
            self.check_line()?;
            if count == 0 {
                break;
            }
            budget -= count;
            self.used += count;
            if self.used == N {
                if valid(&self.bytes) {
                    self.used = 0;
                    return Ok(Some(self.bytes));
                }
                self.bytes.copy_within(1.., 0);
                self.used -= 1;
            }
        }
        Ok(None)
    }

    fn check_line(&mut self) -> Result<(), StreamErrors> {
        let errors = self.port.errors();
        if errors.any() {
            self.used = 0;
            return Err(errors);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

    struct Port {
        input: &'static [u8],
        pos: AtomicUsize,
        overrun: AtomicBool,
    }

    impl ByteStream for Port {
        fn read(&self, buf: &mut [u8]) -> usize {
            let Some(b) = self.input.get(self.pos.load(Relaxed)) else {
                return 0;
            };
            buf[0] = *b;
            self.pos.fetch_add(1, Relaxed);
            1
        }
        fn write(&self, _: &[u8]) -> usize {
            unreachable!()
        }
        fn errors(&self) -> StreamErrors {
            StreamErrors {
                overrun: self.overrun.swap(false, Relaxed),
                ..Default::default()
            }
        }
    }

    #[test]
    fn resync_preserves_overlapping_headers_and_stops_after_one_packet() {
        let port = Port {
            input: b"aaa!aa!",
            pos: AtomicUsize::new(0),
            overrun: AtomicBool::new(false),
        };
        let mut reader = Frames::new(&port);
        let poll = |r: &mut Frames<3>| r.poll(|x| x == b"aa!");
        assert_eq!(poll(&mut reader), Ok(None));
        assert_eq!(port.pos.load(Relaxed), 3);
        assert_eq!(poll(&mut reader), Ok(Some(*b"aa!")));
        assert_eq!(port.pos.load(Relaxed), 4);
        assert_eq!(poll(&mut reader), Ok(Some(*b"aa!")));
        assert_eq!(poll(&mut reader), Ok(None));
    }

    #[test]
    fn line_error_discards_partial_frame() {
        let port = Port {
            input: b"xaa!aa!",
            pos: AtomicUsize::new(0),
            overrun: AtomicBool::new(false),
        };
        let mut reader = Frames::new(&port);
        let mut poll = || reader.poll(|x: &[u8; 3]| x == b"aa!");
        assert_eq!(poll(), Ok(None));
        port.overrun.store(true, Relaxed);
        assert!(poll().unwrap_err().overrun);
        assert_eq!(poll(), Ok(None));
        assert_eq!(poll(), Ok(Some(*b"aa!")));
    }
}
