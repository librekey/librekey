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
