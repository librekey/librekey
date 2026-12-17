//! KDL board profiles: the single source of truth for a LibreKey board's
//! chip, flash parameters, console/button/LED pins, storage layout, pairing
//! IO capability and generated Rust wiring.
//!
//! Profiles live in `boards/*.kdl` (schema version 1). The board crate's
//! `build.rs` selects one profile from its Cargo features and writes
//! `OUT_DIR/board_gen.rs`; host tools (justfile, packaging scripts, the
//! LibrePass hardware page) use the `librekey-board-config` CLI to query the
//! same files.
//!
//! ```kdl
//! schema-version 1
//! board "luatos-core-esp32c3" {
//!     name "LuatOS CORE-ESP32-C3"
//!     chip "esp32c3"
//!     target "riscv32imc-unknown-none-elf"
//!     flash {
//!         size "4mb"
//!         mode "dio"
//!     }
//!     transports {
//!         ble
//!     }
//!     console {
//!         usb-serial-jtag {
//!             dp 19
//!             dm 18
//!         }
//!         uart0 {
//!             tx 21
//!             rx 20
//!             baud 115200
//!         }
//!     }
//!     button "boot" {
//!         pin 9
//!         active "low"
//!     }
//!     led "d4" {
//!         pin 12
//!         active "high"
//!         role "heartbeat"
//!     }
//!     led "d5" {
//!         pin 13
//!         active "high"
//!         role "ble-status"
//!     }
//!     storage {
//!         partition "storage"
//!         credential-bytes 12288
//!         bond-bytes 4096
//!     }
//!     pairing {
//!         io "just-works"
//!     }
//! }
//! ```

#[allow(dead_code)]
mod kdl_tree;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub use kdl_tree::Error;
use kdl_tree::{KNode, Value};

pub const SCHEMA_VERSION: i128 = 1;
pub const BOARD_FILE_EXT: &str = "kdl";
pub const CHIPS: &[&str] = &[
    "esp32c2", "esp32c3", "esp32c5", "esp32c6", "esp32c61", "esp32h2",
];

