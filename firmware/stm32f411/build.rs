//! Linker-script helper for the STM32F411 firmware.
//!
//! STM32F411 flash sectors 5, 6 and 7 (the last 384 KiB) are reserved for the
//! two credential-store banks and the hot metadata region (see
//! `librekey-stm32f4::store`), so the firmware code region ends at
//! 0x0802_0000 (128 KiB).

use std::path::PathBuf;

fn main() {
    let code_len = "128K";
    let ram_len = "128K";

    let template = std::fs::read_to_string("memory.x").expect("read memory.x");
    let memory_x = template
        .replace("@CODE_LENGTH@", code_len)
        .replace("@RAM_LENGTH@", ram_len);

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("memory.x"), memory_x).unwrap();

    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:rustc-link-arg-bins=--nmagic");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
}
