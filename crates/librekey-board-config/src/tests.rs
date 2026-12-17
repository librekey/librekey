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
    assert!(code.contains(
        "Console::new($p.USB_DEVICE, $p.GPIO19, $p.GPIO18, $p.UART0, $p.GPIO21, $p.GPIO20)?"
    ));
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
    let s3 = select_profile(&dir, "esp32s3", &[]).unwrap();
    assert_eq!(s3.id, "esp32s3-devkit");
    assert_eq!(s3.target, "xtensa-esp32s3-none-elf");
    assert!(s3.transports.ble && !s3.transports.usb_hid);
    assert_eq!(field_value(&s3, "console.usb.dp").unwrap(), "20");
    assert_eq!(field_value(&s3, "console.usb.dm").unwrap(), "19");
    assert_eq!(field_value(&s3, "button.boot.pin").unwrap(), "0");
}

const CH32_SAMPLE: &str = r#"
schema-version 1

board "ch32v203-ref" {
name "LibreKey CH32V203 reference board"
chip "ch32v203"
target "riscv32imc-unknown-none-elf"
flash {
    size "128kb"
}
transports {
    usb-hid
}
button "confirm" {
    pin "PA0"
    active "high"
}
button "cancel" {
    pin "PA2"
    active "high"
}
led "status" {
    pin "PC13"
    active "low"
    role "status"
}
keypad {
    rows "PC0" "PC1" "PC2" "PC3"
    cols "PC4" "PC5" "PC6"
}
i2c-display {
    bus "i2c1"
    scl "PB8"
    sda "PB9"
}
entropy {
    noise "PA1"
}
peripherals {
    display "mono128x64"
    keypad #true
    fingerprint #false
}
storage {
    partition "internal"
    credential-bytes 7680
    bond-bytes 0
}
pairing {
    io "none"
}
}
"#;

#[test]
fn generates_ch32_board_macros() {
    let b = parse_profile(CH32_SAMPLE).unwrap();
    assert_eq!(b.buttons.len(), 2);
    assert_eq!(b.button("confirm").unwrap().pin.field_string(), "PA0");
    let code = generate_rust(&b).unwrap();
    assert!(code.contains("macro_rules! board_confirm_pin {\n    ($p:expr) => { $p.PA0 };"));
    assert!(code.contains("macro_rules! board_cancel_pin {\n    ($p:expr) => { $p.PA2 };"));
    assert!(code.contains("macro_rules! board_led_pin {\n    ($p:expr) => { $p.PC13 };"));
    assert!(code.contains(
        "macro_rules! board_keypad_pins {\n    ($p:expr) => { ($p.PC0, $p.PC1, $p.PC2, $p.PC3, $p.PC4, $p.PC5, $p.PC6) };"
    ));
    assert!(code.contains(
        "macro_rules! board_oled_pins {\n    ($p:expr) => { ($p.I2C1, $p.PB8, $p.PB9) };"
    ));
    assert!(code.contains("macro_rules! board_noise_pin {\n    ($p:expr) => { $p.PA1 };"));
    assert!(code.contains("macro_rules! board_adc_pin {\n    ($p:expr) => { $p.ADC1 };"));
    assert!(code.contains("hardware_rng: false"));
    assert!(code.contains("DisplayKind::Mono128x64"));
    assert!(code.contains("capacity: 7680"));
    assert_eq!(field_value(&b, "button.confirm.pin").unwrap(), "PA0");
    assert_eq!(field_value(&b, "button.cancel.active").unwrap(), "high");
    assert_eq!(field_value(&b, "led.status.pin").unwrap(), "PC13");
    assert!(field_value(&b, "button.missing.pin").is_err());
}

#[test]
fn rejects_pin_style_and_console_on_usb_board() {
    let bad = CH32_SAMPLE.replace("pin \"PA0\"", "pin \"GPIO0\"");
    let err = parse_profile(&bad).unwrap_err().to_string();
    assert!(
        err.contains("confirm pin") && err.contains("port pin"),
        "{err}"
    );

    let with_console = CH32_SAMPLE.replace(
        "transports {\n    usb-hid\n}",
        "transports {\n    usb-hid\n}\nconsole {\n    usb-serial-jtag {\n        dp \"PA11\"\n        dm \"PA12\"\n    }\n}",
    );
    let err = parse_profile(&with_console).unwrap_err().to_string();
    assert!(err.contains("console"), "{err}");
}

