use super::*;
extern crate std;
use std::vec;
use std::vec::Vec;

fn run(server: &mut NfcServer, apdu: &[u8], now: u64) -> (Vec<u8>, ApduAction) {
    let mut out = [0u8; 2048];
    let action = server.handle_apdu(apdu, now, &mut out).unwrap();
    let n = match action {
        ApduAction::Respond(n) => n,
        ApduAction::ProcessCtap => 0,
    };
    (out[..n].to_vec(), action)
}

fn sw(resp: &[u8]) -> u16 {
    u16::from_be_bytes([resp[resp.len() - 2], resp[resp.len() - 1]])
}

fn expect_sw(resp: &[u8], expected: u16) {
    assert_eq!(sw(resp), expected, "resp={resp:02x?}");
}

fn select(server: &mut NfcServer) {
    let mut apdu = [0u8; 32];
    let n = encode_select(&mut apdu).unwrap();
    let (resp, _) = run(server, &apdu[..n], 0);
    assert_eq!(resp, b"FIDO_2_0\x90\x00");
    assert!(server.is_selected());
}

fn short_msg(server: &mut NfcServer, payload: &[u8], p1: u8, now: u64) -> (Vec<u8>, ApduAction) {
    let mut apdu = [0u8; 300];
    let n = encode_msg_short(payload, p1, &mut apdu).unwrap();
    run(server, &apdu[..n], now)
}

fn get_response(server: &mut NfcServer, le: u8, now: u64) -> Vec<u8> {
    let mut apdu = [0u8; 8];
    let n = encode_get_response(le, &mut apdu).unwrap();
    run(server, &apdu[..n], now).0
}

fn nfc_get_response(server: &mut NfcServer, now: u64) -> Vec<u8> {
    let mut apdu = [0u8; 8];
    let n = encode_nfc_getresponse(&mut apdu).unwrap();
    run(server, &apdu[..n], now).0
}

#[test]
fn select_returns_version_and_rejects_unknown_aid() {
    let mut server = NfcServer::new();
    assert!(!server.is_selected());

    // CTAP command before SELECT is refused.
    let (resp, action) = short_msg(&mut server, &[0x04], 0x80, 0);
    assert_eq!(action, ApduAction::Respond(resp.len()));
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);

    // Selecting an unknown applet fails with FILE_NOT_FOUND.
    let mut apdu = [0u8; 32];
    let n = encode_select_aid(b"not-fido", &mut apdu).unwrap();
    let (resp, _) = run(&mut server, &apdu[..n], 0);
    expect_sw(&resp, SW_FILE_NOT_FOUND);
    assert!(!server.is_selected());

    // Wrong P1/P2.
    let n = encode_select(&mut apdu).unwrap();
    apdu[2] = 0x00;
    let (resp, _) = run(&mut server, &apdu[..n], 0);
    expect_sw(&resp, SW_WRONG_P1P2);

    // Proper SELECT answers with "FIDO_2_0".
    select(&mut server);

    // SELECT without Le is also accepted.
    let mut plain = [0u8; 32];
    plain[..4].copy_from_slice(&[0x00, 0xA4, 0x04, 0x00]);
    plain[4] = AID.len() as u8;
    plain[5..5 + AID.len()].copy_from_slice(&AID);
    let (resp, _) = run(&mut server, &plain[..5 + AID.len()], 0);
    assert_eq!(resp, b"FIDO_2_0\x90\x00");
}

#[test]
fn short_msg_roundtrip_and_request_bytes() {
    let mut server = NfcServer::new();
    select(&mut server);

    let payload = [0x04, 0xAA, 0xBB, 0xCC];
    let (resp, action) = short_msg(&mut server, &payload, 0x80, 10);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert!(resp.is_empty());
    assert_eq!(server.request(), &payload);
    assert!(!server.request_extended());
    assert!(server.getresponse_supported());
    assert!(server.has_pending());

    let mut out = [0u8; 64];
    let n = server.respond(&[0x00, 0x01, 0x02], 11, &mut out).unwrap();
    assert_eq!(&out[..n], &[0x00, 0x01, 0x02, 0x90, 0x00]);
    assert!(!server.has_pending());

    // A second respond without a new request is rejected.
    assert_eq!(
        server.respond(&[0x00], 12, &mut out),
        Err(NfcError::InvalidState)
    );
}

