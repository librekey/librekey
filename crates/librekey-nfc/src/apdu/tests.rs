use super::*;
extern crate std;
use std::vec;

#[test]
fn select_and_deselect_bytes_match_spec() {
    let mut out = [0u8; 32];
    let n = encode_select(&mut out).unwrap();
    assert_eq!(
        &out[..n],
        &[
            0x00, 0xA4, 0x04, 0x00, 0x08, 0xA0, 0x00, 0x00, 0x06, 0x47, 0x2F, 0x00, 0x01, 0x00
        ]
    );

    let n = encode_deselect(&mut out).unwrap();
    assert_eq!(&out[..n], &[0x80, 0x12, 0x01, 0x00]);

    assert_eq!(encode_select_aid(b"", &mut out), Err(ApduError::TooLong));
    assert_eq!(
        encode_deselect(&mut out[..3]),
        Err(ApduError::BufferTooSmall)
    );
}

#[test]
fn parse_short_cases() {
    // Case 1: header only.
    let c = parse_command(&[0x80, 0x11, 0x00, 0x00]).unwrap();
    assert_eq!((c.data.len(), c.le, c.extended), (0, None, false));

    // Case 2S: Le=0 -> 256, Le=0x10 -> 16.
    let c = parse_command(&[0x80, 0x11, 0x00, 0x00, 0x00]).unwrap();
    assert_eq!((c.data.len(), c.le, c.extended), (0, Some(256), false));
    let c = parse_command(&[0x80, 0x11, 0x00, 0x00, 0x10]).unwrap();
    assert_eq!(c.le, Some(16));

    // Case 3S.
    let c = parse_command(&[0x80, 0x10, 0x00, 0x00, 0x02, 0xAA, 0xBB]).unwrap();
    assert_eq!(c.data, &[0xAA, 0xBB]);
    assert_eq!(c.le, None);
    assert!(!c.extended);

    // Case 4S.
    let c = parse_command(&[0x80, 0x10, 0x00, 0x00, 0x02, 0xAA, 0xBB, 0x00]).unwrap();
    assert_eq!(c.data, &[0xAA, 0xBB]);
    assert_eq!(c.le, Some(256));
    let c = parse_command(&[0x80, 0x10, 0x00, 0x00, 0x02, 0xAA, 0xBB, 0x01]).unwrap();
    assert_eq!(c.le, Some(1));
}

#[test]
fn parse_extended_cases() {
    // Extended case 2E: 00 Le1 Le2.
    let c = parse_command(&[0x80, 0x11, 0x00, 0x00, 0x00, 0x01, 0x00]).unwrap();
    assert_eq!((c.data.len(), c.le, c.extended), (0, Some(256), true));
    let c = parse_command(&[0x80, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00]).unwrap();
    assert_eq!((c.data.len(), c.le, c.extended), (0, Some(65_536), true));

    // Extended case 4E built by encode_msg_extended.
    let payload = [0x04, 0x01, 0x02, 0x03];
    let mut buf = [0u8; 32];
    let n = encode_msg_extended(&payload, 0x80, &mut buf).unwrap();
    assert_eq!(&buf[..5], &[0x80, 0x10, 0x80, 0x00, 0x00]);
    assert_eq!(&buf[5..7], &[0x00, 0x04]);
    assert_eq!(&buf[7..11], &payload);
    assert_eq!(&buf[11..13], &[0x00, 0x00]);
    let c = parse_command(&buf[..n]).unwrap();
    assert_eq!(c.cla, 0x80);
    assert_eq!(c.ins, 0x10);
    assert_eq!(c.p1, 0x80);
    assert_eq!(c.data, &payload);
    assert_eq!(c.le, Some(65_536));
    assert!(c.extended);

    // Extended case 3E (no Le): truncate trailing Le.
    let c = parse_command(&buf[..n - 2]).unwrap();
    assert_eq!(c.data, &payload);
    assert_eq!(c.le, None);
    assert!(c.extended);
}

