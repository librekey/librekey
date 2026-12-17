use super::*;

#[test]
fn board_info_describes_ch32v307_pn532() {
    assert_eq!(core::hint::black_box(BOARD_INFO.chip.name), "CH32V307");
    assert!(core::hint::black_box(BOARD_INFO.chip.hardware_rng));
    assert_eq!(
        core::hint::black_box(BOARD_INFO.chip.flash_bytes),
        480 * 1024
    );
    assert!(core::hint::black_box(BOARD_INFO.transports.usb_hid));
    assert!(!core::hint::black_box(BOARD_INFO.transports.ble));
    assert!(core::hint::black_box(BOARD_INFO.transports.nfc));
    assert_eq!(
        core::hint::black_box(BOARD_INFO.peripherals.display),
        DisplayKind::None
    );
    assert!(!core::hint::black_box(BOARD_INFO.peripherals.keypad));
    assert!(core::hint::black_box(BOARD_INFO.peripherals.buttons));
    assert!(core::hint::black_box(BOARD_INFO.peripherals.led));
    assert_eq!(
        core::hint::black_box(BOARD_INFO.storage.kind),
        StorageKind::InternalFlash
    );
    assert_eq!(
        core::hint::black_box(BOARD_INFO.storage.capacity),
        20 * 1024
    );
    assert!(core::hint::black_box(BOARD_HAS_NFC));
    assert_eq!(core::hint::black_box(BOARD_NFC_CONTROLLER), "pn532");
    assert_eq!(core::hint::black_box(BOARD_NFC_BAUD), 115200);
}