#[test]
fn extended_msg_roundtrip_uses_extended_reply() {
    let mut server = NfcServer::new();
    select(&mut server);

    let payload: Vec<u8> = (0..300u16).map(|i| (i % 251) as u8).collect();
    let mut apdu = [0u8; 600];
    let n = encode_msg_extended(&payload, 0x80, &mut apdu).unwrap();
    let (resp, action) = run(&mut server, &apdu[..n], 0);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert!(resp.is_empty());
    assert_eq!(server.request(), &payload[..]);
    assert!(server.request_extended());
    assert!(server.getresponse_supported());

    // A 600-byte reply is sent whole in extended encoding, without 61XX.
    let reply: Vec<u8> = (0..600u16).map(|i| (i % 253) as u8).collect();
    let mut out = [0u8; 1024];
    let n = server.respond(&reply, 1, &mut out).unwrap();
    assert_eq!(n, reply.len() + 2);
    assert_eq!(&out[..reply.len()], &reply[..]);
    assert_eq!(sw(&out[..n]), SW_OK);
    assert!(!server.has_pending());
}

#[test]
fn short_response_chaining_with_get_response() {
    let mut server = NfcServer::new();
    select(&mut server);

    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 0);
    assert_eq!(action, ApduAction::ProcessCtap);

    let reply: Vec<u8> = (0..600u16).map(|i| (i % 256) as u8).collect();
    let mut out = [0u8; 512];
    let n = server.respond(&reply, 0, &mut out).unwrap();
    assert_eq!(n, SHORT_MAX_RESPONSE + 2);
    assert_eq!(&out[..SHORT_MAX_RESPONSE], &reply[..SHORT_MAX_RESPONSE]);
    // 344 bytes remain: 61 00 (>255).
    expect_sw(&out[..n], sw_more_data(600 - SHORT_MAX_RESPONSE));
    assert_eq!(sw(&out[..n]), 0x6100);

    let mut collected = out[..n - 2].to_vec();
    // Fetch with Le=0 (256).
    let mut resp = get_response(&mut server, 0x00, 1);
    assert_eq!(resp.len(), 258);
    assert_eq!(&resp[..256], &reply[256..512]);
    assert_eq!(sw(&resp), 0x6158); // 88 bytes remain
    collected.extend_from_slice(&resp[..256]);

    // Fetch the rest with the exact remaining count.
    resp = get_response(&mut server, 0x58, 2);
    assert_eq!(resp.len(), 90);
    assert_eq!(&resp[..88], &reply[512..600]);
    assert_eq!(sw(&resp), SW_OK);
    collected.extend_from_slice(&resp[..88]);
    assert_eq!(collected, reply);

    // Nothing left to fetch.
    let resp = get_response(&mut server, 0x00, 3);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);

    // The 0x80 class variant used in the CTAP spec example is accepted too.
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 4);
    assert_eq!(action, ApduAction::ProcessCtap);
    let reply: Vec<u8> = vec![0x5A; 300];
    let n = server.respond(&reply, 4, &mut out).unwrap();
    assert_eq!(sw(&out[..n]), 0x612C); // 44 bytes remain
    let resp = run(&mut server, &[0x80, 0xC0, 0x00, 0x00, 0x2C], 5).0;
    assert_eq!(sw(&resp), SW_OK);
    assert_eq!(resp.len(), 46);
    assert!(resp[..44].iter().all(|&b| b == 0x5A));
}