/// Supported pairing IO capabilities (SMP).
pub const PAIRING_IO: &[&str] = &["just-works", "passkey", "numeric-comparison"];
/// Supported flash modes (`default` leaves espflash's default untouched).
pub const FLASH_MODES: &[&str] = &["default", "dio", "qio", "qout", "dout"];
/// Supported display values in `peripherals`.
pub const DISPLAY_KINDS: &[&str] = &["none", "mono128x64"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbConsole {
    pub dp: u8,
    pub dm: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UartConsole {
    pub tx: u8,
    pub rx: u8,
    pub baud: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonConfig {
    pub name: String,
    pub pin: u8,
    pub active_low: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedConfig {
    pub name: String,
    pub pin: u8,
    pub active_high: bool,
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashConfig {
    pub size_bytes: usize,
    pub mode: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportConfig {
    pub ble: bool,
    pub usb_hid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeripheralsConfig {
    pub display: String,
    pub keypad: bool,
    pub fingerprint: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageConfig {
    pub partition: String,
    pub credential_bytes: usize,
    pub bond_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingConfig {
    pub io: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardConfig {
    pub id: String,
    pub name: String,
    pub chip: String,
    pub target: String,
    pub flash: FlashConfig,
    pub transports: TransportConfig,
    pub console_usb: Option<UsbConsole>,
    pub console_uart0: Option<UartConsole>,
    pub button: Option<ButtonConfig>,
    pub leds: Vec<LedConfig>,
    pub peripherals: PeripheralsConfig,
    pub storage: StorageConfig,
    pub pairing: PairingConfig,
    pub source: PathBuf,
}

impl BoardConfig {
    /// Cargo feature that selects this board profile.
    pub fn feature(&self) -> String {
        board_feature(&self.id)
    }

    pub fn has_console(&self) -> bool {
        self.console_usb.is_some() || self.console_uart0.is_some()
    }
}

pub fn board_feature(id: &str) -> String {
    format!("board-{}", id.to_ascii_lowercase())
}

pub fn chip_display_name(chip: &str) -> Option<&'static str> {
    Some(match chip {
        "esp32c2" => "ESP32-C2",
        "esp32c3" => "ESP32-C3",
        "esp32c5" => "ESP32-C5",
        "esp32c6" => "ESP32-C6",
        "esp32c61" => "ESP32-C61",
        "esp32h2" => "ESP32-H2",
        _ => return None,
    })
}

pub fn chip_target(chip: &str) -> Option<&'static str> {
    Some(match chip {
        "esp32c2" | "esp32c3" => "riscv32imc-unknown-none-elf",
        "esp32c5" | "esp32c6" | "esp32c61" | "esp32h2" => "riscv32imac-unknown-none-elf",
        _ => return None,
    })
}

/// Profile used when no `board-*` Cargo feature is enabled.
pub fn default_board_id(chip: &str) -> String {
    match chip {
        // The LuatOS CORE-ESP32-C3 is the reference C3 board.
        "esp32c3" => "luatos-core-esp32c3".to_string(),
        other => format!("{other}-devkit"),
    }
}

pub fn boards_dir_default() -> PathBuf {
    if let Ok(dir) = std::env::var("LIBREKEY_BOARDS_DIR") {
        return PathBuf::from(dir);
    }
    let cwd = PathBuf::from("boards");
    if cwd.is_dir() {
        return cwd;
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../boards")
}

pub fn load_all(dir: &Path) -> Result<Vec<BoardConfig>, Error> {
    let entries = fs::read_dir(dir)
        .map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some(BOARD_FILE_EXT))
        .collect();
    files.sort();
    let mut out = Vec::new();
    let mut seen = BTreeMap::new();
    for file in files {
        let src = fs::read_to_string(&file)
            .map_err(|e| Error::new(format!("cannot read {}: {e}", file.display())))?;
        let cfg = parse_profile(&src)
            .map_err(|e| Error::new(format!("{}: {e}", file.display())))?;
        let cfg = BoardConfig { source: file.clone(), ..cfg };
        if let Some(prev) = seen.insert(cfg.id.clone(), file.clone()) {
            return Err(Error::new(format!(
                "duplicate board id `{}` in {} and {}",
                cfg.id,
                prev.display(),
                file.display()
            )));
        }
        out.push(cfg);
    }
    if out.is_empty() {
        return Err(Error::new(format!("no board profiles (*.{BOARD_FILE_EXT}) in {}", dir.display())));
    }
    Ok(out)
}

pub fn load_profile(dir: &Path, id: &str) -> Result<BoardConfig, Error> {
    load_all(dir)?
        .into_iter()
        .find(|b| b.id == id)
        .ok_or_else(|| Error::new(format!("unknown board profile `{id}` in {}", dir.display())))
}

/// Pick the board profile for a board-crate build. `enabled_features` are
/// Cargo feature names (`esp32c3`, `board-esp32c3-devkit`, ...).
pub fn select_profile(
    dir: &Path,
    chip: &str,
    enabled_features: &[String],
) -> Result<BoardConfig, Error> {
    let all = load_all(dir)?;
    let chip_profiles: Vec<&BoardConfig> = all.iter().filter(|b| b.chip == chip).collect();
    let selected: Vec<&BoardConfig> = chip_profiles
        .iter()
        .copied()
        .filter(|b| enabled_features.iter().any(|f| f == &b.feature()))
        .collect();
    match selected.as_slice() {
        [one] => Ok((*one).clone()),
        [] => {
            let id = default_board_id(chip);
            chip_profiles
                .iter()
                .find(|b| b.id == id)
                .map(|b| (*b).clone())
                .ok_or_else(|| {
                    Error::new(format!(
                        "no board profile for chip `{chip}` (expected `{id}`); add boards/{id}.kdl or enable a board-* feature"
                    ))
                })
        }
        many => Err(Error::new(format!(
            "multiple board profiles selected: {} (enable exactly one board-* feature)",
            many.iter().map(|b| b.id.as_str()).collect::<Vec<_>>().join(", ")
        ))),
    }
}

fn parse_size(raw: &str) -> Result<usize, Error> {
    let s = raw.trim().to_ascii_lowercase();
    let (digits, mult) = if let Some(v) = s.strip_suffix("mb") {
        (v, 1024 * 1024)
    } else if let Some(v) = s.strip_suffix("kb") {
        (v, 1024)
    } else if let Some(v) = s.strip_suffix('b') {
        (v, 1)
    } else {
        (s.as_str(), 1)
    };
    let n: usize = digits
        .trim()
        .parse()
        .map_err(|_| Error::new(format!("invalid size `{raw}` (use e.g. \"4mb\" or bytes)")))?;
    if n == 0 {
        return Err(Error::new(format!("size `{raw}` must be non-zero")));
    }
    n.checked_mul(mult)
        .ok_or_else(|| Error::new(format!("size `{raw}` overflows usize")))
}

fn expect_leaf(node: &KNode, context: &str) -> Result<(), Error> {
    if !node.children.is_empty() {
        return Err(Error::new(format!("{context}: `{}` must not have children", node.name)));
    }
    if !node.props.is_empty() {
        return Err(Error::new(format!("{context}: `{}` does not take properties", node.name)));
    }
    Ok(())
}

fn expect_string_arg(node: &KNode, context: &str) -> Result<String, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!("{context}: `{}` expects exactly one string argument", node.name)));
    }
    node.arg_str(0)
        .map(str::to_string)
        .ok_or_else(|| Error::new(format!("{context}: `{}` argument must be a string", node.name)))
}

fn expect_u8(node: &KNode, context: &str, what: &str) -> Result<u8, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!("{context}: `{what}` expects one integer argument")));
    }
    match node.arg(0).and_then(Value::as_i128) {
        Some(v) if (0..=255).contains(&v) => Ok(v as u8),
        Some(v) => Err(Error::new(format!("{context}: `{what}` = {v} is not a GPIO number (0..=255)"))),
        None => Err(Error::new(format!("{context}: `{what}` must be an integer"))),
    }
}

fn expect_u32(node: &KNode, context: &str, what: &str) -> Result<u32, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!("{context}: `{what}` expects one integer argument")));
    }
    match node.arg(0).and_then(Value::as_i128) {
        Some(v) if (0..=u32::MAX as i128).contains(&v) => Ok(v as u32),
        _ => Err(Error::new(format!("{context}: `{what}` must be a non-negative integer"))),
    }
}

fn expect_usize(node: &KNode, context: &str, what: &str) -> Result<usize, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!("{context}: `{what}` expects one integer argument")));
    }
    match node.arg(0).and_then(Value::as_i128) {
        Some(v) if v >= 0 => Ok(v as usize),
        _ => Err(Error::new(format!("{context}: `{what}` must be a non-negative integer"))),
    }
}

fn expect_bool(node: &KNode, context: &str, what: &str) -> Result<bool, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!("{context}: `{what}` expects one boolean argument")));
    }
    match node.arg(0) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(Error::new(format!("{context}: `{what}` must be true or false"))),
    }
}

