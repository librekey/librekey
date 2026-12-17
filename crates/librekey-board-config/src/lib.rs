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

mod kdl_tree;

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub use kdl_tree::Error;
use kdl_tree::{KNode, Value};

pub const SCHEMA_VERSION: i128 = 1;
pub const BOARD_FILE_EXT: &str = "kdl";
pub const CHIPS: &[&str] = &[
    "esp32c2",
    "esp32c3",
    "esp32c5",
    "esp32c6",
    "esp32c61",
    "esp32h2",
    "esp32s3",
    "esp32p4",
    "ch32v203",
    "ch32v208",
    "ch32v307",
    "stm32f411",
    "rp2040",
    "rp2350",
    "nrf52840",
];

/// Chips with a hardware true random number generator.
pub fn chip_has_hardware_rng(chip: &str) -> bool {
    chip.starts_with("esp32") || chip == "rp2350" || chip == "ch32v307" || chip == "nrf52840"
}

/// ESP32 chips running the BLE firmware (the ESP32-P4 is USB-only).
fn is_esp32_ble(chip: &str) -> bool {
    chip.starts_with("esp32") && chip != "esp32p4"
}

/// Supported pairing IO capabilities (SMP); `none` marks USB-only boards.
pub const PAIRING_IO: &[&str] = &["just-works", "passkey", "numeric-comparison", "none"];
/// Supported flash modes (`default` leaves espflash's default untouched).
pub const FLASH_MODES: &[&str] = &["default", "dio", "qio", "qout", "dout"];
/// Supported display values in `peripherals`.
pub const DISPLAY_KINDS: &[&str] = &["none", "mono128x64"];

/// A board pin: either an ESP32 GPIO number (`pin 9`) or a named MCU pin
/// (`pin "PA0"`, `pin "GPIO15"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pin {
    Gpio(u8),
    Named(String),
}

impl Pin {
    /// Human-readable label used in validation errors (`GPIO9`, `PA0`).
    pub fn label(&self) -> String {
        match self {
            Pin::Gpio(n) => format!("GPIO{n}"),
            Pin::Named(s) => s.clone(),
        }
    }

    /// Raw field value for the `field` CLI (`9` or `PA0`).
    pub fn field_string(&self) -> String {
        match self {
            Pin::Gpio(n) => n.to_string(),
            Pin::Named(s) => s.clone(),
        }
    }

    /// embassy peripheral identifier used in generated pin macros.
    pub fn peripheral(&self) -> String {
        match self {
            Pin::Gpio(n) => format!("GPIO{n}"),
            Pin::Named(s) => match s.strip_prefix("GPIO") {
                Some(n) if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) => {
                    format!("PIN_{n}")
                }
                _ if is_nrf_pin(s) => s.replace('.', "_"),
                _ => s.clone(),
            },
        }
    }

    pub fn as_gpio(&self) -> Option<u8> {
        match self {
            Pin::Gpio(n) => Some(*n),
            Pin::Named(_) => None,
        }
    }
}

impl fmt::Display for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.field_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbConsole {
    pub dp: Pin,
    pub dm: Pin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UartConsole {
    pub tx: Pin,
    pub rx: Pin,
    pub baud: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ButtonConfig {
    pub name: String,
    pub pin: Pin,
    pub active_low: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedConfig {
    pub name: String,
    pub pin: Pin,
    pub active_high: bool,
    pub role: Option<String>,
}

/// Keypad matrix wiring (rows × columns).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeypadConfig {
    pub rows: Vec<Pin>,
    pub cols: Vec<Pin>,
}

/// I2C display wiring (e.g. SSD1306 OLED).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct I2cDisplayConfig {
    pub bus: String,
    pub scl: Pin,
    pub sda: Pin,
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

/// Optional NFC reader/target controller wired to the board (e.g. a PN532
/// module on a UART in HSU mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NfcConfig {
    pub controller: String,
    pub bus: String,
    pub tx: Pin,
    pub rx: Pin,
    pub baud: u32,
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
    pub nfc: Option<NfcConfig>,
    pub console_usb: Option<UsbConsole>,
    pub console_uart0: Option<UartConsole>,
    pub buttons: Vec<ButtonConfig>,
    pub leds: Vec<LedConfig>,
    pub keypad_pins: Option<KeypadConfig>,
    pub i2c_display: Option<I2cDisplayConfig>,
    pub entropy_noise: Option<Pin>,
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

    /// Button with the given KDL name (`boot`, `confirm`, `cancel`, ...).
    pub fn button(&self, name: &str) -> Option<&ButtonConfig> {
        self.buttons.iter().find(|b| b.name == name)
    }

    /// The primary confirm/boot button of the board.
    pub fn primary_button(&self) -> Option<&ButtonConfig> {
        self.button("boot")
            .or_else(|| self.button("confirm"))
            .or_else(|| self.buttons.first())
    }

    /// The single status LED of a USB board (role `status`), if any.
    pub fn status_led(&self) -> Option<&LedConfig> {
        self.leds
            .iter()
            .find(|l| l.role.as_deref() == Some("status"))
            .or_else(|| self.leds.first())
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
        "esp32s3" => "ESP32-S3",
        "esp32p4" => "ESP32-P4",
        "ch32v203" => "CH32V203",
        "ch32v208" => "CH32V208",
        "ch32v307" => "CH32V307",
        "stm32f411" => "STM32F411",
        "rp2040" => "RP2040",
        "rp2350" => "RP2350",
        "nrf52840" => "nRF52840",
        _ => return None,
    })
}

pub fn chip_target(chip: &str) -> Option<&'static str> {
    Some(match chip {
        "esp32c2" | "esp32c3" => "riscv32imc-unknown-none-elf",
        "esp32c5" | "esp32c6" | "esp32c61" | "esp32h2" => "riscv32imac-unknown-none-elf",
        "esp32s3" => "xtensa-esp32s3-none-elf",
        "esp32p4" => "riscv32imafc-unknown-none-elf",
        "ch32v203" | "ch32v208" => "riscv32imc-unknown-none-elf",
        "ch32v307" => "riscv32imafc-unknown-none-elf",
        "stm32f411" => "thumbv7em-none-eabihf",
        "rp2040" => "thumbv6m-none-eabi",
        "rp2350" => "thumbv8m.main-none-eabihf",
        "nrf52840" => "thumbv7em-none-eabihf",
        _ => return None,
    })
}