#[test]
fn chained_request_short_apdus() {
    let mut server = NfcServer::new();
    select(&mut server);

    let payload: Vec<u8> = (0..600u16).map(|i| (i % 249) as u8).collect();
    let mut apdu = [0u8; 300];

    // First two 240-byte chunks use CLA=0x90 and are acked with SW=9000.
    let n = encode_chain_chunk(&payload[..240], &mut apdu).unwrap();
    let (resp, action) = run(&mut server, &apdu[..n], 0);
    assert_eq!(action, ApduAction::Respond(2));
    expect_sw(&resp, SW_OK);

    let n = encode_chain_chunk(&payload[240..480], &mut apdu).unwrap();
    let (resp, _) = run(&mut server, &apdu[..n], 1);
    expect_sw(&resp, SW_OK);
    assert!(!server.has_pending());

    // Final chunk uses CLA=0x80 with P1=0x80 (GETRESPONSE supported).
    let n = encode_msg_short(&payload[480..], 0x80, &mut apdu).unwrap();
    let (resp, action) = run(&mut server, &apdu[..n], 2);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert!(resp.is_empty());
    assert_eq!(server.request(), &payload[..]);
    assert!(!server.request_extended());
    assert!(server.getresponse_supported());

    // Empty chained APDU is refused.
    let n = encode_chain_chunk(&payload[..50], &mut apdu).unwrap();
    let (resp, _) = run(&mut server, &apdu[..n], 3);
    expect_sw(&resp, SW_OK);
    let empty_chain = [0x90, 0x10, 0x00, 0x00, 0x00];
    let (resp, _) = run(&mut server, &empty_chain, 4);
    expect_sw(&resp, SW_WRONG_LENGTH);

    // Wrong INS on a chained APDU.
    let bad = [0x90, 0xA4, 0x00, 0x00, 0x01, 0x00];
    let (resp, _) = run(&mut server, &bad, 5);
    expect_sw(&resp, SW_INS_NOT_SUPPORTED);

    // A non-MSG command aborts a half-built chain.
    let n = encode_chain_chunk(&payload[..100], &mut apdu).unwrap();
    let _ = run(&mut server, &apdu[..n], 6);
    let resp = get_response(&mut server, 0, 7);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);
    let (resp, action) = short_msg(&mut server, &[0x07, 0x08], 0x00, 8);
    // The earlier half chain was dropped, so the request is just [07, 08].
    assert_eq!(action, ApduAction::ProcessCtap);
    assert!(resp.is_empty());
    assert_eq!(server.request(), &[0x07, 0x08]);
}

#[test]
fn chain_overflow_and_timeout() {
    let mut server = NfcServer::new();
    select(&mut server);

    // 4 * 240 = 960 bytes, then a 100-byte chunk overflows MAX_MSG (1024).
    let chunk = [0x11u8; 240];
    let mut apdu = [0u8; 300];
    for i in 0..4 {
        let n = encode_chain_chunk(&chunk, &mut apdu).unwrap();
        let (resp, _) = run(&mut server, &apdu[..n], i);
        expect_sw(&resp, SW_OK);
    }
    let n = encode_chain_chunk(&[0x22; 100], &mut apdu).unwrap();
    let (resp, _) = run(&mut server, &apdu[..n], 4);
    expect_sw(&resp, SW_WRONG_LENGTH);

    // Chain buffer was dropped: a fresh MSG starts clean.
    let (_, action) = short_msg(&mut server, &[0x04], 0x00, 5);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert_eq!(server.request(), &[0x04]);

    // Timeout: stalled chain is dropped once the deadline passes.
    let n = encode_chain_chunk(&[0xAA; 240], &mut apdu).unwrap();
    let (resp, _) = run(&mut server, &apdu[..n], 100);
    expect_sw(&resp, SW_OK);
    let (resp, action) = short_msg(&mut server, &[0xBB, 0xCC], 0x00, 100 + CHAIN_TIMEOUT_MS + 1);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert!(resp.is_empty());
    assert_eq!(server.request(), &[0xBB, 0xCC]);

    // Exactly at the timeout the chain is still valid.
    let n = encode_chain_chunk(&[0xAA; 10], &mut apdu).unwrap();
    let _ = run(&mut server, &apdu[..n], 1_000);
    let (_, action) = short_msg(&mut server, &[0xBB], 0x00, 1_000 + CHAIN_TIMEOUT_MS);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert_eq!(server.request().len(), 11);
    assert_eq!(server.request()[0], 0xAA);
    assert_eq!(server.request()[10], 0xBB);
}