fn check_children(node: &KNode, context: &str, allowed: &[&str]) -> Result<(), Error> {
    for child in &node.children {
        if !allowed.contains(&child.name.as_str()) {
            return Err(Error::new(format!(
                "{context}: unknown node `{}` (allowed: {})",
                child.name,
                allowed.join(", ")
            )));
        }
    }
    Ok(())
}

fn parse_board_node(node: &KNode) -> Result<BoardConfig, Error> {
    if !node.props.is_empty() {
        return Err(Error::new(format!("board: does not take properties")));
    }
    if node.args.len() != 1 {
        return Err(Error::new("board: expects one string id argument"));
    }
    let id = node
        .arg_str(0)
        .ok_or_else(|| Error::new("board: id must be a string"))?
        .to_string();
    if !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
        return Err(Error::new(format!(
            "board: id `{id}` must be lowercase ASCII letters/digits/hyphens"
        )));
    }
    let context = format!("board `{id}`");
    let allowed = [
        "name", "chip", "target", "flash", "transports", "console", "button", "led",
        "peripherals", "storage", "pairing",
    ];
    check_children(node, &context, &allowed)?;

    let mut name = None;
    let mut chip = None;
    let mut target = None;
    let mut flash = None;
    let mut transports = None;
    let mut console_usb = None;
    let mut console_uart0 = None;
    let mut button = None;
    let mut leds = Vec::new();
    let mut peripherals = PeripheralsConfig {
        display: "none".to_string(),
        keypad: false,
        fingerprint: false,
    };
    let mut storage = None;
    let mut pairing = None;

    for child in &node.children {
        let cctx = format!("{context} `{}`", child.name);
        match child.name.as_str() {
            "name" => {
                if name.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                name = Some(expect_string_arg(child, &cctx)?);
            }
            "chip" => {
                if chip.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                chip = Some(expect_string_arg(child, &cctx)?);
            }
            "target" => {
                if target.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                target = Some(expect_string_arg(child, &cctx)?);
            }
            "flash" => {
                if flash.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                check_children(child, &cctx, &["size", "mode"])?;
                let mut size = None;
                let mut mode = "default".to_string();
                for f in &child.children {
                    match f.name.as_str() {
                        "size" => {
                            let raw = expect_string_arg(f, &format!("{cctx} size"))?;
                            size = Some(parse_size(&raw)?);
                        }
                        "mode" => {
                            let m = expect_string_arg(f, &format!("{cctx} mode"))?;
                            if !FLASH_MODES.contains(&m.as_str()) {
                                return Err(Error::new(format!(
                                    "{cctx}: flash mode `{m}` not supported (allowed: {})",
                                    FLASH_MODES.join(", ")
                                )));
                            }
                            mode = m;
                        }
                        other => return Err(Error::new(format!("{cctx}: unknown node `{other}`"))),
                    }
                }
                let size = size.ok_or_else(|| Error::new(format!("{cctx}: missing `size`")))?;
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                flash = Some(FlashConfig { size_bytes: size, mode });
            }
            "transports" => {
                if transports.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                let mut cfg = TransportConfig { ble: false, usb_hid: false };
                check_children(child, &cctx, &["ble", "usb-hid"])?;
                for t in &child.children {
                    expect_leaf(t, &cctx)?;
                    if !t.args.is_empty() {
                        return Err(Error::new(format!("{cctx}: `{}` takes no arguments", t.name)));
                    }
                    match t.name.as_str() {
                        "ble" => cfg.ble = true,
                        "usb-hid" => cfg.usb_hid = true,
                        _ => unreachable!(),
                    }
                }
                transports = Some(cfg);
            }
            "console" => {
                if console_usb.is_some() || console_uart0.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["usb-serial-jtag", "uart0"])?;
                for c in &child.children {
                    let sub = format!("{cctx} `{}`", c.name);
                    if !c.args.is_empty() || !c.props.is_empty() {
                        return Err(Error::new(format!("{sub}: expects child nodes only")));
                    }
                    match c.name.as_str() {
                        "usb-serial-jtag" => {
                            if console_usb.is_some() {
                                return Err(Error::new(format!("{sub}: duplicate")));
                            }
                            check_children(c, &sub, &["dp", "dm"])?;
                            let mut dp = None;
                            let mut dm = None;
                            for f in &c.children {
                                match f.name.as_str() {
                                    "dp" => dp = Some(expect_u8(f, &sub, "dp")?),
                                    "dm" => dm = Some(expect_u8(f, &sub, "dm")?),
                                    other => return Err(Error::new(format!("{sub}: unknown node `{other}`"))),
                                }
                            }
                            let (dp, dm) = (
                                dp.ok_or_else(|| Error::new(format!("{sub}: missing `dp`")))?,
                                dm.ok_or_else(|| Error::new(format!("{sub}: missing `dm`")))?,
                            );
                            if dp == dm {
                                return Err(Error::new(format!("{sub}: dp and dm cannot be the same pin")));
                            }
                            console_usb = Some(UsbConsole { dp, dm });
                        }
                        "uart0" => {
                            if console_uart0.is_some() {
                                return Err(Error::new(format!("{sub}: duplicate")));
                            }
                            check_children(c, &sub, &["tx", "rx", "baud"])?;
                            let mut tx = None;
                            let mut rx = None;
                            let mut baud = 115200u32;
                            for f in &c.children {
                                match f.name.as_str() {
                                    "tx" => tx = Some(expect_u8(f, &sub, "tx")?),
                                    "rx" => rx = Some(expect_u8(f, &sub, "rx")?),
                                    "baud" => baud = expect_u32(f, &sub, "baud")?,
                                    other => return Err(Error::new(format!("{sub}: unknown node `{other}`"))),
                                }
                            }
                            let tx = tx.ok_or_else(|| Error::new(format!("{sub}: missing `tx`")))?;
                            let rx = rx.ok_or_else(|| Error::new(format!("{sub}: missing `rx`")))?;
                            if tx == rx {
                                return Err(Error::new(format!("{sub}: tx and rx cannot be the same pin")));
                            }
                            console_uart0 = Some(UartConsole { tx, rx, baud });
                        }
                        _ => unreachable!(),
                    }
                }
                if console_usb.is_none() && console_uart0.is_none() {
                    return Err(Error::new(format!("{cctx}: at least one console transport is required")));
                }
            }
            "button" => {
                if button.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate button (only one is supported)")));
                }
                if child.args.len() != 1 {
                    return Err(Error::new(format!("{cctx}: expects one string name argument")));
                }
                let bname = child
                    .arg_str(0)
                    .ok_or_else(|| Error::new(format!("{cctx}: button name must be a string")))?
                    .to_string();
                if !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: does not take properties")));
                }
                check_children(child, &cctx, &["pin", "active"])?;
                let mut pin = None;
                let mut active = "low".to_string();
                for f in &child.children {
                    match f.name.as_str() {
                        "pin" => pin = Some(expect_u8(f, &cctx, "pin")?),
                        "active" => {
                            let a = expect_string_arg(f, &format!("{cctx} active"))?;
                            if a != "low" && a != "high" {
                                return Err(Error::new(format!("{cctx}: active must be \"low\" or \"high\"")));
                            }
                            active = a;
                        }
                        other => return Err(Error::new(format!("{cctx}: unknown node `{other}`"))),
                    }
                }
                let pin = pin.ok_or_else(|| Error::new(format!("{cctx}: missing `pin`")))?;
                button = Some(ButtonConfig { name: bname, pin, active_low: active == "low" });
            }
            "led" => {
                if child.args.len() != 1 {
                    return Err(Error::new(format!("{cctx}: expects one string name argument")));
                }
                let lname = child
                    .arg_str(0)
                    .ok_or_else(|| Error::new(format!("{cctx}: led name must be a string")))?
                    .to_string();
                if !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: does not take properties")));
                }
                check_children(child, &cctx, &["pin", "active", "role"])?;
                let mut pin = None;
                let mut active = "high".to_string();
                let mut role = None;
                for f in &child.children {
                    match f.name.as_str() {
                        "pin" => pin = Some(expect_u8(f, &cctx, "pin")?),
                        "active" => {
                            let a = expect_string_arg(f, &format!("{cctx} active"))?;
                            if a != "low" && a != "high" {
                                return Err(Error::new(format!("{cctx}: active must be \"low\" or \"high\"")));
                            }
                            active = a;
                        }
                        "role" => role = Some(expect_string_arg(f, &format!("{cctx} role"))?),
                        other => return Err(Error::new(format!("{cctx}: unknown node `{other}`"))),
                    }
                }
                let pin = pin.ok_or_else(|| Error::new(format!("{cctx}: missing `pin`")))?;
                leds.push(LedConfig { name: lname, pin, active_high: active == "high", role });
            }
            "peripherals" => {
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["display", "keypad", "fingerprint"])?;
                for f in &child.children {
                    match f.name.as_str() {
                        "display" => {
                            let d = expect_string_arg(f, &format!("{cctx} display"))?;
                            if !DISPLAY_KINDS.contains(&d.as_str()) {
                                return Err(Error::new(format!(
                                    "{cctx}: display `{d}` not supported (allowed: {})",
                                    DISPLAY_KINDS.join(", ")
                                )));
                            }
                            peripherals.display = d;
                        }
                        "keypad" => peripherals.keypad = expect_bool(f, &cctx, "keypad")?,
                        "fingerprint" => peripherals.fingerprint = expect_bool(f, &cctx, "fingerprint")?,
                        _ => unreachable!(),
                    }
                }
            }
            "storage" => {
                if storage.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["partition", "credential-bytes", "bond-bytes"])?;
                let mut partition = "storage".to_string();
                let mut credential_bytes = None;
                let mut bond_bytes = None;
                for f in &child.children {
                    match f.name.as_str() {
                        "partition" => partition = expect_string_arg(f, &format!("{cctx} partition"))?,
                        "credential-bytes" => {
                            credential_bytes = Some(expect_usize(f, &cctx, "credential-bytes")?)
                        }
                        "bond-bytes" => bond_bytes = Some(expect_usize(f, &cctx, "bond-bytes")?),
                        _ => unreachable!(),
                    }
                }
                let credential_bytes = credential_bytes
                    .ok_or_else(|| Error::new(format!("{cctx}: missing `credential-bytes`")))?;
                let bond_bytes =
                    bond_bytes.ok_or_else(|| Error::new(format!("{cctx}: missing `bond-bytes`")))?;
                if credential_bytes == 0 || bond_bytes == 0 {
                    return Err(Error::new(format!("{cctx}: storage sizes must be non-zero")));
                }
                storage = Some(StorageConfig { partition, credential_bytes, bond_bytes });
            }
            "pairing" => {
                if pairing.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["io"])?;
                let mut io = None;
                for f in &child.children {
                    match f.name.as_str() {
                        "io" => {
                            let v = expect_string_arg(f, &format!("{cctx} io"))?;
                            if !PAIRING_IO.contains(&v.as_str()) {
                                return Err(Error::new(format!(
                                    "{cctx}: pairing io `{v}` not supported (allowed: {})",
                                    PAIRING_IO.join(", ")
                                )));
                            }
                            io = Some(v);
                        }
                        _ => unreachable!(),
                    }
                }
                let io = io.ok_or_else(|| Error::new(format!("{cctx}: missing `io`")))?;
                pairing = Some(PairingConfig { io });
            }
            _ => unreachable!(),
        }
    }

    let board = BoardConfig {
        id,
        name: name.ok_or_else(|| Error::new(format!("{context}: missing `name`")))?,
        chip: chip.ok_or_else(|| Error::new(format!("{context}: missing `chip`")))?,
        target: target.ok_or_else(|| Error::new(format!("{context}: missing `target`")))?,
        flash: flash.ok_or_else(|| Error::new(format!("{context}: missing `flash`")))?,
        transports: transports.ok_or_else(|| Error::new(format!("{context}: missing `transports`")))?,
        console_usb,
        console_uart0,
        button,
        leds,
        peripherals,
        storage: storage.ok_or_else(|| Error::new(format!("{context}: missing `storage`")))?,
        pairing: pairing.ok_or_else(|| Error::new(format!("{context}: missing `pairing`")))?,
        source: PathBuf::new(),
    };
    validate_board(&board)?;
    Ok(board)
}

