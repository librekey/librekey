use super::*;

#[test]
fn board_info_describes_ch32v203_reference_board() {
    assert_eq!(BOARD_INFO.chip.name, "CH32V203");
    assert!(!BOARD_INFO.chip.hardware_rng);
    assert!(BOARD_INFO.chip.flash_bytes >= 127680);
    assert!(BOARD_INFO.transports.usb_hid);
    assert!(!BOARD_INFO.transports.ble);
    assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::Mono128x64);
    assert!(BOARD_INFO.peripherals.keypad);
    assert!(BOARD_INFO.peripherals.buttons);
    assert!(BOARD_INFO.peripherals.led);
    assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
    assert_eq!(BOARD_INFO.storage.capacity, 7680);
}
