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
}