fn validate_board(b: &BoardConfig) -> Result<(), Error> {
    let ctx = format!("board `{}`", b.id);
    let chip_display = chip_display_name(&b.chip)
        .ok_or_else(|| Error::new(format!("{ctx}: unsupported chip `{}` (supported: {})", b.chip, CHIPS.join(", "))))?;
    let expected_target = chip_target(&b.chip).unwrap();
    if b.target != expected_target {
        return Err(Error::new(format!(
            "{ctx}: target `{}` does not match chip `{}` (expected `{expected_target}`)",
            b.target, b.chip
        )));
    }
    if b.name.trim().is_empty() {
        return Err(Error::new(format!("{ctx}: name must not be empty")));
    }
    if !b.transports.ble && !b.transports.usb_hid {
        return Err(Error::new(format!("{ctx}: at least one transport (ble or usb-hid) is required")));
    }
    if b.flash.mode.eq_ignore_ascii_case("default") {
        // ok: leave the toolchain default
    }
    if b.flash.size_bytes == 0 {
        return Err(Error::new(format!("{ctx}: flash size must be non-zero")));
    }
    if b.storage.partition.is_empty() {
        return Err(Error::new(format!("{ctx}: storage partition must not be empty")));
    }

    // Board/console combinations supported by the current ESP32 board crate.
    let has_usb = b.console_usb.is_some();
    let has_uart = b.console_uart0.is_some();
    match b.chip.as_str() {
        "esp32c2" => {
            if has_usb || !has_uart {
                return Err(Error::new(format!(
                    "{ctx}: ESP32-C2 has no USB Serial/JTAG; console must be uart0 only"
                )));
            }
        }
        "esp32c3" => {
            if !has_usb || !has_uart {
                return Err(Error::new(format!(
                    "{ctx}: ESP32-C3 console currently requires usb-serial-jtag and uart0"
                )));
            }
        }
        _ => {
            if !has_usb || has_uart {
                return Err(Error::new(format!(
                    "{ctx}: {} console only supports usb-serial-jtag",
                    chip_display
                )));
            }
        }
    }
    if b.pairing.io != "just-works" {
        return Err(Error::new(format!(
            "{ctx}: ESP32 firmware currently supports pairing io \"just-works\" only (got \"{}\")",
            b.pairing.io
        )));
    }

    // LEDs are currently wired for ESP32-C3 only, in heartbeat/ble-status pairs.
    if !b.leds.is_empty() {
        if b.chip != "esp32c3" {
            return Err(Error::new(format!("{ctx}: LEDs are currently supported on ESP32-C3 only")));
        }
        if b.leds.len() != 2 {
            return Err(Error::new(format!(
                "{ctx}: ESP32-C3 status LED support requires exactly two LEDs (heartbeat + ble-status)"
            )));
        }
        let mut roles = BTreeMap::new();
        for led in &b.leds {
            let role = led
                .role
                .as_deref()
                .ok_or_else(|| Error::new(format!("{ctx}: LED `{}` is missing `role`", led.name)))?;
            if role != "heartbeat" && role != "ble-status" {
                return Err(Error::new(format!(
                    "{ctx}: LED `{}` has unknown role `{role}` (expected heartbeat or ble-status)",
                    led.name
                )));
            }
            if roles.insert(role, led).is_some() {
                return Err(Error::new(format!("{ctx}: duplicate LED role `{role}`")));
            }
        }
        // GPIO12/13 are the QIO flash IO pins; on ESP32-C3 they are only free
        // (and usable as the LuatOS LEDs) when the flash runs in DIO mode.
        let uses_qio_pin = b.leds.iter().any(|l| l.pin == 12 || l.pin == 13);
        if uses_qio_pin && b.flash.mode != "dio" {
            return Err(Error::new(format!(
                "{ctx}: LEDs on GPIO12/13 require flash mode \"dio\" (got \"{}\")",
                b.flash.mode
            )));
        }
    }

    // Pin conflicts: no GPIO may be used by two functions.
    let mut used: BTreeMap<u8, String> = BTreeMap::new();
    let mut claim = |pin: u8, what: &str| -> Result<(), Error> {
        if let Some(prev) = used.insert(pin, what.to_string()) {
            return Err(Error::new(format!(
                "{ctx}: GPIO{pin} used by both {prev} and {what}"
            )));
        }
        Ok(())
    };
    if let Some(u) = &b.console_usb {
        claim(u.dp, "console usb dp")?;
        claim(u.dm, "console usb dm")?;
    }
    if let Some(u) = &b.console_uart0 {
        claim(u.tx, "console uart0 tx")?;
        claim(u.rx, "console uart0 rx")?;
    }
    if let Some(btn) = &b.button {
        claim(btn.pin, "boot button")?;
    }
    for led in &b.leds {
        claim(led.pin, &format!("LED {}", led.name))?;
    }
    let _ = chip_display;
    Ok(())
}

