// SPDX-License-Identifier: Apache-2.0

//! The kernel is a library, so nothing links here — the linker script is
//! supplied by each application's own build script (`build::link()`).
//! This build script exists only to rebuild the kernel when the memory map
//! changes, since a change there invalidates the addresses baked into
//! `boot.rs`'s diagnostics and the stack-pool bounds.

fn main() {
    let target = std::env::var("TARGET").unwrap();
    let s2 = std::env::var_os("CARGO_FEATURE_SOC_ESP32S2").is_some();
    if target.starts_with("xtensa-") {
        assert_eq!(s2, target == "xtensa-esp32s2-none-elf", "S2 board and target must match");
    }
    let manifest = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ld_script = manifest
        .parent()
        .unwrap()
        .join("arch")
        .join("xtensa")
        .join(if s2 { "esp32s2.ld" } else { "flint32.ld" });
    println!("cargo:rerun-if-changed={}", ld_script.display());
}