/// Profile used when no `board-*` Cargo feature is enabled.
pub fn default_board_id(chip: &str) -> String {
    match chip {
        // The LuatOS CORE-ESP32-C3 is the reference C3 board.
        "esp32c3" => "luatos-core-esp32c3".to_string(),
        "ch32v203" => "ch32v203-ref".to_string(),
        "stm32f411" => "stm32f411-blackpill".to_string(),
        "rp2040" => "rp2040-pico".to_string(),
        "rp2350" => "rp2350-pico".to_string(),
        "nrf52840" => "nrf52840-dongle".to_string(),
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
    let entries =
        fs::read_dir(dir).map_err(|e| Error::new(format!("cannot read {}: {e}", dir.display())))?;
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
        let cfg =
            parse_profile(&src).map_err(|e| Error::new(format!("{}: {e}", file.display())))?;
        let cfg = BoardConfig {
            source: file.clone(),
            ..cfg
        };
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
        return Err(Error::new(format!(
            "no board profiles (*.{BOARD_FILE_EXT}) in {}",
            dir.display()
        )));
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
            many.iter()
                .map(|b| b.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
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
        return Err(Error::new(format!(
            "{context}: `{}` must not have children",
            node.name
        )));
    }
    if !node.props.is_empty() {
        return Err(Error::new(format!(
            "{context}: `{}` does not take properties",
            node.name
        )));
    }
    Ok(())
}

fn expect_string_arg(node: &KNode, context: &str) -> Result<String, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!(
            "{context}: `{}` expects exactly one string argument",
            node.name
        )));
    }
    node.arg_str(0).map(str::to_string).ok_or_else(|| {
        Error::new(format!(
            "{context}: `{}` argument must be a string",
            node.name
        ))
    })
}

fn parse_pin_value(v: &Value, context: &str, what: &str) -> Result<Pin, Error> {
    match v {
        Value::Integer(n) if (0..=255).contains(n) => Ok(Pin::Gpio(*n as u8)),
        Value::Integer(n) => Err(Error::new(format!(
            "{context}: `{what}` = {n} is not a GPIO number (0..=255)"
        ))),
        Value::String(name)
            if !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') =>
        {
            Ok(Pin::Named(name.clone()))
        }
        _ => Err(Error::new(format!(
            "{context}: `{what}` must be a GPIO number or a pin name like \"PA0\""
        ))),
    }
}

fn expect_pin(node: &KNode, context: &str, what: &str) -> Result<Pin, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!(
            "{context}: `{what}` expects one pin name or GPIO number"
        )));
    }
    parse_pin_value(node.arg(0).unwrap(), context, what)
}

fn expect_u32(node: &KNode, context: &str, what: &str) -> Result<u32, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!(
            "{context}: `{what}` expects one integer argument"
        )));
    }
    match node.arg(0).and_then(Value::as_i128) {
        Some(v) if (0..=u32::MAX as i128).contains(&v) => Ok(v as u32),
        _ => Err(Error::new(format!(
            "{context}: `{what}` must be a non-negative integer"
        ))),
    }
}

fn expect_usize(node: &KNode, context: &str, what: &str) -> Result<usize, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!(
            "{context}: `{what}` expects one integer argument"
        )));
    }
    match node.arg(0).and_then(Value::as_i128) {
        Some(v) if v >= 0 => Ok(v as usize),
        _ => Err(Error::new(format!(
            "{context}: `{what}` must be a non-negative integer"
        ))),
    }
}