pub fn parse_profile(src: &str) -> Result<BoardConfig, Error> {
    let nodes = kdl_tree::parse(src)?;
    let mut version = None;
    let mut board = None;
    for node in &nodes {
        if !node.props.is_empty() {
            return Err(Error::new(format!("top-level `{}` does not take properties", node.name)));
        }
        match node.name.as_str() {
            "schema-version" => {
                if version.is_some() {
                    return Err(Error::new("schema-version: duplicate"));
                }
                if !node.children.is_empty() || node.args.len() != 1 {
                    return Err(Error::new("schema-version: expects one integer argument"));
                }
                let v = node
                    .arg(0)
                    .and_then(Value::as_i128)
                    .ok_or_else(|| Error::new("schema-version: must be an integer"))?;
                version = Some(v);
            }
            "board" => {
                if board.is_some() {
                    return Err(Error::new("board: only one board per KDL file is supported"));
                }
                board = Some(parse_board_node(node)?);
            }
            other => {
                return Err(Error::new(format!(
                    "unknown top-level node `{other}` (expected schema-version, board)"
                )))
            }
        }
    }
    let version = version.ok_or_else(|| Error::new("missing `schema-version 1`"))?;
    if version != SCHEMA_VERSION {
        return Err(Error::new(format!(
            "unsupported schema-version {version} (expected {SCHEMA_VERSION})"
        )));
    }
    board.ok_or_else(|| Error::new("missing `board` block"))
}

