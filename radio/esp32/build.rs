// SPDX-License-Identifier: Apache-2.0
fn main() {
    println!("cargo:rustc-check-cfg=cfg(esp32s2)");
    if std::env::var("TARGET").as_deref() == Ok("xtensa-esp32s2-none-elf") {
        println!("cargo:rustc-cfg=esp32s2");
    }
}
