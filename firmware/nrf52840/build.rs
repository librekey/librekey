//! Linker-script helper for the nRF52840 firmware.
//!
//! `memory.x` reserves the last 20 KiB of the 1 MiB flash for the credential
//! store; RAM is the full 256 KiB SRAM. The template is copied into
//! `OUT_DIR` and added to the linker search path.

use std::path::PathBuf;

fn main() {
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let memory_x = std::fs::read_to_string("memory.x").expect("read memory.x");
    std::fs::write(out_dir.join("memory.x"), memory_x).unwrap();

    println!("cargo:rustc-link-search={}", out_dir.display());
    println!("cargo:rustc-link-arg-bins=-Tlink.x");
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=build.rs");
}
