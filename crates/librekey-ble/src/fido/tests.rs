use super::*;
extern crate std;
use std::vec;
use std::vec::Vec;

fn split_all(cmd: u8, data: &[u8], max_len: usize) -> Vec<Vec<u8>> {
    let mut s = FidoFrameSplitter::new(cmd, data, max_len);
    let mut out = Vec::new();
    let mut buf = [0u8; 512];
    while let Some(c) = s.next_chunk(&mut buf) {
        out.push(c.to_vec());
    }
    for c in &out {
        assert!(
            c.len() <= max_len,
            "chunk {} > max_len {}",
            c.len(),
            max_len
        );
    }
    out
}

#[test]
fn frame_roundtrip_across_mtus_and_sizes() {
    for &max_len in &[20usize, 64, 244, 512] {
        for &len in &[1usize, 3, 17, 18, 19, 60, 200, 511, 512, 1023, 1024] {
            let data: Vec<u8> = (0..len).map(|i| (i * 13 + 7) as u8).collect();
            let chunks = split_all(CMD_MSG, &data, max_len);
            assert!(chunks[0][0] & 0x80 != 0);
            if chunks.len() > 1 {
                assert_eq!(chunks[1][0], 0);
            }
            let mut a = FidoFrameAssembler::new();
            let mut done = None;
            for c in &chunks {
                done = a.push(c).unwrap();
            }
            let (cmd, payload) = done.expect("frame completes");
            assert_eq!(cmd, CMD_MSG);
            assert_eq!(payload, &data[..]);
        }
    }
}

#[test]
fn empty_ping_roundtrip() {
    let chunks = split_all(CMD_PING, &[], 20);
    assert_eq!(chunks, vec![vec![CMD_PING, 0, 0]]);
    let mut a = FidoFrameAssembler::new();
    let (cmd, payload) = a.push(&chunks[0]).unwrap().unwrap();
    assert_eq!(cmd, CMD_PING);
    assert!(payload.is_empty());
}

#[test]
fn assembler_rejects_malformed_fragments() {
    let mut a = FidoFrameAssembler::new();
    assert_eq!(a.push(&[CMD_MSG, 0]), Err(BleError::Frame));
    assert_eq!(a.push(&[CMD_MSG, 0xFF, 0xFF, 1]), Err(BleError::Frame));
    // Zero-length frames are structurally valid (e.g. an empty PING).
    assert_eq!(a.push(&[CMD_MSG, 0, 0]).unwrap(), Some((CMD_MSG, &[][..])));
    assert_eq!(a.push(&[0x00, 1, 2]), Err(BleError::Frame));

    assert_eq!(a.push(&[CMD_MSG, 0, 10, 1, 2]).unwrap(), None);
    assert_eq!(a.push(&[0x05, 3]), Err(BleError::Frame));
    assert!(!a.is_partial());

    assert_eq!(a.push(&[CMD_MSG, 0, 4, 1, 2]).unwrap(), None);
    assert_eq!(a.push(&[0x00, 3, 4, 5]), Err(BleError::Frame));

    assert_eq!(a.push(&[CMD_MSG, 0, 4, 1, 2]).unwrap(), None);
    assert_eq!(a.push(&[CMD_PING, 0, 1, 9]), Err(BleError::Frame));

    let (cmd, payload) = a.push(&[CMD_MSG, 0, 3, 7, 8, 9]).unwrap().unwrap();
    assert_eq!((cmd, payload), (CMD_MSG, &[7u8, 8, 9][..]));
}

#[test]
fn sequence_number_wraps_at_0x7f() {
    // max_len 4 → init carries 1 byte, each continuation 3 bytes.
    // 1 + 129 * 3 = 388 bytes → 130 chunks: seq 0..=127 then wraps to 0.
    let data: Vec<u8> = (0..388u32).map(|i| i as u8).collect();
    let chunks = split_all(CMD_MSG, &data, 4);
    assert_eq!(chunks.len(), 130);
    assert_eq!(chunks[1][0], 0);
    assert_eq!(chunks[128][0], 0x7F);
    assert_eq!(chunks[129][0], 0x00);
    let mut a = FidoFrameAssembler::new();
    let mut done = None;
    for c in &chunks {
        done = a.push(c).unwrap();
    }
    let (cmd, payload) = done.unwrap();
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload, &data[..]);
}