fn expect_bool(node: &KNode, context: &str, what: &str) -> Result<bool, Error> {
    expect_leaf(node, context)?;
    if node.args.len() != 1 {
        return Err(Error::new(format!(
            "{context}: `{what}` expects one boolean argument"
        )));
    }
    match node.arg(0) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(Error::new(format!(
            "{context}: `{what}` must be true or false"
        ))),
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
        return Err(Error::new("board: does not take properties".to_string()));
    }
    if node.args.len() != 1 {
        return Err(Error::new("board: expects one string id argument"));
    }
    let id = node
        .arg_str(0)
        .ok_or_else(|| Error::new("board: id must be a string"))?
        .to_string();
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(Error::new(format!(
            "board: id `{id}` must be lowercase ASCII letters/digits/hyphens"
        )));
    }
    let context = format!("board `{id}`");
    let allowed = [
        "name",
        "chip",
        "target",
        "flash",
        "transports",
        "nfc",
        "console",
        "button",
        "led",
        "peripherals",
        "storage",
        "pairing",
        "keypad",
        "i2c-display",
        "entropy",
    ];
    check_children(node, &context, &allowed)?;

    let mut name = None;
    let mut chip = None;
    let mut target = None;
    let mut flash = None;
    let mut transports = None;
    let mut nfc: Option<NfcConfig> = None;
    let mut console_usb = None;
    let mut console_uart0 = None;
    let mut buttons: Vec<ButtonConfig> = Vec::new();
    let mut leds = Vec::new();
    let mut keypad_pins: Option<KeypadConfig> = None;
    let mut i2c_display: Option<I2cDisplayConfig> = None;
    let mut entropy_noise: Option<Pin> = None;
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
                flash = Some(FlashConfig {
                    size_bytes: size,
                    mode,
                });
            }
            "transports" => {
                if transports.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                let mut cfg = TransportConfig {
                    ble: false,
                    usb_hid: false,
                };
                check_children(child, &cctx, &["ble", "usb-hid"])?;
                for t in &child.children {
                    expect_leaf(t, &cctx)?;
                    if !t.args.is_empty() {
                        return Err(Error::new(format!(
                            "{cctx}: `{}` takes no arguments",
                            t.name
                        )));
                    }
                    match t.name.as_str() {
                        "ble" => cfg.ble = true,
                        "usb-hid" => cfg.usb_hid = true,
                        _ => unreachable!(),
                    }
                }
                transports = Some(cfg);
            }
            "nfc" => {
                if nfc.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["controller", "bus", "tx", "rx", "baud"])?;
                let mut controller = None;
                let mut bus = None;
                let mut tx = None;
                let mut rx = None;
                let mut baud = 115200u32;
                for f in &child.children {
                    match f.name.as_str() {
                        "controller" => {
                            controller = Some(expect_string_arg(f, &format!("{cctx} controller"))?)
                        }
                        "bus" => bus = Some(expect_string_arg(f, &format!("{cctx} bus"))?),
                        "tx" => tx = Some(expect_pin(f, &cctx, "tx")?),
                        "rx" => rx = Some(expect_pin(f, &cctx, "rx")?),
                        "baud" => baud = expect_u32(f, &cctx, "baud")?,
                        other => {
                            return Err(Error::new(format!("{cctx}: unknown node `{other}`")));
                        }
                    }
                }
                let controller = controller
                    .ok_or_else(|| Error::new(format!("{cctx}: missing `controller`")))?;
                let bus = bus.ok_or_else(|| Error::new(format!("{cctx}: missing `bus`")))?;
                let tx = tx.ok_or_else(|| Error::new(format!("{cctx}: missing `tx`")))?;
                let rx = rx.ok_or_else(|| Error::new(format!("{cctx}: missing `rx`")))?;
                if tx == rx {
                    return Err(Error::new(format!(
                        "{cctx}: tx and rx cannot be the same pin"
                    )));
                }
                nfc = Some(NfcConfig {
                    controller,
                    bus,
                    tx,
                    rx,
                    baud,
                });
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
                                    "dp" => dp = Some(expect_pin(f, &sub, "dp")?),
                                    "dm" => dm = Some(expect_pin(f, &sub, "dm")?),
                                    other => {
                                        return Err(Error::new(format!(
                                            "{sub}: unknown node `{other}`"
                                        )));
                                    }
                                }
                            }
                            let (dp, dm) = (
                                dp.ok_or_else(|| Error::new(format!("{sub}: missing `dp`")))?,
                                dm.ok_or_else(|| Error::new(format!("{sub}: missing `dm`")))?,
                            );
                            if dp == dm {
                                return Err(Error::new(format!(
                                    "{sub}: dp and dm cannot be the same pin"
                                )));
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
                                    "tx" => tx = Some(expect_pin(f, &sub, "tx")?),
                                    "rx" => rx = Some(expect_pin(f, &sub, "rx")?),
                                    "baud" => baud = expect_u32(f, &sub, "baud")?,
                                    other => {
                                        return Err(Error::new(format!(
                                            "{sub}: unknown node `{other}`"
                                        )));
                                    }
                                }
                            }
                            let tx =
                                tx.ok_or_else(|| Error::new(format!("{sub}: missing `tx`")))?;
                            let rx =
                                rx.ok_or_else(|| Error::new(format!("{sub}: missing `rx`")))?;
                            if tx == rx {
                                return Err(Error::new(format!(
                                    "{sub}: tx and rx cannot be the same pin"
                                )));
                            }
                            console_uart0 = Some(UartConsole { tx, rx, baud });
                        }
                        _ => unreachable!(),
                    }
                }
                if console_usb.is_none() && console_uart0.is_none() {
                    return Err(Error::new(format!(
                        "{cctx}: at least one console transport is required"
                    )));
                }
            }
            "button" => {
                if child.args.len() != 1 {
                    return Err(Error::new(format!(
                        "{cctx}: expects one string name argument"
                    )));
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
                        "pin" => pin = Some(expect_pin(f, &cctx, "pin")?),
                        "active" => {
                            let a = expect_string_arg(f, &format!("{cctx} active"))?;
                            if a != "low" && a != "high" {
                                return Err(Error::new(format!(
                                    "{cctx}: active must be \"low\" or \"high\""
                                )));
                            }
                            active = a;
                        }
                        other => return Err(Error::new(format!("{cctx}: unknown node `{other}`"))),
                    }
                }
                let pin = pin.ok_or_else(|| Error::new(format!("{cctx}: missing `pin`")))?;
                buttons.push(ButtonConfig {
                    name: bname,
                    pin,
                    active_low: active == "low",
                });
            }
            "led" => {
                if child.args.len() != 1 {
                    return Err(Error::new(format!(
                        "{cctx}: expects one string name argument"
                    )));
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
                        "pin" => pin = Some(expect_pin(f, &cctx, "pin")?),
                        "active" => {
                            let a = expect_string_arg(f, &format!("{cctx} active"))?;
                            if a != "low" && a != "high" {
                                return Err(Error::new(format!(
                                    "{cctx}: active must be \"low\" or \"high\""
                                )));
                            }
                            active = a;
                        }
                        "role" => role = Some(expect_string_arg(f, &format!("{cctx} role"))?),
                        other => return Err(Error::new(format!("{cctx}: unknown node `{other}`"))),
                    }
                }
                let pin = pin.ok_or_else(|| Error::new(format!("{cctx}: missing `pin`")))?;
                leds.push(LedConfig {
                    name: lname,
                    pin,
                    active_high: active == "high",
                    role,
                });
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
                        "fingerprint" => {
                            peripherals.fingerprint = expect_bool(f, &cctx, "fingerprint")?
                        }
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
                check_children(
                    child,
                    &cctx,
                    &["partition", "credential-bytes", "bond-bytes"],
                )?;
                let mut partition = "storage".to_string();
                let mut credential_bytes = None;
                let mut bond_bytes = None;
                for f in &child.children {
                    match f.name.as_str() {
                        "partition" => {
                            partition = expect_string_arg(f, &format!("{cctx} partition"))?
                        }
                        "credential-bytes" => {
                            credential_bytes = Some(expect_usize(f, &cctx, "credential-bytes")?)
                        }
                        "bond-bytes" => bond_bytes = Some(expect_usize(f, &cctx, "bond-bytes")?),
                        _ => unreachable!(),
                    }
                }
                let credential_bytes = credential_bytes
                    .ok_or_else(|| Error::new(format!("{cctx}: missing `credential-bytes`")))?;
                let bond_bytes = bond_bytes
                    .ok_or_else(|| Error::new(format!("{cctx}: missing `bond-bytes`")))?;
                if credential_bytes == 0 {
                    return Err(Error::new(format!(
                        "{cctx}: credential-bytes must be non-zero"
                    )));
                }
                storage = Some(StorageConfig {
                    partition,
                    credential_bytes,
                    bond_bytes,
                });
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
            "keypad" => {
                if keypad_pins.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["rows", "cols"])?;
                let mut rows = None;
                let mut cols = None;
                for f in &child.children {
                    let fctx = format!("{cctx} `{}`", f.name);
                    if !f.props.is_empty() || !f.children.is_empty() || f.args.is_empty() {
                        return Err(Error::new(format!(
                            "{fctx}: expects one or more pin arguments"
                        )));
                    }
                    let pins = f
                        .args
                        .iter()
                        .map(|v| parse_pin_value(v, &fctx, &f.name))
                        .collect::<Result<Vec<Pin>, Error>>()?;
                    match f.name.as_str() {
                        "rows" => rows = Some(pins),
                        "cols" => cols = Some(pins),
                        _ => unreachable!(),
                    }
                }
                let rows = rows.ok_or_else(|| Error::new(format!("{cctx}: missing `rows`")))?;
                let cols = cols.ok_or_else(|| Error::new(format!("{cctx}: missing `cols`")))?;
                keypad_pins = Some(KeypadConfig { rows, cols });
            }
            "i2c-display" => {
                if i2c_display.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["bus", "scl", "sda"])?;
                let mut bus = "i2c1".to_string();
                let mut scl = None;
                let mut sda = None;
                for f in &child.children {
                    match f.name.as_str() {
                        "bus" => bus = expect_string_arg(f, &format!("{cctx} bus"))?,
                        "scl" => scl = Some(expect_pin(f, &cctx, "scl")?),
                        "sda" => sda = Some(expect_pin(f, &cctx, "sda")?),
                        _ => unreachable!(),
                    }
                }
                let scl = scl.ok_or_else(|| Error::new(format!("{cctx}: missing `scl`")))?;
                let sda = sda.ok_or_else(|| Error::new(format!("{cctx}: missing `sda`")))?;
                if scl == sda {
                    return Err(Error::new(format!(
                        "{cctx}: scl and sda cannot be the same pin"
                    )));
                }
                i2c_display = Some(I2cDisplayConfig { bus, scl, sda });
            }
            "entropy" => {
                if entropy_noise.is_some() {
                    return Err(Error::new(format!("{cctx}: duplicate")));
                }
                if !child.args.is_empty() || !child.props.is_empty() {
                    return Err(Error::new(format!("{cctx}: expects child nodes only")));
                }
                check_children(child, &cctx, &["noise"])?;
                for f in &child.children {
                    match f.name.as_str() {
                        "noise" => entropy_noise = Some(expect_pin(f, &cctx, "noise")?),
                        _ => unreachable!(),
                    }
                }
                if entropy_noise.is_none() {
                    return Err(Error::new(format!("{cctx}: missing `noise`")));
                }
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
        transports: transports
            .ok_or_else(|| Error::new(format!("{context}: missing `transports`")))?,
        nfc,
        console_usb,
        console_uart0,
        buttons,
        leds,
        keypad_pins,
        i2c_display,
        entropy_noise,
        peripherals,
        storage: storage.ok_or_else(|| Error::new(format!("{context}: missing `storage`")))?,
        pairing: pairing.ok_or_else(|| Error::new(format!("{context}: missing `pairing`")))?,
        source: PathBuf::new(),
    };
    validate_board(&board)?;
    Ok(board)
}