#[test]
fn deselect_ignores_followup_commands_until_select() {
    let mut server = NfcServer::new();
    select(&mut server);

    let mut out = [0u8; 16];
    let n = encode_deselect(&mut out).unwrap();
    let (resp, _) = run(&mut server, &out[..n], 0);
    expect_sw(&resp, SW_OK);
    assert!(!server.is_selected());

    let (resp, _) = short_msg(&mut server, &[0x04], 0x80, 1);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);

    // Explicit SELECT re-enables the applet.
    select(&mut server);
    let (_, action) = short_msg(&mut server, &[0x04], 0x80, 2);
    assert_eq!(action, ApduAction::ProcessCtap);

    // Wrong control byte does not deselect.
    let (resp, _) = run(&mut server, &[0x80, 0x12, 0x02, 0x00], 3);
    expect_sw(&resp, SW_WRONG_P1P2);
    // END CTAP_MSG with data is a length error.
    let (resp, _) = run(&mut server, &[0x80, 0x12, 0x01, 0x00, 0x01, 0x00], 4);
    expect_sw(&resp, SW_WRONG_LENGTH);
}

#[test]
fn unknown_instruction_class_and_malformed_apdu() {
    let mut server = NfcServer::new();
    select(&mut server);

    let (resp, _) = run(&mut server, &[0x80, 0x99, 0x00, 0x00], 0);
    expect_sw(&resp, SW_INS_NOT_SUPPORTED);
    let (resp, _) = run(&mut server, &[0x40, 0xA4, 0x00, 0x00], 0);
    expect_sw(&resp, SW_CLA_NOT_SUPPORTED);
    // Malformed APDU: Lc larger than the data present.
    let (resp, _) = run(&mut server, &[0x80, 0x10, 0x00, 0x00, 0x05, 0x01], 0);
    expect_sw(&resp, SW_WRONG_LENGTH);
    let (resp, _) = run(&mut server, &[0x80, 0x10], 0);
    expect_sw(&resp, SW_WRONG_LENGTH);

    // P1 RFU bits and P2 must be zero on NFCCTAP_MSG.
    let (resp, _) = short_msg(&mut server, &[0x04], 0x01, 0);
    expect_sw(&resp, SW_WRONG_P1P2);
    let (resp, _) = short_msg(&mut server, &[0x04], 0x81, 0);
    // 0x81 = GETRESPONSE bit + reserved bit 0x01 -> still invalid.
    expect_sw(&resp, SW_WRONG_P1P2);

    // Empty NFCCTAP_MSG payload.
    let (resp, _) = run(&mut server, &[0x80, 0x10, 0x00, 0x00, 0x00], 0);
    expect_sw(&resp, SW_WRONG_LENGTH);

    // GETRESPONSE before any message / with bad P1/P2.
    let (resp, _) = nfc_get_response_raw(&mut server, &[0x80, 0x11, 0x00, 0x00, 0x00], 0);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);
    let (_, action) = short_msg(&mut server, &[0x04], 0x80, 1);
    assert_eq!(action, ApduAction::ProcessCtap);
    let (resp, _) = nfc_get_response_raw(&mut server, &[0x80, 0x11, 0x01, 0x00, 0x00], 2);
    expect_sw(&resp, SW_WRONG_P1P2);
    let (resp, _) = nfc_get_response_raw(&mut server, &[0x80, 0x11, 0x00, 0x00, 0x01, 0x00], 2);
    expect_sw(&resp, SW_WRONG_LENGTH);
}

fn nfc_get_response_raw(server: &mut NfcServer, apdu: &[u8], now: u64) -> (Vec<u8>, ApduAction) {
    run(server, apdu, now)
}