fn rust_str(s: &str) -> String {
    format!("{s:?}")
}

fn rust_bytes(s: &str) -> String {
    let mut out = String::from("b\"");
    for b in s.bytes() {
        match b {
            b'\\' => out.push_str("\\\\"),
            b'"' => out.push_str("\\\""),
            b'\r' => out.push_str("\\r"),
            b'\n' => out.push_str("\\n"),
            0x20..=0x7e => out.push(b as char),
            _ => out.push_str(&format!("\\x{b:02x}")),
        }
    }
    out.push('"');
    out
}

/// Generate the Rust source included by `boards/esp32-devkit` from a board
/// profile. `OUT_DIR/board_gen.rs` provides `BOARD_INFO`, board constants and
/// pin-wiring macros (`board_console!`, `board_boot_pin!`, `board_leds!`).
pub fn generate_rust(b: &BoardConfig) -> Result<String, Error> {
    validate_board(b)?;
    let chip_display = chip_display_name(&b.chip).unwrap();
    let boot_pin = b
        .button
        .as_ref()
        .map(|b| b.pin)
        .ok_or_else(|| Error::new(format!("board `{}`: ESP32 firmware requires a boot button", b.id)))?;
    let heartbeat = b.leds.iter().find(|l| l.role.as_deref() == Some("heartbeat"));
    let ble_status = b.leds.iter().find(|l| l.role.as_deref() == Some("ble-status"));
    let banner = format!(
        "\r\nLibreKey {chip_display} ready. Press BOOT (GPIO{boot_pin}) to open the 60 s BLE discovery window.\r\n"
    );

    let mut out = String::new();
    out.push_str("// @generated by librekey-board-config from boards/");
    out.push_str(b.source.file_name().and_then(|s| s.to_str()).unwrap_or("<profile>"));
    out.push_str("; do not edit.\n\n");
    out.push_str(&format!("pub const BOARD_ID: &str = {};\n", rust_str(&b.id)));
    out.push_str(&format!("pub const BOARD_NAME: &str = {};\n", rust_str(&b.name)));
    out.push_str(&format!("pub const CHIP_NAME: &str = {};\n", rust_str(chip_display)));
    out.push_str(&format!("pub const FLASH_BYTES: usize = {};\n", b.flash.size_bytes));
    out.push_str(&format!("pub const BOARD_FLASH_MODE: &str = {};\n", rust_str(&b.flash.mode)));
    out.push_str(&format!("pub const BOARD_BOOT_PIN: u8 = {boot_pin};\n"));
    out.push_str(&format!(
        "pub const BOARD_BOOT_ACTIVE_LOW: bool = {};\n",
        b.button.as_ref().is_some_and(|btn| btn.active_low)
    ));
    out.push_str(&format!("pub const BOOT_GPIO_NAME: &str = \"GPIO{boot_pin}\";\n"));
    out.push_str(&format!("pub const BOARD_LED_COUNT: usize = {};\n", b.leds.len()));
    out.push_str(&format!(
        "pub const BOARD_HAS_USB_CONSOLE: bool = {};\n",
        b.console_usb.is_some()
    ));
    out.push_str(&format!(
        "pub const BOARD_HAS_UART0_CONSOLE: bool = {};\n",
        b.console_uart0.is_some()
    ));
    out.push_str(&format!(
        "pub const BOARD_UART0_TX: Option<u8> = {};\n",
        b.console_uart0.as_ref().map(|u| format!("Some({})", u.tx)).unwrap_or_else(|| "None".to_string())
    ));
    out.push_str(&format!(
        "pub const BOARD_UART0_RX: Option<u8> = {};\n",
        b.console_uart0.as_ref().map(|u| format!("Some({})", u.rx)).unwrap_or_else(|| "None".to_string())
    ));
    out.push_str(&format!(
        "pub const BOARD_UART0_BAUD: u32 = {};\n",
        b.console_uart0.as_ref().map(|u| u.baud).unwrap_or(0)
    ));
    out.push_str(&format!("pub const BOARD_PAIRING_IO: &str = {};\n", rust_str(&b.pairing.io)));
    out.push_str(&format!("pub const READY_BANNER: &[u8] = {};\n", rust_bytes(&banner)));
    out.push_str(&format!(
        "pub const BOARD_LED_HEARTBEAT_PIN: Option<u8> = {};\n",
        heartbeat.map(|l| format!("Some({})", l.pin)).unwrap_or_else(|| "None".to_string())
    ));
    out.push_str(&format!(
        "pub const BOARD_LED_BLE_STATUS_PIN: Option<u8> = {};\n",
        ble_status.map(|l| format!("Some({})", l.pin)).unwrap_or_else(|| "None".to_string())
    ));
    out.push_str(&format!(
        "pub const BOARD_STORAGE_PARTITION: &str = {};\n",
        rust_str(&b.storage.partition)
    ));
    out.push_str(&format!(
        "pub const BOARD_STORAGE_CREDENTIAL_BYTES: usize = {};\n",
        b.storage.credential_bytes
    ));
    out.push_str(&format!(
        "pub const BOARD_STORAGE_BOND_BYTES: usize = {};\n\n",
        b.storage.bond_bytes
    ));

    out.push_str("pub const BOARD_INFO: BoardInfo = BoardInfo {\n");
    out.push_str("    name: BOARD_NAME,\n");
    out.push_str(&format!(
        "    chip: ChipInfo {{ name: CHIP_NAME, hardware_rng: true, flash_bytes: FLASH_BYTES }},\n"
    ));
    out.push_str(&format!(
        "    transports: Transports {{ usb_hid: {}, ble: {} }},\n",
        b.transports.usb_hid, b.transports.ble
    ));
    out.push_str(&format!(
        "    peripherals: PeripheralsInfo {{ display: {}, keypad: {}, buttons: {}, led: {}, fingerprint: {}, console: {} }},\n",
        match b.peripherals.display.as_str() {
            "none" => "DisplayKind::None",
            "mono128x64" => "DisplayKind::Mono128x64",
            other => return Err(Error::new(format!("unsupported display `{other}`"))),
        },
        b.peripherals.keypad,
        b.button.is_some(),
        !b.leds.is_empty(),
        b.peripherals.fingerprint,
        b.has_console(),
    ));
    out.push_str(&format!(
        "    storage: StorageInfo {{ kind: StorageKind::InternalFlash, capacity: {} }},\n",
        b.storage.credential_bytes
    ));
    out.push_str("};\n\n");

    // Pin-wiring macros, expanded inside `Esp32DevkitBoard::new` where
    // `Console` and `StatusLeds` are in scope and `peripherals` is partially
    // moved field by field.
    out.push_str("#[allow(unused_macros)]\nmacro_rules! board_boot_pin {\n    ($p:expr) => { $p.GPIO");
    out.push_str(&boot_pin.to_string());
    out.push_str(" };\n}\n\n");

    let usb = b.console_usb.as_ref();
    let uart = b.console_uart0.as_ref();
    out.push_str("#[allow(unused_macros)]\nmacro_rules! board_console {\n    ($p:expr) => {{\n");
    if b.chip == "esp32c3" {
        let (usb, uart) = (usb.unwrap(), uart.unwrap());
        out.push_str(&format!(
            "        Console::new($p.USB_DEVICE, $p.GPIO{}, $p.GPIO{}, $p.UART0, $p.GPIO{}, $p.GPIO{})?\n",
            usb.dp, usb.dm, uart.tx, uart.rx
        ));
    } else if b.chip == "esp32c2" {
        let uart = uart.unwrap();
        out.push_str(&format!(
            "        Console::new($p.UART0, $p.GPIO{}, $p.GPIO{})?\n",
            uart.tx, uart.rx
        ));
    } else {
        let usb = usb.unwrap();
        out.push_str(&format!(
            "        Console::new($p.USB_DEVICE, $p.GPIO{}, $p.GPIO{})?\n",
            usb.dp, usb.dm
        ));
    }
    out.push_str("    }};\n}\n\n");

    out.push_str("#[allow(unused_macros)]\nmacro_rules! board_leds {\n    ($p:expr) => {\n");
    if let (Some(hb), Some(bs)) = (heartbeat, ble_status) {
        out.push_str(&format!(
            "        StatusLeds::new($p.GPIO{}, $p.GPIO{}, {}, {})\n",
            hb.pin, bs.pin, hb.active_high, bs.active_high
        ));
    } else {
        out.push_str("        StatusLeds::none()\n");
    }
    out.push_str("    };\n}\n");
    Ok(out)
}