fn is_port_pin(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3
        && b[0] == b'P'
        && b[1].is_ascii_uppercase()
        && b[2..].iter().all(|c| c.is_ascii_digit())
}

/// nRF5x port pin name: `P<port>.<NN>` (e.g. `P0.06`, `P1.06`), rendered as
/// the embassy-nrf peripheral field `P0_06`.
fn is_nrf_pin(s: &str) -> bool {
    let Some((port, num)) = s.strip_prefix('P').and_then(|r| r.split_once('.')) else {
        return false;
    };
    if num.len() != 2 || !num.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(pin) = num.parse::<u8>() else {
        return false;
    };
    match port {
        "0" => pin <= 31,
        "1" => pin <= 15,
        _ => false,
    }
}

fn is_rp_gpio(s: &str) -> bool {
    s.strip_prefix("GPIO")
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

fn validate_pin_style(ctx: &str, chip: &str, pin: &Pin, what: &str) -> Result<(), Error> {
    let ok = match chip {
        c if c.starts_with("esp32") => pin.as_gpio().is_some(),
        "rp2040" | "rp2350" => matches!(pin, Pin::Named(s) if is_rp_gpio(s)),
        "ch32v203" | "ch32v208" | "ch32v307" | "stm32f411" => {
            matches!(pin, Pin::Named(s) if is_port_pin(s))
        }
        "nrf52840" => matches!(pin, Pin::Named(s) if is_nrf_pin(s)),
        _ => true,
    };
    if ok {
        Ok(())
    } else {
        let expected = match chip {
            c if c.starts_with("esp32") => "a GPIO number (e.g. pin 9)",
            "rp2040" | "rp2350" => "an RP2040/RP2350 pin name like \"GPIO15\"",
            "nrf52840" => "an nRF pin name like \"P0.06\"",
            _ => "an MCU port pin like \"PA0\"",
        };
        Err(Error::new(format!(
            "{ctx}: {what} `{}` must be {expected}",
            pin.label()
        )))
    }
}

fn validate_board(b: &BoardConfig) -> Result<(), Error> {
    let ctx = format!("board `{}`", b.id);
    let chip_display = chip_display_name(&b.chip).ok_or_else(|| {
        Error::new(format!(
            "{ctx}: unsupported chip `{}` (supported: {})",
            b.chip,
            CHIPS.join(", ")
        ))
    })?;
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
        return Err(Error::new(format!(
            "{ctx}: at least one transport (ble or usb-hid) is required"
        )));
    }
    if let Some(nfc) = &b.nfc {
        if b.chip != "ch32v307" {
            return Err(Error::new(format!(
                "{ctx}: nfc controller is currently supported on ch32v307 only"
            )));
        }
        if nfc.controller != "pn532" {
            return Err(Error::new(format!(
                "{ctx}: unsupported nfc controller `{}` (allowed: pn532)",
                nfc.controller
            )));
        }
        if nfc.bus != "uart" {
            return Err(Error::new(format!(
                "{ctx}: unsupported nfc bus `{}` (allowed: uart)",
                nfc.bus
            )));
        }
        if nfc.baud == 0 {
            return Err(Error::new(format!("{ctx}: nfc baud must be non-zero")));
        }
    }
    if b.flash.size_bytes == 0 {
        return Err(Error::new(format!("{ctx}: flash size must be non-zero")));
    }
    if b.storage.partition.is_empty() {
        return Err(Error::new(format!(
            "{ctx}: storage partition must not be empty"
        )));
    }
    if b.storage.credential_bytes == 0 {
        return Err(Error::new(format!(
            "{ctx}: storage credential-bytes must be non-zero"
        )));
    }
    if b.transports.ble && b.storage.bond_bytes == 0 {
        return Err(Error::new(format!(
            "{ctx}: BLE boards require a non-zero bond-bytes"
        )));
    }
    if !b.transports.ble && b.storage.bond_bytes != 0 {
        return Err(Error::new(format!(
            "{ctx}: USB-only boards must set bond-bytes 0"
        )));
    }

    // Board/console combinations supported by the current board crates.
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
        "esp32p4" => {
            if has_usb || has_uart {
                return Err(Error::new(format!(
                    "{ctx}: {chip_display} is a USB-only board; omit the console block"
                )));
            }
        }
        c if c.starts_with("esp32") => {
            if !has_usb || has_uart {
                return Err(Error::new(format!(
                    "{ctx}: {} console only supports usb-serial-jtag",
                    chip_display
                )));
            }
        }
        "ch32v203" | "ch32v208" | "ch32v307" | "stm32f411" | "rp2040" | "rp2350" | "nrf52840" => {
            if has_usb || has_uart {
                return Err(Error::new(format!(
                    "{ctx}: {chip_display} is a USB-only board; omit the console block"
                )));
            }
        }
        _ => unreachable!(),
    }

    // BLE boards use Just Works; USB-only boards have no SMP pairing.
    match (b.transports.ble, b.pairing.io.as_str()) {
        (true, "just-works") => {}
        (true, other) => {
            return Err(Error::new(format!(
                "{ctx}: {chip_display} firmware currently supports pairing io \"just-works\" only (got \"{other}\")"
            )));
        }
        (false, "none") => {}
        (false, other) => {
            return Err(Error::new(format!(
                "{ctx}: USB-only boards require pairing io \"none\" (got \"{other}\")"
            )));
        }
    }

    // Every pin must use the naming style of its chip family.
    if let Some(u) = &b.console_usb {
        validate_pin_style(&ctx, &b.chip, &u.dp, "console usb dp")?;
        validate_pin_style(&ctx, &b.chip, &u.dm, "console usb dm")?;
    }
    if let Some(u) = &b.console_uart0 {
        validate_pin_style(&ctx, &b.chip, &u.tx, "console uart0 tx")?;
        validate_pin_style(&ctx, &b.chip, &u.rx, "console uart0 rx")?;
    }
    for btn in &b.buttons {
        validate_pin_style(&ctx, &b.chip, &btn.pin, &format!("button {} pin", btn.name))?;
    }
    for led in &b.leds {
        validate_pin_style(&ctx, &b.chip, &led.pin, &format!("LED {} pin", led.name))?;
    }
    if let Some(kp) = &b.keypad_pins {
        for (i, p) in kp.rows.iter().enumerate() {
            validate_pin_style(&ctx, &b.chip, p, &format!("keypad row {i}"))?;
        }
        for (i, p) in kp.cols.iter().enumerate() {
            validate_pin_style(&ctx, &b.chip, p, &format!("keypad col {i}"))?;
        }
    }
    if let Some(d) = &b.i2c_display {
        validate_pin_style(&ctx, &b.chip, &d.scl, "display scl")?;
        validate_pin_style(&ctx, &b.chip, &d.sda, "display sda")?;
    }
    if let Some(p) = &b.entropy_noise {
        validate_pin_style(&ctx, &b.chip, p, "entropy noise")?;
    }
    if let Some(nfc) = &b.nfc {
        validate_pin_style(&ctx, &b.chip, &nfc.tx, "nfc tx")?;
        validate_pin_style(&ctx, &b.chip, &nfc.rx, "nfc rx")?;
    }

    // Button names must be unique and match what the board firmware expects.
    let mut button_names = BTreeMap::new();
    for btn in &b.buttons {
        if button_names.insert(btn.name.as_str(), ()).is_some() {
            return Err(Error::new(format!(
                "{ctx}: duplicate button `{}`",
                btn.name
            )));
        }
    }
    match b.chip.as_str() {
        "ch32v203" => {
            for name in ["confirm", "cancel"] {
                if b.button(name).is_none() {
                    return Err(Error::new(format!(
                        "{ctx}: CH32V203 firmware requires a \"{name}\" button"
                    )));
                }
            }
        }
        "ch32v208" | "ch32v307" | "stm32f411" | "rp2040" | "rp2350" | "nrf52840" | "esp32p4" => {
            if b.button("confirm").is_none() {
                return Err(Error::new(format!(
                    "{ctx}: {} firmware requires a \"confirm\" button",
                    chip_display
                )));
            }
        }
        _ => {
            if b.button("boot").is_none() {
                return Err(Error::new(format!(
                    "{ctx}: ESP32 firmware requires a boot button"
                )));
            }
        }
    }

    // LED rules: ESP32-C3 status pair, or one `status` LED on USB boards.
    if b.chip == "esp32c3" {
        if !b.leds.is_empty() {
            if b.leds.len() != 2 {
                return Err(Error::new(format!(
                    "{ctx}: ESP32-C3 status LED support requires exactly two LEDs (heartbeat + ble-status)"
                )));
            }
            let mut roles = BTreeMap::new();
            for led in &b.leds {
                let role = led.role.as_deref().ok_or_else(|| {
                    Error::new(format!("{ctx}: LED `{}` is missing `role`", led.name))
                })?;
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
            let uses_qio_pin = b
                .leds
                .iter()
                .any(|l| matches!(l.pin, Pin::Gpio(12) | Pin::Gpio(13)));
            if uses_qio_pin && b.flash.mode != "dio" {
                return Err(Error::new(format!(
                    "{ctx}: LEDs on GPIO12/13 require flash mode \"dio\" (got \"{}\")",
                    b.flash.mode
                )));
            }
        }
    } else if is_esp32_ble(&b.chip) {
        if !b.leds.is_empty() {
            return Err(Error::new(format!(
                "{ctx}: LEDs are currently supported on ESP32-C3 only"
            )));
        }
    } else {
        if b.leds.len() != 1 {
            return Err(Error::new(format!(
                "{ctx}: USB boards require exactly one status LED"
            )));
        }
        let led = &b.leds[0];
        if led.role.as_deref() != Some("status") {
            return Err(Error::new(format!(
                "{ctx}: LED `{}` must have role \"status\"",
                led.name
            )));
        }
    }

    // Peripheral blocks must agree with the profile booleans.
    match (&b.keypad_pins, b.peripherals.keypad) {
        (Some(kp), true) => {
            if b.chip != "ch32v203" {
                return Err(Error::new(format!(
                    "{ctx}: keypad pin wiring is currently supported on ch32v203 only"
                )));
            }
            if kp.rows.is_empty() || kp.cols.is_empty() {
                return Err(Error::new(format!(
                    "{ctx}: keypad rows and cols must be non-empty"
                )));
            }
        }
        (Some(_), false) => {
            return Err(Error::new(format!(
                "{ctx}: keypad pin wiring requires peripherals.keypad #true"
            )));
        }
        (None, true) => {
            return Err(Error::new(format!(
                "{ctx}: peripherals.keypad #true requires a keypad block"
            )));
        }
        (None, false) => {}
    }
    match (&b.i2c_display, b.peripherals.display.as_str()) {
        (Some(_), "none") => {
            return Err(Error::new(format!(
                "{ctx}: i2c-display requires a display other than \"none\""
            )));
        }
        (Some(_), _) => {
            if b.chip != "ch32v203" {
                return Err(Error::new(format!(
                    "{ctx}: i2c-display is currently supported on ch32v203 only"
                )));
            }
        }
        (None, "none") => {}
        (None, other) => {
            return Err(Error::new(format!(
                "{ctx}: display \"{other}\" requires an i2c-display block"
            )));
        }
    }
    match (&b.entropy_noise, b.chip.as_str()) {
        (Some(_), "ch32v203") => {}
        (Some(_), _) => {
            return Err(Error::new(format!(
                "{ctx}: entropy noise pin is currently supported on ch32v203 only"
            )));
        }
        (None, "ch32v203") => {
            return Err(Error::new(format!(
                "{ctx}: CH32V203 board requires an entropy block"
            )));
        }
        (None, _) => {}
    }

    // Pin conflicts: no pin may be used by two functions.
    let mut used: BTreeMap<Pin, String> = BTreeMap::new();
    let mut claim = |pin: &Pin, what: &str| -> Result<(), Error> {
        if let Some(prev) = used.insert(pin.clone(), what.to_string()) {
            return Err(Error::new(format!(
                "{ctx}: {} used by both {prev} and {what}",
                pin.label()
            )));
        }
        Ok(())
    };
    if let Some(u) = &b.console_usb {
        claim(&u.dp, "console usb dp")?;
        claim(&u.dm, "console usb dm")?;
    }
    if let Some(u) = &b.console_uart0 {
        claim(&u.tx, "console uart0 tx")?;
        claim(&u.rx, "console uart0 rx")?;
    }
    for btn in &b.buttons {
        claim(&btn.pin, &format!("button {}", btn.name))?;
    }
    for led in &b.leds {
        claim(&led.pin, &format!("LED {}", led.name))?;
    }
    if let Some(kp) = &b.keypad_pins {
        for (i, p) in kp.rows.iter().enumerate() {
            claim(p, &format!("keypad row {i}"))?;
        }
        for (i, p) in kp.cols.iter().enumerate() {
            claim(p, &format!("keypad col {i}"))?;
        }
    }
    if let Some(d) = &b.i2c_display {
        claim(&d.scl, "display scl")?;
        claim(&d.sda, "display sda")?;
    }
    if let Some(p) = &b.entropy_noise {
        claim(p, "entropy noise")?;
    }
    if let Some(nfc) = &b.nfc {
        claim(&nfc.tx, "nfc tx")?;
        claim(&nfc.rx, "nfc rx")?;
    }
    Ok(())
}