const TEST_CID: u32 = 0x1234_5678;

fn init_bridge(bridge: &mut CtapBleBridge) {
    let mut rep = [0u8; 64];
    let r = bridge.link_up(&mut rep);
    assert_eq!(
        u32::from_be_bytes([r[0], r[1], r[2], r[3]]),
        CTAPHID_BROADCAST_CID
    );
    assert_eq!(r[4], 0x80 | HID_CMD_INIT);
    assert_eq!(u16::from_be_bytes([r[5], r[6]]), 8);
    // Router answers with an INIT response carrying the allocated channel.
    let mut resp = [0u8; 17];
    resp[..8].copy_from_slice(&r[7..15]);
    resp[8..12].copy_from_slice(&TEST_CID.to_be_bytes());
    resp[12] = 2;
    resp[16] = 0x04;
    let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
    let n = build_hid_reports(CTAPHID_BROADCAST_CID, HID_CMD_INIT, &resp, &mut out);
    for pkt in &out[..n] {
        assert!(bridge.device_report(pkt).is_none());
    }
    assert!(bridge.is_link_ready());
    assert_eq!(bridge.cid(), Some(TEST_CID));
}

fn router_reports(cid: u32, cmd: u8, payload: &[u8]) -> Vec<[u8; 64]> {
    let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
    let n = build_hid_reports(cid, cmd, payload, &mut out);
    out[..n].to_vec()
}

#[test]
fn bridge_handshake_and_msg_roundtrip() {
    let mut bridge = CtapBleBridge::new();
    assert!(!bridge.is_link_ready());
    init_bridge(&mut bridge);

    let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
    let req = [0x04u8, 0xA1, 0x01]; // e.g. getInfo header bytes
    assert_eq!(
        bridge.host_frame(CMD_MSG, &req, &mut out),
        HostOutcome::Reports(1)
    );
    assert_eq!(
        u32::from_be_bytes([out[0][0], out[0][1], out[0][2], out[0][3]]),
        TEST_CID
    );
    assert_eq!(out[0][4], 0x80 | HID_CMD_CBOR);
    assert_eq!(u16::from_be_bytes([out[0][5], out[0][6]]), 3);
    assert_eq!(&out[0][7..10], &req);

    // Router answers with a 3-byte CBOR response.
    let resp = [0x00u8, 0x11, 0x22];
    let mut got = None;
    for pkt in router_reports(TEST_CID, HID_CMD_CBOR, &resp) {
        got = bridge.device_report(&pkt);
    }
    let (cmd, payload) = got.expect("response frame ready");
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload, &resp[..]);
}

#[test]
fn bridge_fragments_large_msg_both_ways() {
    let mut bridge = CtapBleBridge::new();
    init_bridge(&mut bridge);
    let mut out = [[0u8; 64]; MAX_MSG_REPORTS];

    let req: Vec<u8> = (0..MAX_FRAME_LEN).map(|i| (i * 5 + 1) as u8).collect();
    assert_eq!(
        bridge.host_frame(CMD_MSG, &req, &mut out),
        HostOutcome::Reports(MAX_MSG_REPORTS)
    );
    // Reassemble on a fake router side.
    let mut got_req = Vec::new();
    let mut total = 0usize;
    for (i, pkt) in out[..MAX_MSG_REPORTS].iter().enumerate() {
        assert_eq!(
            u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]),
            TEST_CID
        );
        if i == 0 {
            assert_eq!(pkt[4], 0x80 | HID_CMD_CBOR);
            total = u16::from_be_bytes([pkt[5], pkt[6]]) as usize;
            got_req.extend_from_slice(&pkt[7..7 + 57.min(total)]);
        } else {
            assert_eq!(pkt[4], (i - 1) as u8);
            let need = total - got_req.len();
            let n = core::cmp::min(59, need);
            got_req.extend_from_slice(&pkt[5..5 + n]);
        }
    }
    assert_eq!(got_req, req);

    // And the response direction with a 500-byte CBOR response.
    let resp: Vec<u8> = (0..500u32).map(|i| (i * 3) as u8).collect();
    let pkts = router_reports(TEST_CID, HID_CMD_CBOR, &resp);
    assert!(pkts.len() > 3);
    let mut ready: Option<(u8, Vec<u8>)> = None;
    for (i, pkt) in pkts.iter().enumerate() {
        let r = bridge.device_report(pkt).map(|(c, p)| (c, p.to_vec()));
        if i + 1 < pkts.len() {
            assert!(r.is_none());
        } else {
            ready = r;
        }
    }
    let (cmd, payload) = ready.unwrap();
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload, resp);
}

