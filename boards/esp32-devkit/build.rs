//! Select a KDL board profile from Cargo features and generate `board_gen.rs`.
//!
//! Chip features (`esp32c3`, ...) select the MCU; at most one `board-*`
//! feature selects the board profile. Without a `board-*` feature the default
//! for the chip is used (`luatos-core-esp32c3` for C3, `<chip>-devkit`
//! otherwise). The shared driver in `librekey_board_config` reads
//! `boards/*.kdl` (single source of truth for flash mode/size, console/button/
//! LED pins, storage layout and pairing) and emits `board_gen.rs`.

const ESP32_DEVKIT_CHIPS: &[&str] = &[
    "esp32c2", "esp32c3", "esp32c5", "esp32c6", "esp32c61", "esp32h2", "esp32s3",
];

fn main() {
    librekey_board_config::build_script_for_chip_features(ESP32_DEVKIT_CHIPS);
}