pub fn parse_profile(src: &str) -> Result<BoardConfig, Error> {
    let nodes = kdl_tree::parse(src)?;
    let mut version = None;
    let mut board = None;
    for node in &nodes {
        if !node.props.is_empty() {
            return Err(Error::new(format!(
                "top-level `{}` does not take properties",
                node.name
            )));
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
                    return Err(Error::new(
                        "board: only one board per KDL file is supported",
                    ));
                }
                board = Some(parse_board_node(node)?);
            }
            other => {
                return Err(Error::new(format!(
                    "unknown top-level node `{other}` (expected schema-version, board)"
                )));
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
    let is_esp32 = is_esp32_ble(&b.chip);

    let mut out = String::new();
    out.push_str("// @generated by librekey-board-config from boards/");
    out.push_str(
        b.source
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("<profile>"),
    );
    out.push_str("; do not edit.\n\n");
    out.push_str(&format!(
        "pub const BOARD_ID: &str = {};\n",
        rust_str(&b.id)
    ));
    out.push_str(&format!(
        "pub const BOARD_NAME: &str = {};\n",
        rust_str(&b.name)
    ));
    out.push_str(&format!(
        "pub const CHIP_NAME: &str = {};\n",
        rust_str(chip_display)
    ));
    out.push_str(&format!(
        "pub const FLASH_BYTES: usize = {};\n",
        b.flash.size_bytes
    ));
    out.push_str(&format!(
        "pub const BOARD_FLASH_MODE: &str = {};\n",
        rust_str(&b.flash.mode)
    ));
    out.push_str(&format!(
        "pub const BOARD_PAIRING_IO: &str = {};\n",
        rust_str(&b.pairing.io)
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
        "pub const BOARD_STORAGE_BOND_BYTES: usize = {};\n",
        b.storage.bond_bytes
    ));
    out.push_str(&format!(
        "pub const BOARD_HAS_NFC: bool = {};\n",
        b.nfc.is_some()
    ));
    if let Some(nfc) = &b.nfc {
        out.push_str(&format!(
            "pub const BOARD_NFC_CONTROLLER: &str = {};\n",
            rust_str(&nfc.controller)
        ));
        out.push_str(&format!("pub const BOARD_NFC_BAUD: u32 = {};\n", nfc.baud));
    }

    if is_esp32 {
        let boot = b.button("boot").ok_or_else(|| {
            Error::new(format!(
                "board `{}`: ESP32 firmware requires a boot button",
                b.id
            ))
        })?;
        let boot_pin = boot.pin.as_gpio().ok_or_else(|| {
            Error::new(format!("board `{}`: boot pin must be a GPIO number", b.id))
        })?;
        let heartbeat = b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("heartbeat"));
        let ble_status = b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("ble-status"));
        let banner = format!(
            "\r\nLibreKey {chip_display} ready. Press BOOT (GPIO{boot_pin}) to open the 60 s BLE discovery window.\r\n"
        );
        out.push_str(&format!("pub const BOARD_BOOT_PIN: u8 = {boot_pin};\n"));
        out.push_str(&format!(
            "pub const BOARD_BOOT_ACTIVE_LOW: bool = {};\n",
            boot.active_low
        ));
        out.push_str(&format!(
            "pub const BOOT_GPIO_NAME: &str = \"GPIO{boot_pin}\";\n"
        ));
        out.push_str(&format!(
            "pub const BOARD_LED_COUNT: usize = {};\n",
            b.leds.len()
        ));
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
            b.console_uart0
                .as_ref()
                .map(|u| format!("Some({})", u.tx.field_string()))
                .unwrap_or_else(|| "None".to_string())
        ));
        out.push_str(&format!(
            "pub const BOARD_UART0_RX: Option<u8> = {};\n",
            b.console_uart0
                .as_ref()
                .map(|u| format!("Some({})", u.rx.field_string()))
                .unwrap_or_else(|| "None".to_string())
        ));
        out.push_str(&format!(
            "pub const BOARD_UART0_BAUD: u32 = {};\n",
            b.console_uart0.as_ref().map(|u| u.baud).unwrap_or(0)
        ));
        out.push_str(&format!(
            "pub const READY_BANNER: &[u8] = {};\n",
            rust_bytes(&banner)
        ));
        out.push_str(&format!(
            "pub const BOARD_LED_HEARTBEAT_PIN: Option<u8> = {};\n",
            heartbeat
                .map(|l| format!("Some({})", l.pin.field_string()))
                .unwrap_or_else(|| "None".to_string())
        ));
        out.push_str(&format!(
            "pub const BOARD_LED_BLE_STATUS_PIN: Option<u8> = {};\n\n",
            ble_status
                .map(|l| format!("Some({})", l.pin.field_string()))
                .unwrap_or_else(|| "None".to_string())
        ));

        emit_board_info(&mut out, b, chip_display)?;

        // Pin-wiring macros, expanded inside `Esp32DevkitBoard::new` where
        // `Console` and `StatusLeds` are in scope and `peripherals` is partially
        // moved field by field.
        out.push_str(
            "#[allow(unused_macros)]\nmacro_rules! board_boot_pin {\n    ($p:expr) => { $p.GPIO",
        );
        out.push_str(&boot_pin.to_string());
        out.push_str(" };\n}\n\n");

        let usb = b.console_usb.as_ref();
        let uart = b.console_uart0.as_ref();
        out.push_str(
            "#[allow(unused_macros)]\nmacro_rules! board_console {\n    ($p:expr) => {{\n",
        );
        if b.chip == "esp32c3" {
            let (usb, uart) = (usb.unwrap(), uart.unwrap());
            out.push_str(&format!(
                "        Console::new($p.USB_DEVICE, $p.{}, $p.{}, $p.UART0, $p.{}, $p.{})?\n",
                usb.dp.peripheral(),
                usb.dm.peripheral(),
                uart.tx.peripheral(),
                uart.rx.peripheral()
            ));
        } else if b.chip == "esp32c2" {
            let uart = uart.unwrap();
            out.push_str(&format!(
                "        Console::new($p.UART0, $p.{}, $p.{})?\n",
                uart.tx.peripheral(),
                uart.rx.peripheral()
            ));
        } else {
            let usb = usb.unwrap();
            out.push_str(&format!(
                "        Console::new($p.USB_DEVICE, $p.{}, $p.{})?\n",
                usb.dp.peripheral(),
                usb.dm.peripheral()
            ));
        }
        out.push_str("    }};\n}\n\n");

        out.push_str("#[allow(unused_macros)]\nmacro_rules! board_leds {\n    ($p:expr) => {\n");
        if let (Some(hb), Some(bs)) = (heartbeat, ble_status) {
            out.push_str(&format!(
                "        StatusLeds::new($p.{}, $p.{}, {}, {})\n",
                hb.pin.peripheral(),
                bs.pin.peripheral(),
                hb.active_high,
                bs.active_high
            ));
        } else {
            out.push_str("        StatusLeds::none()\n");
        }
        out.push_str("    };\n}\n");
    } else {
        // USB boards (CH32V203 / STM32F411 / RP2040): generated constants and
        // exported pin-wiring macros consumed by the firmware main.
        let confirm = b.button("confirm").ok_or_else(|| {
            Error::new(format!(
                "board `{}`: USB firmware requires a \"confirm\" button",
                b.id
            ))
        })?;
        let led = b.status_led().ok_or_else(|| {
            Error::new(format!(
                "board `{}`: USB firmware requires a status LED",
                b.id
            ))
        })?;
        out.push_str(&format!(
            "pub const BOARD_CONFIRM_ACTIVE_LOW: bool = {};\n",
            confirm.active_low
        ));
        out.push_str(&format!(
            "pub const BOARD_LED_ACTIVE_HIGH: bool = {};\n",
            led.active_high
        ));
        if let Some(cancel) = b.button("cancel") {
            out.push_str(&format!(
                "pub const BOARD_CANCEL_ACTIVE_LOW: bool = {};\n",
                cancel.active_low
            ));
        }
        if let Some(kp) = &b.keypad_pins {
            out.push_str(&format!(
                "pub const BOARD_KEYPAD_ROWS: usize = {};\n",
                kp.rows.len()
            ));
            out.push_str(&format!(
                "pub const BOARD_KEYPAD_COLS: usize = {};\n",
                kp.cols.len()
            ));
        }
        out.push('\n');
        emit_board_info(&mut out, b, chip_display)?;
        out.push('\n');

        out.push_str(if b.chip == "nrf52840" {
            "#[macro_export]\nmacro_rules! board_flash_pin {\n    ($p:expr) => { $p.NVMC };\n}\n\n"
        } else {
            "#[macro_export]\nmacro_rules! board_flash_pin {\n    ($p:expr) => { $p.FLASH };\n}\n\n"
        });
        out.push_str(&format!(
            "#[macro_export]\nmacro_rules! board_confirm_pin {{\n    ($p:expr) => {{ $p.{} }};\n}}\n\n",
            confirm.pin.peripheral()
        ));
        if let Some(cancel) = b.button("cancel") {
            out.push_str(&format!(
                "#[macro_export]\nmacro_rules! board_cancel_pin {{\n    ($p:expr) => {{ $p.{} }};\n}}\n\n",
                cancel.pin.peripheral()
            ));
        }
        out.push_str(&format!(
            "#[macro_export]\nmacro_rules! board_led_pin {{\n    ($p:expr) => {{ $p.{} }};\n}}\n\n",
            led.pin.peripheral()
        ));
        if let Some(nfc) = &b.nfc {
            out.push_str(&format!(
                "#[macro_export]\nmacro_rules! board_nfc_tx_pin {{\n    ($p:expr) => {{ $p.{} }};\n}}\n\n",
                nfc.tx.peripheral()
            ));
            out.push_str(&format!(
                "#[macro_export]\nmacro_rules! board_nfc_rx_pin {{\n    ($p:expr) => {{ $p.{} }};\n}}\n\n",
                nfc.rx.peripheral()
            ));
        }
        if b.chip == "ch32v203" {
            let noise = b.entropy_noise.as_ref().ok_or_else(|| {
                Error::new(format!(
                    "board `{}`: CH32V203 board requires an entropy block",
                    b.id
                ))
            })?;
            let kp = b.keypad_pins.as_ref().ok_or_else(|| {
                Error::new(format!(
                    "board `{}`: CH32V203 board requires a keypad block",
                    b.id
                ))
            })?;
            let disp = b.i2c_display.as_ref().ok_or_else(|| {
                Error::new(format!(
                    "board `{}`: CH32V203 board requires an i2c-display block",
                    b.id
                ))
            })?;
            let bus = disp.bus.to_ascii_uppercase();
            out.push_str("#[macro_export]\nmacro_rules! board_adc_pin {\n    ($p:expr) => { $p.ADC1 };\n}\n\n");
            out.push_str(&format!(
                "#[macro_export]\nmacro_rules! board_noise_pin {{\n    ($p:expr) => {{ $p.{} }};\n}}\n\n",
                noise.peripheral()
            ));
            let pins = kp
                .rows
                .iter()
                .chain(kp.cols.iter())
                .map(|p| format!("$p.{}", p.peripheral()))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!(
                "#[macro_export]\nmacro_rules! board_keypad_pins {{\n    ($p:expr) => {{ ({pins}) }};\n}}\n\n"
            ));
            out.push_str(&format!(
                "#[macro_export]\nmacro_rules! board_oled_pins {{\n    ($p:expr) => {{ ($p.{bus}, $p.{}, $p.{}) }};\n}}\n",
                disp.scl.peripheral(),
                disp.sda.peripheral()
            ));
        }
    }
    Ok(out)
}

