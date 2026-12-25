---
title: "Upgrading"
---

```bash
make upgrade
```

Pulls, rebuilds every application in `apps/`, and tells you which ones broke
and why.

FlintOS moves fast. Your application is a separate crate, so a pull never
touches `apps/<yours>/` — what it does change is the kernel underneath it.

## What you get

```
Updated 990ff28 -> a1b2c3d

The application-facing API changed:
  api/src/task.rs

CHANGELOG.md changed. Breaking entries now present:
  - Applications must declare an ABI version. ...

==> Rebuilding 2 application(s)
  demo           ok
  hello          BROKEN

1 application(s) broke.

--- hello ---
  error: FlintOS ABI mismatch: this application declares `abi = 1`, ...
  Apply the Breaking entries above, then bump the abi in flint_app!.
```

Exits non-zero if anything broke, so it works in a script.

| Option | Effect |
|---|---|
| `make upgrade PULL=0` | Check what's already checked out — no pull |
| `make upgrade BOARD=board-m5-atom-matrix` | Rebuild against a different board |

It refuses to pull with uncommitted changes. An upgrade merged into dirty state
is hard to unpick when it goes wrong.

## The ABI declaration

Every application states what it was written against:

```rust
kernel::flint_app!(main, abi = 2);
```

The kernel checks it at compile time. A mismatch fails the build naming the
cause, instead of erroring somewhere in your own code:

```
error: FlintOS ABI mismatch: this application declares `abi = 1`, which is not
       the ABI this kernel provides (see `api::ABI`).
       Read the Breaking entries in CHANGELOG.md, apply them, then update the
       declaration in flint_app!.
  --> apps/examples/hello/src/main.rs:14:1
```

The number bumps whenever the surface you compile against changes
incompatibly — a signature in `api`, a `hal` type you name, the `flint_app!`
contract, or a board manifest's shape.

## What to do when something breaks

1. Read the **Breaking** entries in
   [CHANGELOG.md](https://github.com/cooljackal/flintos/blob/main/CHANGELOG.md).
   Each says what to change, not just what changed.
2. Apply them.
3. Bump the `abi` number in your `flint_app!`.
4. `make upgrade PULL=0` to confirm.

Step 3 is deliberately manual. Bumping it automatically would let an
application claim compatibility nobody checked.

## Pinning a separate application

From a clean FlintOS checkout at a published commit, use Python 3.9 or newer
to create a standalone hello application. For example, on the ESP32-S2 run

```bash
python3 tools/new-external-app.py ../my-app
cd ../my-app
cargo +esp build --target xtensa-esp32s2-none-elf --features kernel/board-esp32s2,kernel/debug-level-1
espflash flash --chip esp32s2 --flash-mode dio --monitor target/xtensa-esp32s2-none-elf/debug/flint-app
```

For a classic ESP32 use `xtensa-esp32-none-elf` and `kernel/board-esp32-devkitc`.
For a Pico use `cargo build` with `thumbv6m-none-eabi` and
`kernel/board-raspberry-pi-pico`. These examples use no optional radio archives.

Keep `.cargo/config.toml`, `build.rs` and `Cargo.lock` in your app repository.
To upgrade, change all three `rev` values in `Cargo.toml` to the same full
commit hash, rebuild and review the lockfile. The linker scripts come from
that revision.

For unpublished changes, commit locally and pass `--local` to the generator.
This pins a file URL that depends on the checkout staying at its current path.

## Migration notes

### Reserved flash

Previously an RP2040 image could occupy all 2 MiB. Back up any data at offsets 0x1fc000 through 0x1fffff before upgrading. Move custom partitions below 0x1fc000 and reserve the final 16 KiB for settings. Replace constant construction of `FlashStorage::nvs()` with one exclusive runtime open during initialization.

### Bus configuration

Replace `BusConfig::Uart { ... }` with `BusConfig::uart_8n1(tx, rx, baud)` for 8N1. Move `PhysicalBus::raw_transfer` implementations to `PhysicalTransfer::exchange(&self, tx, rx)`. Keep initialization on `PhysicalBus`, remove `set_enabled` calls and use `fifo_exchange` for direct SPI transfers of up to 64 bytes. Then declare ABI 2.

### Shared buses

Replace each addressed `I2cBus` with a device from one shared controller. Create `let ctrl = I2cController::new(phys);` once and pass `&ctrl.device(addr)` to the driver, binding the device to a local variable if the driver outlives the statement. Change stored `BusHandle` fields to `BusHandle<'a>` and carry the lifetime on the driver. Move interrupt-time bus calls into a task because the shared bus takes a mutex.

### Physical driver paths

Change paths such as `drivers/physical/esp32-gpio` to `drivers/physical/esp32/gpio`. Keep the Cargo package name `esp32-gpio`.

### Peripheral crates

Replace `use soc_esp32::rmt::Rmt;` with `use esp32_rmt::Rmt;` and add the `esp32-rmt` dependency. Direct watchdog and RNG users should add `esp32-wdt` and `esp32-rng` respectively. Users of `kernel::watchdog` and `kernel::rng` need no edits.

### Atom selection

Replace `BOARD=board-m5-atom` in scripts and feature lists with `board-m5-atom-lite` for the single LED or `board-m5-atom-matrix` for the 5x5 panel.

### Application entry

Replace `kernel::flint_app!(main);` with an explicit ABI declaration. For the current tree, apply the bus changes above first, then use `kernel::flint_app!(main, abi = 2);`.

### Package names

Drop the `flint-` prefix in Cargo dependencies and the `flint_` prefix in Rust imports. For example, `flint-api` becomes `api` and `use flint_api::task;` becomes `use api::task;`.

### Workspace paths

Update relative dependency paths and build scripts. Replace `flint-hal/` with `hal/`, `arch/flint-arch-xtensa/` with `arch/xtensa/`, `soc/flint-soc-esp32/` with `soc/esp32/` and `flint-build/` with `tools/build/`.

### Test feature

Replace `phase0-tests` with `self-test` in feature forwarding and build commands. For example, use `--features kernel/self-test`.

## For contributors

For each new breaking change, add a uniquely titled migration note above. Show the old usage and its replacement. Link the changelog item to that heading using the same format as the existing entries.

CI fails a pull request that touches `api/`, `hal/` or `board/` without
updating `CHANGELOG.md`. Those crates are what applications compile against, so
a change there can break code in a repository nobody on the PR can see, and
this file is the only way its author finds out what to do.

If the change genuinely cannot affect an application, put it under **Added** or
**Fixed** rather than skipping the file.
