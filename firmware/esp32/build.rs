//! Linker configuration for the ESP32 RISC-V family firmware.
//!
//! `esp-bootloader-esp-idf` renders the ESP-IDF memory layout scripts for the
//! selected chip feature into its `OUT_DIR` and puts that directory on the
//! linker search path. We only need to point the linker at the entry script,
//! `linkall.x`.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-link-arg-bin=librekey-esp32=-Tlinkall.x");
}
