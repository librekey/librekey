use super::*;

#[test]
fn board_info_describes_ch32v208_devkit() {
    assert_eq!(BOARD_INFO.chip.name, "CH32V208");
    assert!(!BOARD_INFO.chip.hardware_rng);
    assert_eq!(BOARD_INFO.chip.flash_bytes, 128 * 1024);
    assert!(BOARD_INFO.transports.usb_hid);
    assert!(!BOARD_INFO.transports.ble);
    assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::None);
    assert!(!BOARD_INFO.peripherals.keypad);
    assert!(BOARD_INFO.peripherals.buttons);
    assert!(BOARD_INFO.peripherals.led);
    assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
    assert_eq!(BOARD_INFO.storage.capacity, 7680);
}
