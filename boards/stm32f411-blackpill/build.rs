//! Select a KDL board profile from Cargo features and generate `board_gen.rs`.
//!
//! The board crate targets a single chip (`stm32f411`); the profile in
//! `boards/*.kdl` is the single source of truth for flash size, storage
//! layout, button/LED/keypad/display pins and `BOARD_INFO`.

use std::env;
use std::fs;
use std::path::PathBuf;

use librekey_board_config::{default_board_id, generate_rust, load_all, select_profile};

const CHIP: &str = "stm32f411";

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let boards_dir = manifest_dir.join("../../boards");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", boards_dir.display());

    let all = load_all(&boards_dir).unwrap_or_else(|e| panic!("invalid KDL board profiles: {e}"));
    for b in &all {
        println!("cargo:rerun-if-changed={}", b.source.display());
        println!(
            "cargo:rerun-if-env-changed=CARGO_FEATURE_{}",
            b.feature().to_ascii_uppercase().replace(['-', '.'], "_")
        );
    }

    let enabled_board_features: Vec<_> = all
        .iter()
        .map(|b| b.feature())
        .filter(|f| env_feature_enabled(f))
        .collect();
    if enabled_board_features.len() > 1 {
        panic!(
            "enable at most one board-* feature, found: {}",
            enabled_board_features.join(", ")
        );
    }
    if let Some(feature) = enabled_board_features.first() {
        let profile = all
            .iter()
            .find(|b| &b.feature() == feature)
            .expect("enabled board feature came from boards/*.kdl");
        if profile.chip != CHIP {
            panic!(
                "board feature `{feature}` is for chip `{}`, but this crate targets `{CHIP}`",
                profile.chip
            );
        }
    }

    let config = select_profile(&boards_dir, CHIP, &enabled_board_features)
        .unwrap_or_else(|e| panic!("cannot select board profile for `{CHIP}`: {e}"));
    let code = generate_rust(&config).unwrap_or_else(|e| panic!("cannot generate board code: {e}"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    fs::write(out_dir.join("board_gen.rs"), code).expect("write board_gen.rs");
    println!("cargo:rustc-env=LIBREKEY_BOARD_ID={}", config.id);
    let _ = default_board_id(CHIP);
}

fn env_feature_enabled(feature: &str) -> bool {
    let key = format!(
        "CARGO_FEATURE_{}",
        feature.to_ascii_uppercase().replace(['-', '.'], "_")
    );
    env::var_os(key).is_some()
}