#[test]
fn async_status_updates_and_getresponse_polling() {
    let mut server = NfcServer::new();
    select(&mut server);

    let (_, action) = short_msg(&mut server, &[0x01, 0x02], 0x80, 0);
    assert_eq!(action, ApduAction::ProcessCtap);

    // First status update.
    let mut out = [0u8; 64];
    let n = server
        .respond_status(STATUS_PROCESSING, 1, &mut out)
        .unwrap();
    assert_eq!(&out[..n], &[0x01, 0x91, 0x00]);

    // Polling while processing repeats the update.
    let resp = nfc_get_response(&mut server, 2);
    assert_eq!(resp, &[0x01, 0x91, 0x00]);

    // Second status update (up needed).
    let n = server
        .respond_status(STATUS_UP_NEEDED, 3, &mut out)
        .unwrap();
    assert_eq!(&out[..n], &[0x02, 0x91, 0x00]);
    let resp = nfc_get_response(&mut server, 4);
    assert_eq!(resp, &[0x02, 0x91, 0x00]);

    // Completion is delivered on the next GETRESPONSE.
    server.finish(&[0x00, 0x10, 0x20, 0x30], 5).unwrap();
    let resp = nfc_get_response(&mut server, 6);
    assert_eq!(resp, &[0x00, 0x10, 0x20, 0x30, 0x90, 0x00]);
    assert!(!server.has_pending());
    let resp = nfc_get_response(&mut server, 7);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);

    // finish() requires respond_status() first; respond() requires ProcessCtap.
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 8);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert_eq!(server.finish(&[0x00], 9), Err(NfcError::InvalidState));
    assert_eq!(server.respond(&[0x00], 9, &mut out).unwrap(), 3);
    assert_eq!(&out[..3], &[0x00, 0x90, 0x00]);
    assert_eq!(server.finish(&[0x00], 10), Err(NfcError::InvalidState));
    assert_eq!(
        server.respond(&[0x00], 10, &mut out),
        Err(NfcError::InvalidState)
    );
    assert_eq!(
        server.respond_status(&[0x01; STATUS_MAX + 1], 10, &mut out),
        Err(NfcError::InvalidState)
    );
    // Oversized CTAP response.
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 11);
    assert_eq!(action, ApduAction::ProcessCtap);
    let big = [0u8; MAX_MSG + 1];
    assert_eq!(server.respond(&big, 12, &mut out), Err(NfcError::TooLong));
    assert_eq!(server.respond(&[], 12, &mut out), Err(NfcError::TooLong));
}

#[test]
fn async_response_supports_short_chaining_and_extended() {
    let mut server = NfcServer::new();
    select(&mut server);

    // Short request + async 600-byte response -> GETRESPONSE gives 256 + 6100,
    // followed by ISO GET RESPONSE for the remainder.
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 0);
    assert_eq!(action, ApduAction::ProcessCtap);
    let mut out = [0u8; 512];
    server
        .respond_status(STATUS_PROCESSING, 1, &mut out)
        .unwrap();
    let reply: Vec<u8> = (0..600u16).map(|i| (i % 256) as u8).collect();
    server.finish(&reply, 2).unwrap();

    let mut resp = nfc_get_response(&mut server, 3);
    assert_eq!(resp.len(), 258);
    assert_eq!(&resp[..256], &reply[..256]);
    assert_eq!(sw(&resp), 0x6100);
    let mut collected = resp[..256].to_vec();

    resp = get_response(&mut server, 0x00, 4);
    assert_eq!(sw(&resp), 0x6158);
    collected.extend_from_slice(&resp[..256]);
    resp = get_response(&mut server, 0x58, 5);
    assert_eq!(sw(&resp), SW_OK);
    collected.extend_from_slice(&resp[..88]);
    assert_eq!(collected, reply);

    // Extended request + async response -> single extended GETRESPONSE reply.
    let payload = [0x04, 0x05, 0x06];
    let mut apdu = [0u8; 32];
    let n = encode_msg_extended(&payload, 0x80, &mut apdu).unwrap();
    let (_, action) = run(&mut server, &apdu[..n], 10);
    assert_eq!(action, ApduAction::ProcessCtap);
    server
        .respond_status(STATUS_PROCESSING, 11, &mut out)
        .unwrap();
    server.finish(&reply, 12).unwrap();
    let resp = nfc_get_response(&mut server, 13);
    assert_eq!(resp.len(), reply.len() + 2);
    assert_eq!(&resp[..reply.len()], &reply[..]);
    assert_eq!(sw(&resp), SW_OK);
    assert!(!server.has_pending());
}