/// Emit the `BOARD_INFO` constant derived from the profile.
fn emit_board_info(out: &mut String, b: &BoardConfig, chip_display: &str) -> Result<(), Error> {
    out.push_str("pub const BOARD_INFO: BoardInfo = BoardInfo {\n");
    out.push_str("    name: BOARD_NAME,\n");
    out.push_str(&format!(
        "    chip: ChipInfo {{ name: CHIP_NAME, hardware_rng: {}, flash_bytes: FLASH_BYTES }},\n",
        chip_has_hardware_rng(&b.chip)
    ));
    out.push_str(&format!(
        "    transports: Transports {{ usb_hid: {}, ble: {}, nfc: {} }},\n",
        b.transports.usb_hid,
        b.transports.ble,
        b.nfc.is_some()
    ));
    out.push_str(&format!(
        "    peripherals: PeripheralsInfo {{ display: {}, keypad: {}, buttons: {}, led: {}, fingerprint: {}, console: {} }},\n",
        match b.peripherals.display.as_str() {
            "none" => "DisplayKind::None",
            "mono128x64" => "DisplayKind::Mono128x64",
            other => return Err(Error::new(format!("unsupported display `{other}`"))),
        },
        b.peripherals.keypad,
        !b.buttons.is_empty(),
        !b.leds.is_empty(),
        b.peripherals.fingerprint,
        b.has_console(),
    ));
    out.push_str(&format!(
        "    storage: StorageInfo {{ kind: StorageKind::InternalFlash, capacity: {} }},\n",
        b.storage.credential_bytes
    ));
    out.push_str("};\n");
    let _ = chip_display;
    Ok(())
}

