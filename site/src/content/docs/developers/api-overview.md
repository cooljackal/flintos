---
title: API overview
---

The [API reference](/api/api/) includes method signatures and examples
generated from the Rust source. Start with [sending a queue message](/api/api/queue/),
[sharing a device between tasks](/api/api/mutex/) or
[reading a sensor register](/api/hal/bus/).

Run `make test-doc` to check the examples locally. Host tests run examples
that can execute on the development machine and compile those that need
a kernel or device. The same checks run in CI through `make test-host`.

## Writing an application — the system API

Everything an application calls lives in the [`api`](/api/api/) crate.

| Module | What it gives you |
|---|---|
| [`api::prelude`](/api/api/prelude/) | `use api::prelude::*;` — one glob for the logging macros, the `Task` builder, `sleep_ms`/`exit`/`wait_until`, `Error`/`Result`, the sync cells and the bus/pin/stream surface |
| [`api::task`](/api/api/task/) | The `Task` builder (`Task::new(name, entry).priority(..).stack(..).on_core(..).spawn()`), plus `spawn`/`spawn_on` free fns, `sleep_ms`, `yield_now`, `exit`, `wait_until` |
| [`api::queue`](/api/api/queue/) | Typed, bounded queues; `send`/`recv` with timeout, `send_isr` from an interrupt |
| [`api::mutex`](/api/api/mutex/) | `Mutex` with priority inheritance; `lock` returns a guard |
| [`api::sync`](/api/api/sync/) | `Once` and `CsCell` shared-static cells (also re-exported at the crate root) |
| [`api::timer`](/api/api/timer/) | `now_ms` and the monotonic tick |
| [`api::time`](/api/api/time/) | `now_us` — microsecond monotonic clock, for timing shorter than a tick |
| [`api::interrupt`](/api/api/interrupt/) | `connect(source, handler)` — route a peripheral IRQ to a top-half |
| [`api::dma`](/api/api/dma/) | `alloc`/`begin`/`await_transfer` for drivers that move blocks |
| `api::Error` / `api::Result` | The one error type an application `?`s into (re-exported from `hal`) |
| [`api::debug`](/api/api/debug/) | `log_error!`…`log_trace!`, metrics, stack high-water marks, panic capture |

Start with [Tutorial: Hello World](/tutorials/hello-world/).

## Writing a driver — the layer contracts

A driver implements one trait for its layer and calls only the layer below. The
traits are the contract; the [rustdoc](/api/hal/bus/)
carries the exact signatures.

| You are writing | Implement | Reference |
|---|---|---|
| A sensor / display / LED (Layer 3) | uses a `BusHandle`, or a `lib/` device trait like `LedStrip` | [`hal::bus::BusHandle`](/api/hal/bus/#bushandle), [`led_strip`](/api/led-strip/) |
| A protocol bus (Layer 2) | [`api::bus::Bus`](/api/hal/bus/#bus) | e.g. [`spi_bus`](/api/spi-bus/), [`i2c_bus`](/api/i2c-bus/) |
| A peripheral register driver (Layer 1) | [`hal::bus::PhysicalBus`](/api/hal/bus/#physicalbus) | the `esp32-*` driver crates |

Start with [Writing a Driver](/developers/writing-a-driver/), which walks one example per layer.

## Portable libraries

The [`lib/`](/api/led-strip/) crates —
`led-strip`, `led-matrix`, `crypto`, `wpa`, `kvstore`, `heap` — hold device-class
contracts and pure code with no hardware. See [Libraries](/developers/libraries/).

## What's not here

The reference covers the crates that build on the host: the `api` surface, the
driver/bus traits, the logical drivers, and `lib/*`. Architecture- and
chip-specific internals (`arch/*`, `soc/*`) are documented in their own source
and in the [Hardware](/hardware/soc-esp32/) pages, not in this reference.