#[test]
fn parse_rejects_malformed() {
    assert_eq!(parse_command(&[]), Err(ApduError::Truncated));
    assert_eq!(
        parse_command(&[0x80, 0x10, 0x00]),
        Err(ApduError::Truncated)
    );
    // Short Lc says 5 but only 2 bytes follow.
    assert_eq!(
        parse_command(&[0x80, 0x10, 0x00, 0x00, 0x05, 0x01, 0x02]),
        Err(ApduError::WrongLength)
    );
    // Short Lc=2 with too many trailing bytes (3 instead of 0/1).
    assert_eq!(
        parse_command(&[0x80, 0x10, 0x00, 0x00, 0x02, 1, 2, 3, 4]),
        Err(ApduError::WrongLength)
    );
    // Extended Lc says 4 but only 2 bytes follow.
    assert_eq!(
        parse_command(&[0x80, 0x10, 0x00, 0x00, 0x00, 0x00, 0x04, 1, 2]),
        Err(ApduError::WrongLength)
    );
    // Extended header shorter than Lc bytes.
    assert_eq!(
        parse_command(&[0x80, 0x10, 0x00, 0x00, 0x00, 0x01]),
        Err(ApduError::Truncated)
    );
}

#[test]
fn response_encoding_and_status_helpers() {
    let mut out = [0u8; 16];
    let n = encode_response(&[1, 2, 3], SW_OK, &mut out).unwrap();
    assert_eq!(&out[..n], &[1, 2, 3, 0x90, 0x00]);
    assert_eq!(
        encode_response(&[1, 2, 3], SW_OK, &mut out[..4]),
        Err(ApduError::BufferTooSmall)
    );
    let n = encode_response(&[], SW_STATUS_UPDATE, &mut out).unwrap();
    assert_eq!(&out[..n], &[0x91, 0x00]);

    assert_eq!(sw_more_data(1), 0x6101);
    assert_eq!(sw_more_data(88), 0x6158);
    assert_eq!(sw_more_data(255), 0x61FF);
    assert_eq!(sw_more_data(256), 0x6100);
    assert_eq!(sw_more_data(1000), 0x6100);
}

#[test]
fn msg_chain_and_get_response_encodings() {
    let mut out = [0u8; 32];
    let n = encode_msg_short(&[0xAA, 0xBB, 0xCC], 0x80, &mut out).unwrap();
    assert_eq!(
        &out[..n],
        &[0x80, 0x10, 0x80, 0x00, 0x03, 0xAA, 0xBB, 0xCC, 0x00]
    );

    let n = encode_chain_chunk(&[1, 2], &mut out).unwrap();
    assert_eq!(&out[..n], &[0x90, 0x10, 0x00, 0x00, 0x02, 1, 2]);

    let n = encode_get_response(0x58, &mut out).unwrap();
    assert_eq!(&out[..n], &[0x00, 0xC0, 0x00, 0x00, 0x58]);

    let n = encode_nfc_getresponse(&mut out).unwrap();
    assert_eq!(&out[..n], &[0x80, 0x11, 0x00, 0x00, 0x00]);
}

#[test]
fn encoder_limits() {
    let mut out = [0u8; 300];
    assert_eq!(encode_msg_short(&[], 0, &mut out), Err(ApduError::TooLong));
    let big = vec![0u8; 256];
    assert_eq!(encode_msg_short(&big, 0, &mut out), Err(ApduError::TooLong));
    assert_eq!(encode_chain_chunk(&[], &mut out), Err(ApduError::TooLong));
    assert_eq!(
        encode_msg_short(&[1], 0, &mut out[..4]),
        Err(ApduError::BufferTooSmall)
    );

    let payload = [0u8; 4];
    let mut small = [0u8; 8];
    assert_eq!(
        encode_msg_extended(&payload, 0, &mut small),
        Err(ApduError::BufferTooSmall)
    );
    let mut exact = [0u8; 13];
    assert_eq!(encode_msg_extended(&payload, 0, &mut exact).unwrap(), 13);
}