/// Query a single field for scripts/host tools (`field <profile> <name>`).
pub fn field_value(b: &BoardConfig, field: &str) -> Result<String, Error> {
    // `button.<name>.pin|active` and `led.<role>.pin` are resolved by name.
    if let Some(rest) = field.strip_prefix("button.")
        && let Some((name, attr)) = rest.rsplit_once('.')
    {
        let btn = b
            .button(name)
            .ok_or_else(|| Error::new(format!("unknown field `{field}`")))?;
        return Ok(match attr {
            "pin" => btn.pin.field_string(),
            "active" => if btn.active_low { "low" } else { "high" }.to_string(),
            _ => return Err(Error::new(format!("unknown field `{field}`"))),
        });
    }
    if let Some(rest) = field.strip_prefix("led.")
        && let Some(role) = rest.strip_suffix(".pin")
    {
        return Ok(b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some(role) || l.name == role)
            .map(|l| l.pin.field_string())
            .unwrap_or_default());
    }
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
        "console.usb.dp" => b
            .console_usb
            .as_ref()
            .map(|u| u.dp.field_string())
            .unwrap_or_default(),
        "console.usb.dm" => b
            .console_usb
            .as_ref()
            .map(|u| u.dm.field_string())
            .unwrap_or_default(),
        "console.uart0.tx" => b
            .console_uart0
            .as_ref()
            .map(|u| u.tx.field_string())
            .unwrap_or_default(),
        "console.uart0.rx" => b
            .console_uart0
            .as_ref()
            .map(|u| u.rx.field_string())
            .unwrap_or_default(),
        "console.uart0.baud" => b
            .console_uart0
            .as_ref()
            .map(|u| u.baud.to_string())
            .unwrap_or_else(|| "0".to_string()),
        "leds.count" => b.leds.len().to_string(),
        "led.heartbeat.pin" => b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("heartbeat"))
            .map(|l| l.pin.field_string())
            .unwrap_or_default(),
        "led.ble-status.pin" => b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("ble-status"))
            .map(|l| l.pin.field_string())
            .unwrap_or_default(),
        "led.status.pin" => b
            .leds
            .iter()
            .find(|l| l.role.as_deref() == Some("status"))
            .map(|l| l.pin.field_string())
            .unwrap_or_default(),
        "storage.partition" => b.storage.partition.clone(),
        "storage.credential-bytes" => b.storage.credential_bytes.to_string(),
        "storage.bond-bytes" => b.storage.bond_bytes.to_string(),
        "pairing.io" => b.pairing.io.clone(),
        "transports.ble" => b.transports.ble.to_string(),
        "transports.usb-hid" => b.transports.usb_hid.to_string(),
        "transports.nfc" => b.nfc.is_some().to_string(),
        "nfc.controller" => b
            .nfc
            .as_ref()
            .map(|n| n.controller.clone())
            .unwrap_or_default(),
        "nfc.bus" => b.nfc.as_ref().map(|n| n.bus.clone()).unwrap_or_default(),
        "nfc.tx" => b
            .nfc
            .as_ref()
            .map(|n| n.tx.field_string())
            .unwrap_or_default(),
        "nfc.rx" => b
            .nfc
            .as_ref()
            .map(|n| n.rx.field_string())
            .unwrap_or_default(),
        "nfc.baud" => b
            .nfc
            .as_ref()
            .map(|n| n.baud.to_string())
            .unwrap_or_else(|| "0".to_string()),
        other => return Err(Error::new(format!("unknown field `{other}`"))),
    };
    Ok(v)
}

