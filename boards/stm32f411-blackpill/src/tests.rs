use super::*;

#[test]
fn board_info_describes_stm32f411_blackpill() {
    assert_eq!(BOARD_INFO.chip.name, "STM32F411");
    assert!(!BOARD_INFO.chip.hardware_rng);
    assert_eq!(BOARD_INFO.chip.flash_bytes, 512 * 1024);
    assert!(BOARD_INFO.transports.usb_hid);
    assert!(!BOARD_INFO.transports.ble);
    assert_eq!(BOARD_INFO.peripherals.display, DisplayKind::None);
    assert!(!BOARD_INFO.peripherals.keypad);
    assert!(BOARD_INFO.peripherals.buttons);
    assert!(BOARD_INFO.peripherals.led);
    assert_eq!(BOARD_INFO.storage.kind, StorageKind::InternalFlash);
    assert_eq!(BOARD_INFO.storage.capacity, 12 * 1024);
}
