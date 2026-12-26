// SPDX-License-Identifier: Apache-2.0

//! Core2 microSD probe. Read-only unless the operator sends the exact
//! opt-in line during the prompt. Use only disposable media for this test.

#![no_std]
#![no_main]

use api::{task, Priority};
use sd_spi::{Card, BLOCK};

kernel::flint_app!(main, abi = 2);

fn main() {
    assert!(task::spawn("sd", run, Priority::Normal(2), 16384).is_some());
}

fn run() {
    task::sleep_ms(400);
    let (spi, cs) = board::m5_core2::sd_slot().unwrap();
    let mut card = Card::new(spi, cs);
    let mut original = [0; 4 * BLOCK];
    let mut check = [0; 4 * BLOCK];
    loop {
        let result = card.init(task::sleep_ms).and_then(|count| {
            api::log_info!("SD sectors {}", count);
            card.read(0, &mut original)?;
            for (i, block) in check.chunks_exact_mut(BLOCK).enumerate() {
                card.read(i as u32, block)?;
            }
            Ok(())
        });
        match result {
            Ok(()) if check == original => break,
            Ok(()) => api::log_error!("SD inconsistent reads"),
            Err(e) => api::log_warn!("SD retry {:?}", e),
        }
        task::sleep_ms(1000);
    }
    api::log_info!("SD READ PASS");
    if !confirmed() {
        api::log_info!("SD read only");
        return;
    }
    // Recheck contents just before the first destructive operation.
    if card.read(0, &mut check).is_err() || check != original {
        api::log_error!("SD changed, aborting");
        return;
    }
    let mut pattern = [0; 4 * BLOCK];
    for count in [1, 2, 4] {
        let n = count * BLOCK;
        for (i, b) in pattern[..n].iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(37) ^ (i / BLOCK) as u8 ^ count as u8;
        }
        if let Err(e) = card
            .write(0, &pattern[..n])
            .and_then(|_| card.read(0, &mut check))
        {
            api::log_error!("SD transfer failed {:?}, inspect disposable card", e);
            return;
        }
        if check[..n] != pattern[..n] || check[n..] != original[n..] {
            api::log_error!("SD mismatch at {} blocks", count);
            break;
        }
        api::log_info!("SD exact {} bytes PASS", n);
    }
    if let Err(e) = card
        .write(0, &original)
        .and_then(|_| card.read(0, &mut check))
    {
        api::log_error!("SD restore failed {:?}", e);
    } else if check == original {
        api::log_info!("SD RESTORE PASS");
    } else {
        api::log_error!("SD restore mismatch");
    }
}

fn confirmed() -> bool {
    let Some(port) = board::console() else {
        return false;
    };
    let mut buf = [0; 32];
    if port.read(&mut buf) != 0 {
        return false;
    }
    api::log_info!("SD ready: send WRITE 0-3 plus LF within 15s on disposable media");
    let mut used = 0;
    for _ in 0..1500 {
        used += port.read(&mut buf[used..]);
        if used >= b"WRITE 0-3\n".len() {
            return &buf[..used] == b"WRITE 0-3\n";
        }
        task::sleep_ms(10);
    }
    false
}