// ---------------------------------------------------------------------------
// Shared build-script driver (used by every `boards/*/build.rs`)
// ---------------------------------------------------------------------------

fn build_env_feature_enabled(feature: &str) -> bool {
    let key = format!(
        "CARGO_FEATURE_{}",
        feature.to_ascii_uppercase().replace(['-', '.'], "_")
    );
    std::env::var_os(key).is_some()
}

fn announce_board_reruns(all: &[BoardConfig], boards_dir: &Path) {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={}", boards_dir.display());
    for b in all {
        println!("cargo:rerun-if-changed={}", b.source.display());
        println!(
            "cargo:rerun-if-env-changed=CARGO_FEATURE_{}",
            b.feature().to_ascii_uppercase().replace(['-', '.'], "_")
        );
    }
}

fn enabled_board_features(all: &[BoardConfig]) -> Vec<String> {
    let enabled: Vec<String> = all
        .iter()
        .map(|b| b.feature())
        .filter(|f| build_env_feature_enabled(f))
        .collect();
    if enabled.len() > 1 {
        panic!(
            "enable at most one board-* feature, found: {}",
            enabled.join(", ")
        );
    }
    enabled
}

fn emit_board_config(boards_dir: &Path, chip: &str, enabled: &[String]) -> String {
    let config = select_profile(boards_dir, chip, enabled)
        .unwrap_or_else(|e| panic!("cannot select board profile for `{chip}`: {e}"));
    let code = generate_rust(&config).unwrap_or_else(|e| panic!("cannot generate board code: {e}"));
    let out_dir = PathBuf::from(
        std::env::var("OUT_DIR").expect("OUT_DIR must be set by cargo for build scripts"),
    );
    std::fs::write(out_dir.join("board_gen.rs"), code).expect("write board_gen.rs");
    println!("cargo:rustc-env=LIBREKEY_BOARD_ID={}", config.id);
    // Fallback sanity check: default profile exists for every supported chip.
    let _ = default_board_id(chip);
    config.id
}

/// `build.rs` body for a crate that targets one fixed chip (CH32V203, STM32F411,
/// RP2040, RP2350, ESP32-P4). A `board-*` Cargo feature may narrow the KDL
/// profile; it must belong to `chip`.
pub fn build_script_for_chip(chip: &str) {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let boards_dir = manifest_dir.join("../../boards");
    let all = load_all(&boards_dir).unwrap_or_else(|e| panic!("invalid KDL board profiles: {e}"));
    announce_board_reruns(&all, &boards_dir);
    let enabled = enabled_board_features(&all);
    if let Some(feature) = enabled.first() {
        let profile = all
            .iter()
            .find(|b| &b.feature() == feature)
            .expect("enabled board feature came from boards/*.kdl");
        if profile.chip != chip {
            panic!(
                "board feature `{feature}` is for chip `{}`, but this crate targets `{chip}`",
                profile.chip
            );
        }
    }
    emit_board_config(&boards_dir, chip, &enabled);
}

/// `build.rs` body for a multi-chip board crate: exactly one of
/// `chip_features` selects the MCU, and at most one `board-*` feature selects
/// the KDL profile for that chip (default profile when none is enabled).
pub fn build_script_for_chip_features(chip_features: &[&str]) {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let boards_dir = manifest_dir.join("../../boards");
    let all = load_all(&boards_dir).unwrap_or_else(|e| panic!("invalid KDL board profiles: {e}"));
    announce_board_reruns(&all, &boards_dir);
    for chip in chip_features {
        println!(
            "cargo:rerun-if-env-changed=CARGO_FEATURE_{}",
            chip.to_ascii_uppercase()
        );
    }
    let selected_chips: Vec<&str> = chip_features
        .iter()
        .copied()
        .filter(|chip| build_env_feature_enabled(chip))
        .collect();
    if selected_chips.len() != 1 {
        panic!(
            "enable exactly one chip feature ({}), found: [{}]",
            chip_features.join("/"),
            selected_chips.join(", ")
        );
    }
    let chip = selected_chips[0];
    let enabled = enabled_board_features(&all);
    if let Some(feature) = enabled.first() {
        let profile = all
            .iter()
            .find(|b| &b.feature() == feature)
            .expect("enabled board feature came from boards/*.kdl");
        if profile.chip != chip {
            panic!(
                "board feature `{feature}` is for chip `{}`, but chip feature `{chip}` is selected",
                profile.chip
            );
        }
    }
    emit_board_config(&boards_dir, chip, &enabled);
}

#[cfg(test)]
mod tests;
