use super::*;
use crate::frame::MAX_FRAME_LEN;

#[test]
fn tg_init_target_layout_matches_um_example() {
    // UM0701 example: D4 8C 05 0400 012345 20 18×00 10×00 00 00
    let mut out = [0u8; 128];
    let n = tg_init_as_target([0x01, 0x23, 0x45], &mut out).unwrap();
    assert_eq!(out[0..3], [0x00, 0x00, 0xFF]);
    // payload len = TFI(1) + cmd 0x8C(1) + 37 param bytes = 39
    assert_eq!(out[3], 39);
    let payload = &out[5..n - 2];
    assert_eq!(payload.len(), 39);
    assert_eq!(payload[0], 0xD4);
    assert_eq!(payload[1], 0x8C);
    assert_eq!(payload[2], 0x05); // passive | ISO14443-4 PICC
    assert_eq!(&payload[3..9], &[0x04, 0x00, 0x01, 0x23, 0x45, 0x20]);
    assert!(payload[9..39].iter().all(|&b| b == 0));
}

#[test]
fn tg_set_data_handles_extended_frames() {
    let apdu = [0xAAu8; 258];
    let mut out = [0u8; MAX_FRAME_LEN];
    let n = tg_set_data(&apdu, &mut out).unwrap();
    // payload = 1 (TFI) + 1 (cmd) + 258 = 260 -> extended frame
    assert_eq!(out[3], 0xFF);
    assert_eq!(out[4], 0xFF);
    assert_eq!(out[5], 0x01);
    assert_eq!(out[6], 0x04);
    assert_eq!(out[7], 0u8.wrapping_sub(1).wrapping_sub(4));
    assert_eq!(out[8], 0xD4);
    assert_eq!(out[9], 0x8E);
    assert_eq!(&out[10..10 + 258], &apdu);
    assert_eq!(n, 10 + 258 + 2);
}

#[test]
fn parses_responses() {
    assert_eq!(
        parse_firmware_version(&[0xD5, 0x03, 0x32, 0x01, 0x06, 0x07]).unwrap(),
        FirmwareVersion {
            ic: 0x32,
            ver: 0x01,
            rev: 0x06,
            support: 0x07
        }
    );
    assert!(parse_status(&[0xD5, 0x15, 0x00], RSP_SAM_CONFIGURATION).is_ok());
    assert_eq!(
        parse_status(&[0xD5, 0x8F, 0x29], RSP_TG_SET_DATA),
        Err(Pn532Error::Status(0x29))
    );
    let info = parse_tg_init(&[0xD5, 0x8D, 0x08, 0xE0, 0x80]).unwrap();
    assert_eq!(info.mode, 0x08);
    assert_eq!(info.initiator_command, &[0xE0, 0x80]);
    let data = parse_tg_get_data(&[0xD5, 0x87, 0x40, 0x00, 0xA4]).unwrap();
    assert_eq!(data.status, 0x00);
    assert_eq!(data.data, &[0x00, 0xA4]);
    let rel = parse_tg_get_data(&[0xD5, 0x87, 0x29]).unwrap();
    assert_eq!(rel.status, TG_STATUS_RELEASED);
    assert_eq!(
        parse_tg_get_data(&[0xD5, 0x87, 0x29]),
        Ok(TargetData {
            status: 0x29,
            data: &[]
        })
    );
}

#[test]
fn rejects_wrong_tfi_or_cmd() {
    assert_eq!(
        parse_firmware_version(&[0xD4, 0x03, 0x32, 0x01, 0x06, 0x07]),
        Err(Pn532Error::BadResponse)
    );
    assert_eq!(
        parse_status(&[0xD5, 0x13, 0x00], RSP_SAM_CONFIGURATION),
        Err(Pn532Error::BadResponse)
    );
}
