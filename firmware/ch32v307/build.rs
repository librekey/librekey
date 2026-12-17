//! Linker-script helper for the CH32V307 firmware.
//!
//! The credential store lives in the last 20 KiB of the zero-wait `USR_1`
//! flash block, so the linker must leave that region alone:
//! `FLASH = USR_1 (256 KiB) - 20 KiB = 241664 B` of code space, 64 KiB RAM.

use std::path::PathBuf;

fn main() {
    let vct = std::env::var_os("CARGO_FEATURE_CH32V307VCT6").is_some();
    let rct = std::env::var_os("CARGO_FEATURE_CH32V307RCT6").is_some();
    let (code_len, ram_len) = if vct || rct {
        // 256 KiB USR_1 - 20 KiB store = 241664 B code, 64 KiB RAM.
        ("241664", "64K")
    } else {
        panic!("enable the ch32v307vct6 or ch32v307rct6 feature");
    };

    let template = std::fs::read_to_string("memory.x").expect("read memory.x");
    let memory_x = template
        .replace("@CODE_LENGTH@", code_len)
        .replace("@RAM_LENGTH@", ram_len);

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("memory.x"), memory_x).unwrap();

    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    // Merge identical code/rodata functions to keep the image compact.
    println!("cargo:rustc-link-arg-bins=--icf=all");
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
}
