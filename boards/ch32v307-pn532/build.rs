//! Select a KDL board profile from Cargo features and generate `board_gen.rs`.
//!
//! The board crate targets `ch32v307`; the shared driver in
//! `librekey_board_config` reads `boards/*.kdl` (single source of truth for
//! flash size, storage layout, pins, NFC wiring and `BOARD_INFO`) and emits
//! `board_gen.rs`.

fn main() {
    librekey_board_config::build_script_for_chip("ch32v307");
}