#[test]
fn status_updates_require_p1_getresponse_bit() {
    let mut server = NfcServer::new();
    select(&mut server);

    let (_, action) = short_msg(&mut server, &[0x04], 0x00, 0);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert!(!server.getresponse_supported());
    let mut out = [0u8; 64];
    assert_eq!(
        server.respond_status(STATUS_PROCESSING, 1, &mut out),
        Err(NfcError::GetResponseUnsupported)
    );
    // GETRESPONSE is not allowed either while the client did not opt in.
    let resp = nfc_get_response(&mut server, 2);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);
    // Synchronous reply still works.
    let n = server.respond(&[0x00, 0x42], 3, &mut out).unwrap();
    assert_eq!(&out[..n], &[0x00, 0x42, 0x90, 0x00]);
}

#[test]
fn pending_timeout_and_field_reset() {
    let mut server = NfcServer::new();
    select(&mut server);

    // Ready (partially delivered) response expires after PENDING_TIMEOUT_MS.
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 0);
    assert_eq!(action, ApduAction::ProcessCtap);
    let mut out = [0u8; 512];
    let big_reply = [0x00u8; 600];
    let n = server.respond(&big_reply, 0, &mut out).unwrap();
    expect_sw(&out[..n], 0x6100);
    server.tick(PENDING_TIMEOUT_MS);
    assert!(server.has_pending());
    server.tick(PENDING_TIMEOUT_MS + 1);
    assert!(!server.has_pending());
    let resp = get_response(&mut server, 0, PENDING_TIMEOUT_MS + 1);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);

    // Processing response also expires (implicit expiry inside handle_apdu).
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 0);
    assert_eq!(action, ApduAction::ProcessCtap);
    server
        .respond_status(STATUS_PROCESSING, 1_000, &mut out)
        .unwrap();
    let resp = nfc_get_response(&mut server, 1_000 + PENDING_TIMEOUT_MS);
    assert_eq!(resp, &[0x01, 0x91, 0x00]); // still alive at the boundary
    let resp = nfc_get_response(&mut server, 1_000 + PENDING_TIMEOUT_MS + 1);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);

    // Field lost / reset deselects and clears chain/pending state.
    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 2_000);
    assert_eq!(action, ApduAction::ProcessCtap);
    let mut apdu = [0u8; 300];
    let n = encode_chain_chunk(&[0xAA; 10], &mut apdu).unwrap();
    let _ = run(&mut server, &apdu[..n], 2_000);
    server.reset();
    assert!(!server.is_selected());
    assert!(!server.has_pending());
    let (resp, _) = short_msg(&mut server, &[0x04], 0x80, 2_001);
    expect_sw(&resp, SW_CONDITIONS_NOT_SATISFIED);
    select(&mut server);
    let (_, action) = short_msg(&mut server, &[0x04], 0x80, 2_002);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert_eq!(server.request(), &[0x04]);
}

#[test]
fn new_message_supersedes_stale_pending_and_bad_sizes() {
    let mut server = NfcServer::new();
    select(&mut server);

    let (_, action) = short_msg(&mut server, &[0x01], 0x80, 0);
    assert_eq!(action, ApduAction::ProcessCtap);
    // A new MSG while the previous one is unanswered starts fresh.
    let (_, action) = short_msg(&mut server, &[0x02, 0x03], 0x80, 1);
    assert_eq!(action, ApduAction::ProcessCtap);
    assert_eq!(server.request(), &[0x02, 0x03]);
    assert!(server.has_pending());

    // Output buffer too small for any reply.
    let mut tiny = [0u8; 1];
    assert_eq!(
        server.handle_apdu(&[0x80, 0x99, 0, 0], 2, &mut tiny),
        Err(NfcError::BufferTooSmall)
    );
    // Response that does not fit the caller's output buffer.
    let mut small_out = [0u8; 4];
    assert_eq!(
        server.respond(&[0x00, 1, 2, 3], 3, &mut small_out),
        Err(NfcError::BufferTooSmall)
    );
}
