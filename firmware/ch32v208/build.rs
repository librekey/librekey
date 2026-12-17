//! Linker-script helper for the CH32V208 firmware.
//!
//! The credential store lives in the last 7.5 KiB of flash, so the linker
//! must be told to leave that region alone (`CODE_LENGTH` depends on the chip
//! variant selected through cargo features).

use std::path::PathBuf;

fn main() {
    let rbt = std::env::var_os("CARGO_FEATURE_CH32V208RBT6").is_some();
    let wbu = std::env::var_os("CARGO_FEATURE_CH32V208WBU6").is_some();
    let (code_len, ram_len) = if rbt {
        // 128 KiB flash = 123392 B code + 7680 B credential store, 64 KiB RAM.
        ("123392", "64K")
    } else if wbu {
        // CH32V208WBU6: 128 KiB flash, 64 KiB RAM.
        ("123392", "64K")
    } else {
        panic!("enable the ch32v208rbt6 or ch32v208wbu6 feature");
    };

    let template = std::fs::read_to_string("memory.x").expect("read memory.x");
    let memory_x = template
        .replace("@CODE_LENGTH@", code_len)
        .replace("@RAM_LENGTH@", ram_len);

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("memory.x"), memory_x).unwrap();

    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    // Merge identical code/rodata functions to fit the tight CH32 code region.
    println!("cargo:rustc-link-arg-bins=--icf=all");
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
}
