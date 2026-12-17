extern crate std;
use super::*;
use std::vec;
use std::vec::Vec;

fn collect(bytes: &[u8]) -> Vec<FrameEvent> {
    let mut a = FrameAssembler::new();
    let mut ev = Vec::new();
    for &b in bytes {
        if let Some(e) = a.push(b) {
            ev.push(e);
        }
    }
    ev
}

#[test]
fn encodes_short_frame() {
    let mut out = [0u8; MAX_FRAME_LEN];
    let n = encode_frame(&[0x02], &mut out).unwrap();
    assert_eq!(
        &out[..n],
        &[0x00, 0x00, 0xFF, 0x02, 0xFE, 0xD4, 0x02, 0x2A, 0x00]
    );
}

#[test]
fn encodes_and_parses_extended_frame() {
    let mut data = vec![0x8E];
    data.extend((0..260).map(|i| (i & 0xff) as u8));
    let mut out = [0u8; MAX_FRAME_LEN];
    let n = encode_frame(&data, &mut out).unwrap();
    assert_eq!(&out[..5], &[0x00, 0x00, 0xFF, 0xFF, 0xFF]);
    let len = ((out[5] as usize) << 8) | out[6] as usize;
    assert_eq!(len, 262);
    let mut a = FrameAssembler::new();
    let mut done = false;
    for &b in &out[..n] {
        if a.push(b) == Some(FrameEvent::Frame) {
            assert_eq!(&a.payload()[0], &0xD4);
            assert_eq!(&a.payload()[1..], &data[..]);
            done = true;
        }
    }
    assert!(done);
}

#[test]
fn parses_ack_and_response_with_noise() {
    let mut stream = vec![0x12, 0x34];
    stream.extend_from_slice(&ACK_FRAME);
    let mut out = [0u8; MAX_FRAME_LEN];
    let mut data = vec![0x87, 0x00];
    data.extend_from_slice(&[0x00, 0xA4, 0x04, 0x00]);
    let n = encode_frame(&data, &mut out).unwrap();
    // make it a PN532 (D5) frame by fixing TFI and DCS
    let mut frame = out[..n].to_vec();
    frame[5] = 0xD5;
    let dcs_idx = frame.len() - 2;
    let sum = frame[5..dcs_idx]
        .iter()
        .fold(0u8, |a, &b| a.wrapping_add(b));
    frame[dcs_idx] = 0u8.wrapping_sub(sum);
    stream.extend_from_slice(&frame);
    stream.extend_from_slice(&ACK_FRAME);

    let mut a = FrameAssembler::new();
    let mut events = Vec::new();
    for &b in &stream {
        if let Some(e) = a.push(b) {
            if e == FrameEvent::Frame {
                events.push(a.payload().to_vec());
            } else {
                events.push(Vec::new());
            }
        }
    }
    assert_eq!(events.len(), 3);
    assert!(events[0].is_empty()); // ACK
    assert_eq!(events[1], vec![0xD5, 0x87, 0x00, 0x00, 0xA4, 0x04, 0x00]);
    assert!(events[2].is_empty()); // ACK
}

#[test]
fn rejects_bad_checksum() {
    let bad = [0x00u8, 0x00, 0xFF, 0x02, 0xFE, 0xD5, 0x03, 0x00, 0x00, 0x00];
    assert!(collect(&bad).is_empty());
}

#[test]
fn resyncs_after_garbage_between_frames() {
    let mut stream = vec![0x00, 0x00, 0xFF, 0x02, 0xFE, 0xD4, 0x02, 0x2A, 0x00];
    stream.extend_from_slice(&ACK_FRAME);
    let ev = collect(&stream);
    assert_eq!(ev, vec![FrameEvent::Frame, FrameEvent::Ack]);
}

#[test]
fn too_small_buffer_is_reported() {
    let mut out = [0u8; 4];
    assert_eq!(
        encode_frame(&[0x02], &mut out),
        Err(Pn532Error::BufferTooSmall)
    );
}