#[test]
fn bridge_maps_keepalive_and_errors() {
    let mut bridge = CtapBleBridge::new();
    init_bridge(&mut bridge);

    for (hid_status, expected) in [(1u8, KEEPALIVE_PROCESSING), (2u8, KEEPALIVE_UP_NEEDED)] {
        let pkts = router_reports(TEST_CID, HID_CMD_KEEPALIVE, &[hid_status]);
        let (cmd, payload) = bridge.device_report(&pkts[0]).unwrap();
        assert_eq!(cmd, CMD_KEEPALIVE);
        assert_eq!(payload, &[expected]);
    }

    // Cancelled request → MSG frame with CTAP2_ERR_KEEPALIVE_CANCEL.
    let pkts = router_reports(TEST_CID, HID_CMD_ERROR, &[HID_ERR_MSG_CANCELED]);
    let (cmd, payload) = bridge.device_report(&pkts[0]).unwrap();
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload, &[0x2D]);

    // Other CTAPHID errors → FIDO ERROR frame.
    let pkts = router_reports(TEST_CID, HID_CMD_ERROR, &[0x03]);
    let (cmd, payload) = bridge.device_report(&pkts[0]).unwrap();
    assert_eq!(cmd, CMD_ERROR);
    assert_eq!(payload, &[ERR_INVALID_LEN]);
}

#[test]
fn bridge_local_ping_cancel_and_invalid_requests() {
    let mut bridge = CtapBleBridge::new();
    let mut out = [[0u8; 64]; MAX_MSG_REPORTS];

    // Before link-up: MSG is refused, PING still echoes.
    assert_eq!(
        bridge.host_frame(CMD_MSG, &[0x04], &mut out),
        HostOutcome::Reply { cmd: CMD_ERROR }
    );
    assert_eq!(bridge.frame(), (CMD_ERROR, &[ERR_CHANNEL_BUSY][..]));
    assert_eq!(
        bridge.host_frame(CMD_PING, b"hello", &mut out),
        HostOutcome::Reply { cmd: CMD_PING }
    );
    assert_eq!(bridge.frame(), (CMD_PING, &b"hello"[..]));
    assert_eq!(
        bridge.host_frame(CMD_CANCEL, &[], &mut out),
        HostOutcome::Ignore
    );
    assert_eq!(
        bridge.host_frame(0x99, &[], &mut out),
        HostOutcome::Reply { cmd: CMD_ERROR }
    );
    assert_eq!(bridge.frame(), (CMD_ERROR, &[ERR_INVALID_CMD][..]));

    init_bridge(&mut bridge);
    assert_eq!(
        bridge.host_frame(CMD_MSG, &[], &mut out),
        HostOutcome::Reply { cmd: CMD_ERROR }
    );
    assert_eq!(bridge.frame(), (CMD_ERROR, &[ERR_INVALID_LEN][..]));

    // CANCEL produces one CTAPHID CANCEL report on the bound channel.
    assert_eq!(
        bridge.host_frame(CMD_CANCEL, &[], &mut out),
        HostOutcome::Reports(1)
    );
    assert_eq!(out[0][4], 0x80 | HID_CMD_CANCEL);
    assert_eq!(u16::from_be_bytes([out[0][5], out[0][6]]), 0);
}

#[test]
fn bridge_reset_drops_channel_and_ignores_stray_reports() {
    let mut bridge = CtapBleBridge::new();
    init_bridge(&mut bridge);
    bridge.reset();
    assert!(!bridge.is_link_ready());
    let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
    assert_eq!(
        bridge.host_frame(CMD_MSG, &[0x04], &mut out),
        HostOutcome::Reply { cmd: CMD_ERROR }
    );

    // A response arriving after reset is dropped.
    let pkts = router_reports(TEST_CID, HID_CMD_CBOR, &[0x00]);
    assert!(bridge.device_report(&pkts[0]).is_none());

    // Re-handshake works.
    init_bridge(&mut bridge);
    assert_eq!(
        bridge.host_frame(CMD_MSG, &[0x04], &mut out),
        HostOutcome::Reports(1)
    );
}