#[test]
fn usb_board_default_selection() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../boards");
    assert_eq!(
        select_profile(&dir, "ch32v203", &[]).unwrap().id,
        "ch32v203-ref"
    );
    assert_eq!(
        select_profile(&dir, "stm32f411", &[]).unwrap().id,
        "stm32f411-blackpill"
    );
    assert_eq!(
        select_profile(&dir, "rp2040", &[]).unwrap().id,
        "rp2040-pico"
    );
    assert_eq!(
        select_profile(&dir, "rp2350", &[]).unwrap().id,
        "rp2350-pico"
    );
    let p4 = select_profile(&dir, "esp32p4", &[]).unwrap();
    assert_eq!(p4.id, "esp32p4-devkit");
    assert!(p4.transports.usb_hid && !p4.transports.ble);
    let code = generate_rust(&p4).unwrap();
    assert!(code.contains("macro_rules! board_confirm_pin {\n    ($p:expr) => { $p.GPIO35 };"));
    assert!(code.contains("macro_rules! board_led_pin {\n    ($p:expr) => { $p.GPIO2 };"));
}

const PN532_SAMPLE: &str = r#"
schema-version 1

board "ch32v307-pn532" {
name "LibreKey CH32V307 + PN532 NFC"
chip "ch32v307"
target "riscv32imafc-unknown-none-elf"
flash {
    size "480kb"
}
transports {
    usb-hid
}
nfc {
    controller "pn532"
    bus "uart"
    tx "PB10"
    rx "PB11"
    baud 115200
}
button "confirm" {
    pin "PA0"
    active "high"
}
led "status" {
    pin "PE11"
    active "low"
    role "status"
}
peripherals {
    display "none"
    keypad #false
    fingerprint #false
}
storage {
    partition "internal"
    credential-bytes 20480
    bond-bytes 0
}
pairing {
    io "none"
}
}
"#;

#[test]
fn parses_and_generates_nfc_extension_board() {
    let b = parse_profile(PN532_SAMPLE).unwrap();
    let nfc = b.nfc.as_ref().expect("nfc block parsed");
    assert_eq!(nfc.controller, "pn532");
    assert_eq!(nfc.bus, "uart");
    assert_eq!(nfc.tx.field_string(), "PB10");
    assert_eq!(nfc.rx.field_string(), "PB11");
    assert_eq!(nfc.baud, 115200);
    let code = generate_rust(&b).unwrap();
    assert!(code.contains("pub const BOARD_HAS_NFC: bool = true;"));
    assert!(code.contains("pub const BOARD_NFC_CONTROLLER: &str = \"pn532\";"));
    assert!(code.contains("pub const BOARD_NFC_BAUD: u32 = 115200;"));
    assert!(code.contains("macro_rules! board_nfc_tx_pin {\n    ($p:expr) => { $p.PB10 };"));
    assert!(code.contains("macro_rules! board_nfc_rx_pin {\n    ($p:expr) => { $p.PB11 };"));
    assert!(code.contains("usb_hid: true, ble: false, nfc: true"));
    assert_eq!(field_value(&b, "transports.nfc").unwrap(), "true");
    assert_eq!(field_value(&b, "nfc.tx").unwrap(), "PB10");
    assert_eq!(field_value(&b, "nfc.rx").unwrap(), "PB11");
    assert_eq!(field_value(&b, "nfc.baud").unwrap(), "115200");
}

#[test]
fn rejects_bad_nfc_blocks() {
    let bad = PN532_SAMPLE.replace("controller \"pn532\"", "controller \"rc522\"");
    let err = parse_profile(&bad).unwrap_err().to_string();
    assert!(err.contains("unsupported nfc controller"), "{err}");

    let bad = PN532_SAMPLE.replace("bus \"uart\"", "bus \"spi\"");
    let err = parse_profile(&bad).unwrap_err().to_string();
    assert!(err.contains("unsupported nfc bus"), "{err}");

    // Pin conflict with the confirm button is caught by validate_board.
    let bad = PN532_SAMPLE.replace("tx \"PB10\"", "tx \"PA0\"");
    let err = parse_profile(&bad).unwrap_err().to_string();
    assert!(err.contains("PA0") && err.contains("both"), "{err}");

    let bad = PN532_SAMPLE.replace("baud 115200", "baud 0");
    let err = parse_profile(&bad).unwrap_err().to_string();
    assert!(err.contains("baud"), "{err}");
}
