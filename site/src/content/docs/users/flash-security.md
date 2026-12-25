---
title: Flash encryption and secure boot
description: What the standard ESP32 and ESP32-S2 builds leave unchanged and what to check before provisioning.
---

<!-- SPDX-License-Identifier: Apache-2.0 -->

**FlintOS does not provision either protection.** Use an unprovisioned
development board for the [quickstart](/users/quickstart/). If you inherited
a board with unknown security settings, check its provisioning records before
flashing it. A normal FlintOS image may leave a secured board unable to boot.

| Protection | What it does | What changes for updates |
|---|---|---|
| Secure boot | The ROM verifies the bootloader, which verifies the application. | Each update needs a signature trusted by the device. Losing the only trusted signing key can end the ability to ship updates. |
| Flash encryption | Protects selected contents of external flash against reading the chip directly. | The image must follow that device’s encryption and update policy. A raw backup may be unusable on another board. |

Signing alone leaves firmware readable. Encryption alone does not authenticate
its author. Neither feature protects secrets printed to the console.

## What the normal build does

- `make build` compiles and links locally. `make build-release` changes the
  Cargo profile. Neither command communicates with the board.
- `make flash` sends an image with `espflash`. The stock recipes have no
  signing step, key provisioning or eFuse programming command. They do not
  request a security-enabling bootloader.
- **Flashing still overwrites storage.** A custom bootloader can provision
  security on first boot even when the flashing command contains no eFuse
  operation. Check the bootloader and partition layout as well as the app.

## Before committing a device

An eFuse is a one-time programmable bit in the chip. Erasing flash cannot
restore it. Security settings can restrict serial recovery and JTAG debugging.
Plan how to sign, deliver and recover an update before locking down a device.
Keep private keys out of source control and build logs.

Confirm the exact chip revision and use its own provisioning guide. The
classic ESP32 supports secure boot v2 from revision 3.0. The S2 uses v2
and has different flash encryption controls. In particular, the flash
encryption **release mode** described by Espressif is a device policy,
independent of Cargo’s release profile.

| Chip | Espressif guides |
|---|---|
| ESP32 | [Secure boot v2](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/security/secure-boot-v2.html) and [flash encryption](https://docs.espressif.com/projects/esp-idf/en/stable/esp32/security/flash-encryption.html) |
| ESP32-S2 | [Secure boot v2](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s2/security/secure-boot-v2.html) and [flash encryption](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s2/security/flash-encryption.html) |
