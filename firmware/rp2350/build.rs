//! Linker-script helper for the RP2350 firmware.
//!
//! The top 20 KiB of the 4 MiB QSPI flash is reserved for the credential
//! store (two banks, hot log and two large-blob banks; see
//! `librekey-rp2350::store`), so the
//! firmware `FLASH` region ends before it. RP2350 images start at the XIP
//! origin with the bootrom `IMAGE_DEF` block (emitted by `embassy-rp`), not a
//! 256-byte boot2 stage.

use std::path::PathBuf;

fn main() {
    let template = std::fs::read_to_string("memory.x").expect("read memory.x");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    std::fs::write(out_dir.join("memory.x"), template).unwrap();

    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:rustc-link-arg-bins=--nmagic");
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
}