/// Query a single field for scripts/host tools (`field <profile> <name>`).
pub fn field_value(b: &BoardConfig, field: &str) -> Result<String, Error> {
    let v = match field {
        "id" => b.id.clone(),
        "name" => b.name.clone(),
        "chip" => b.chip.clone(),
        "chip-name" => chip_display_name(&b.chip).unwrap_or("").to_string(),
        "target" => b.target.clone(),
        "feature" => b.feature(),
        "flash.size" => b.flash.size_bytes.to_string(),
        "flash.mode" => b.flash.mode.clone(),
        "flash.has-uart-bridge" => {
            // Legacy query used by flashing scripts: true when UART0 is wired.
            b.console_uart0.is_some().to_string()
        }
        "console.usb.dp" => b.console_usb.as_ref().map(|u| u.dp.to_string()).unwrap_or_default(),
        "console.usb.dm" => b.console_usb.as_ref().map(|u| u.dm.to_string()).unwrap_or_default(),
        "console.uart0.tx" => b.console_uart0.as_ref().map(|u| u.tx.to_string()).unwrap_or_default(),
        "console.uart0.rx" => b.console_uart0.as_ref().map(|u| u.rx.to_string()).unwrap_or_default(),
        "console.uart0.baud" => b.console_uart0.as_ref().map(|u| u.baud.to_string()).unwrap_or_else(|| "0".to_string()),
        "button.boot.pin" => b.button.as_ref().map(|x| x.pin.to_string()).unwrap_or_default(),
        "button.boot.active" => b
            .button
            .as_ref()
            .map(|x| if x.active_low { "low" } else { "high" }.to_string())
            .unwrap_or_default(),
        "leds.count" => b.leds.len().to_string(),
        "led.heartbeat.pin" => b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("heartbeat"))
            .map(|l| l.pin.to_string())
            .unwrap_or_default(),
        "led.ble-status.pin" => b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("ble-status"))
            .map(|l| l.pin.to_string())
            .unwrap_or_default(),
        "storage.partition" => b.storage.partition.clone(),
        "storage.credential-bytes" => b.storage.credential_bytes.to_string(),
        "storage.bond-bytes" => b.storage.bond_bytes.to_string(),
        "pairing.io" => b.pairing.io.clone(),
        "transports.ble" => b.transports.ble.to_string(),
        "transports.usb-hid" => b.transports.usb_hid.to_string(),
        other => return Err(Error::new(format!("unknown field `{other}`"))),
    };
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
schema-version 1

