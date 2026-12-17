use super::*;

#[test]
fn board_info_describes_esp32_devkit() {
    assert_eq!(BOARD_INFO.chip.name, CHIP_NAME);
    assert!(BOARD_INFO.chip.hardware_rng);
    assert!(!BOARD_INFO.transports.usb_hid);
    assert!(BOARD_INFO.transports.ble);
    assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::None);
    assert!(!BOARD_INFO.peripherals.keypad);
    assert!(BOARD_INFO.peripherals.buttons);
    assert_eq!(BOARD_INFO.peripherals.led, BOARD_LED_COUNT > 0);
    assert!(BOARD_INFO.peripherals.console);
    assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
    assert_eq!(BOARD_INFO.storage.capacity, 12 * 1024);
    assert_eq!(BOARD_INFO.chip.flash_bytes, FLASH_BYTES);
    assert_eq!(
        BOARD_STORAGE_CREDENTIAL_BYTES,
        librekey_esp32::store::STORE_BYTES
    );
    assert_eq!(BOARD_STORAGE_BOND_BYTES, librekey_esp32::store::SECTOR_SIZE);
    assert_eq!(BOARD_PAIRING_IO, "just-works");
    assert_eq!(BOARD_STORAGE_PARTITION, "storage");
}

#[test]
fn c3_default_profile_is_luatos() {
    #[cfg(all(feature = "esp32c3", not(feature = "board-esp32c3-devkit")))]
    {
        assert_eq!(BOARD_ID, "luatos-core-esp32c3");
        assert_eq!(BOARD_FLASH_MODE, "dio");
        assert_eq!(BOARD_LED_COUNT, 2);
        assert_eq!(BOARD_BOOT_PIN, 9);
        assert_eq!(BOARD_UART0_TX, Some(21));
        assert_eq!(BOARD_UART0_RX, Some(20));
        assert!(BOARD_HAS_USB_CONSOLE && BOARD_HAS_UART0_CONSOLE);
    }
    #[cfg(all(feature = "esp32c3", feature = "board-esp32c3-devkit"))]
    {
        assert_eq!(BOARD_ID, "esp32c3-devkit");
        assert_eq!(BOARD_FLASH_MODE, "default");
        assert_eq!(BOARD_LED_COUNT, 0);
    }
    #[cfg(feature = "esp32c6")]
    {
        assert_eq!(BOARD_ID, "esp32c6-devkit");
        assert_eq!(BOARD_FLASH_MODE, "default");
        assert_eq!(BOARD_LED_COUNT, 0);
        assert_eq!(FLASH_BYTES, 8 * 1024 * 1024);
    }
}

#[test]
fn passkey_entry_accepts_six_digits_with_backspace() {
    let mut entry = PasskeyEntry::new(0);
    for b in b"12" {
        assert_eq!(entry.push_byte(*b, 10), PasskeyInput::Digit(*b));
    }
    assert_eq!(entry.push_byte(0x7f, 11), PasskeyInput::Backspace);
    for b in b"3456" {
        assert_eq!(entry.push_byte(*b, 12), PasskeyInput::Digit(*b));
    }
    assert_eq!(entry.push_byte(b'7', 13), PasskeyInput::Digit(b'7'));
    assert_eq!(entry.push_byte(b'8', 14), PasskeyInput::Ignore);
    assert_eq!(entry.push_byte(b'\r', 15), PasskeyInput::Complete(134567));
}

#[test]
fn passkey_entry_incomplete_enter_resets_and_timeout_cancels() {
    let mut entry = PasskeyEntry::new(1_000);
    assert_eq!(entry.push_byte(b'1', 1_000), PasskeyInput::Digit(b'1'));
    assert_eq!(entry.push_byte(b'\r', 1_001), PasskeyInput::Incomplete);
    assert_eq!(entry.push_byte(b'2', 1_002), PasskeyInput::Digit(b'2'));
    assert_eq!(
        entry.push_byte(b'3', 1_000 + PASSKEY_TIMEOUT_MS),
        PasskeyInput::Expired
    );
    assert!(entry.is_expired(1_000 + PASSKEY_TIMEOUT_MS));
}
