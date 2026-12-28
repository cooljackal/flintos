// SPDX-License-Identifier: Apache-2.0
#![no_std]
#![no_main]
use api::prelude::*;
kernel::flint_app!(main, abi = 2);

fn main() {
    #[cfg(feature = "core2-loopback")]
    Task::new("can", run).stack(4096).spawn().expect("spawn");
    #[cfg(not(feature = "core2-loopback"))]
    log_info!("SKIP select core2-loopback with GPIO26 free");
}

#[cfg(feature = "core2-loopback")]
fn run() {
    use esp32_twai::{Filter, Frame, Id, Mode, Twai, TwaiError};
    let p = board::active::CAN_LOOPBACK;
    for (id, other, mask) in [
        (Id::Standard(0x2ab), Id::Standard(0x2aa), 0x7ff),
        (
            Id::Extended(0x1fffffff),
            Id::Extended(0x1ffffffe),
            0x1fffffff,
        ),
        (Id::Extended(0x1234567), Id::Extended(0x123456f), 0x1ffffff8),
    ] {
        // SAFETY: opt-in on a free pad, only this task uses the controller.
        let can = unsafe {
            Twai::filtered(
                p.tx,
                p.rx,
                Mode::SelfTest,
                Filter::matching(id, mask).unwrap(),
            )
        }
        .unwrap();
        let mut frame = Frame {
            id,
            len: 0,
            data: [0; 8],
        };
        can.send(&frame).expect("send empty");
        assert_eq!(can.receive(), Ok(frame));
        frame.id = other;
        can.send(&frame).expect("send excluded");
        assert_eq!(can.receive(), Err(TwaiError::Timeout));
        frame.id = id;
        frame.len = 8;
        frame.data = [0, 255, 1, 2, 3, 4, 5, 6];
        can.send(&frame).expect("send full");
        let got = can.receive().unwrap();
        log_info!("RX {:?} {} {:?}", got.id, got.len, got.data);
        assert_eq!(got, frame);
        log_info!("PASS CAN {:?} 0/8 and filter", id);
    }

    let frame = Frame {
        id: Id::Standard(1),
        len: 0,
        data: [0; 8],
    };
    // No peer on this pad. Normal mode must finish with a missing ACK.
    let can = unsafe { Twai::new(p.tx, p.rx, Mode::Normal) }.unwrap();
    assert_eq!(can.send(&frame), Err(TwaiError::Failed));
    let listen = unsafe { Twai::new(p.tx, p.rx, Mode::ListenOnly) }.unwrap();
    assert_eq!(listen.send(&frame), Err(TwaiError::WrongMode));
    log_info!("PASS CAN single attempt without ACK and listen only");
}