board "luatos-core-esp32c3" {
    name "LuatOS CORE-ESP32-C3"
    chip "esp32c3"
    target "riscv32imc-unknown-none-elf"
    flash {
        size "4mb"
        mode "dio"
    }
    transports {
        ble
    }
    console {
        usb-serial-jtag {
            dp 19
            dm 18
        }
        uart0 {
            tx 21
            rx 20
            baud 115200
        }
    }
    button "boot" {
        pin 9
        active "low"
    }
    led "d4" {
        pin 12
        active "high"
        role "heartbeat"
    }
    led "d5" {
        pin 13
        active "high"
        role "ble-status"
    }
    storage {
        partition "storage"
        credential-bytes 12288
        bond-bytes 4096
    }
    pairing {
        io "just-works"
    }
}
"#;

    #[test]
    fn parses_and_generates_sample() {
        let b = parse_profile(SAMPLE).unwrap();
        assert_eq!(b.id, "luatos-core-esp32c3");
        assert_eq!(b.flash.mode, "dio");
        assert_eq!(b.flash.size_bytes, 4 * 1024 * 1024);
        assert_eq!(b.leds.len(), 2);
        assert_eq!(b.pairing.io, "just-works");
        let code = generate_rust(&b).unwrap();
        assert!(code.contains("pub const BOARD_ID: &str = \"luatos-core-esp32c3\";"));
        assert!(code.contains("pub const BOARD_FLASH_MODE: &str = \"dio\";"));
        assert!(code.contains("StatusLeds::new($p.GPIO12, $p.GPIO13, true, true)"));
        assert!(code.contains("Console::new($p.USB_DEVICE, $p.GPIO19, $p.GPIO18, $p.UART0, $p.GPIO21, $p.GPIO20)?"));
        assert!(code.contains("$p.GPIO9"));
    }

    #[test]
    fn rejects_leds_without_dio() {
        let bad = SAMPLE.replace("mode \"dio\"", "mode \"qio\"");
        let err = parse_profile(&bad).unwrap_err().to_string();
        assert!(err.contains("GPIO12/13") && err.contains("dio"), "{err}");
    }

    #[test]
    fn rejects_duplicate_pins() {
        let bad = SAMPLE.replace("pin 13", "pin 12");
        let err = parse_profile(&bad).unwrap_err().to_string();
        assert!(err.contains("GPIO12") && err.contains("both"), "{err}");
    }

    #[test]
    fn rejects_unknown_nodes() {
        let bad = SAMPLE.replace("bond-bytes 4096", "bond-bytes 4096\n        magic 1");
        let err = parse_profile(&bad).unwrap_err().to_string();
        assert!(err.contains("unknown node `magic`"), "{err}");
    }

    #[test]
    fn repo_profiles_are_valid_and_generatable() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../boards");
        let all = load_all(&dir).unwrap();
        assert!(all.iter().any(|b| b.id == "luatos-core-esp32c3"));
        assert!(all.iter().any(|b| b.id == "esp32c3-devkit"));
        for b in &all {
            if b.chip == "esp32c3" {
                if b.id == "luatos-core-esp32c3" {
                    assert_eq!(b.leds.len(), 2);
                    assert_eq!(b.flash.mode, "dio");
                } else {
                    assert!(b.leds.is_empty());
                    assert_eq!(b.flash.mode, "default");
                }
            }
            generate_rust(b).unwrap();
        }
        let b = load_profile(&dir, "luatos-core-esp32c3").unwrap();
        assert_eq!(field_value(&b, "chip").unwrap(), "esp32c3");
        assert_eq!(field_value(&b, "flash.mode").unwrap(), "dio");
        assert_eq!(field_value(&b, "leds.count").unwrap(), "2");
    }

    #[test]
    fn default_board_selection() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../boards");
        let b = select_profile(&dir, "esp32c3", &[]).unwrap();
        assert_eq!(b.id, "luatos-core-esp32c3");
        let enabled = vec!["esp32c3".to_string(), "board-esp32c3-devkit".to_string()];
        let b = select_profile(&dir, "esp32c3", &enabled).unwrap();
        assert_eq!(b.id, "esp32c3-devkit");
        let b = select_profile(&dir, "esp32c6", &[]).unwrap();
        assert_eq!(b.id, "esp32c6-devkit");
    }
}
