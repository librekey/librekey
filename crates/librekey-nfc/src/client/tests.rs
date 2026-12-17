use super::*;
extern crate std;
use std::vec;
use std::vec::Vec;

use crate::server::{ApduAction, NfcServer, STATUS_PROCESSING, STATUS_UP_NEEDED};

fn select_pair(client: &mut NfcClient, server: &mut NfcServer) {
    let mut out = [0u8; 1024];
    let mut srv = [0u8; 1024];
    let n = client.select(0, &mut out).unwrap();
    let action = server.handle_apdu(&out[..n], 0, &mut srv).unwrap();
    let ApduAction::Respond(m) = action else {
        panic!("SELECT must be answered directly");
    };
    let step = client.feed(&srv[..m], 0, &mut out).unwrap();
    assert_eq!(step, ClientStep::Done);
    assert!(client.is_selected());
    assert_eq!(client.selected_version(), b"FIDO_2_0");
}

/// Synchronous exchange: feeds the request to the server and answers with
/// `reply` whenever the server emits `ProcessCtap`.
fn exchange(
    client: &mut NfcClient,
    server: &mut NfcServer,
    payload: &[u8],
    extended: bool,
    getresp: bool,
    reply: &[u8],
) -> Result<Vec<u8>, NfcError> {
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let mut n = client.begin_message(payload, extended, getresp, 0, &mut out)?;
    let mut guard = 0usize;
    loop {
        guard += 1;
        assert!(guard < 64, "exchange did not converge");
        match server.handle_apdu(&out[..n], 0, &mut srv)? {
            ApduAction::Respond(m) => match client.feed(&srv[..m], 0, &mut out)? {
                ClientStep::Send(k) => n = k,
                ClientStep::Done => return Ok(client.response().to_vec()),
            },
            ApduAction::ProcessCtap => {
                assert_eq!(server.request(), payload);
                assert_eq!(server.request_extended(), extended);
                let m = server.respond(reply, 0, &mut srv)?;
                match client.feed(&srv[..m], 0, &mut out)? {
                    ClientStep::Send(k) => n = k,
                    ClientStep::Done => return Ok(client.response().to_vec()),
                }
            }
        }
    }
}

#[test]
fn select_bytes_and_status_mapping() {
    let mut client = NfcClient::new();
    let mut out = [0u8; 64];
    let n = client.select(0, &mut out).unwrap();
    assert_eq!(
        &out[..n],
        &[
            0x00, 0xA4, 0x04, 0x00, 0x08, 0xA0, 0x00, 0x00, 0x06, 0x47, 0x2F, 0x00, 0x01, 0x00
        ]
    );
    assert!(client.in_flight());
    // Unknown applet -> ISO status error.
    assert_eq!(
        client.feed(&[0x6A, 0x82], 1, &mut out),
        Err(NfcError::Status(SW_FILE_NOT_FOUND))
    );
    assert!(!client.is_selected());
    assert!(!client.in_flight());

    // Version string must be one of the two defined values.
    let n = client.select(0, &mut out).unwrap();
    assert_eq!(n, 14);
    assert_eq!(
        client.feed(b"BOGUS\x90\x00", 1, &mut out),
        Err(NfcError::UnexpectedResponse)
    );

    // Retry works after failure, and both known versions are accepted.
    let _ = client.select(0, &mut out).unwrap();
    assert_eq!(
        client.feed(b"U2F_V2\x90\x00", 1, &mut out),
        Ok(ClientStep::Done)
    );
    assert_eq!(client.selected_version(), b"U2F_V2");
    // Feeding when idle is rejected.
    assert_eq!(
        client.feed(b"\x90\x00", 2, &mut out),
        Err(NfcError::InvalidState)
    );
}

#[test]
fn begin_message_requires_select_and_valid_buffer() {
    let mut client = NfcClient::new();
    let mut out = [0u8; 2048];
    assert_eq!(
        client.begin_message(&[0x04], false, true, 0, &mut out),
        Err(NfcError::NotSelected)
    );
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);
    assert_eq!(
        client.begin_message(&[], false, true, 0, &mut out),
        Err(NfcError::TooLong)
    );
    let big = [0u8; MAX_MSG + 1];
    assert_eq!(
        client.begin_message(&big, false, true, 0, &mut out),
        Err(NfcError::TooLong)
    );
    // Output buffer too small for the first APDU.
    assert_eq!(
        client.begin_message(&[0x04], false, true, 0, &mut out[..4]),
        Err(NfcError::BufferTooSmall)
    );
    // Full exchange still works afterwards.
    let retry = [0x04u8];
    let reply = exchange(&mut client, &mut server, &retry, false, true, &[0x00]).unwrap();
    assert_eq!(reply, &[0x00]);
}

#[test]
fn short_extended_and_chained_requests_roundtrip() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);

    // Small short request.
    let small = [0x04u8, 0x01, 0x02, 0x03];
    let reply = exchange(&mut client, &mut server, &small, false, true, &[0x00, 0xAB]).unwrap();
    assert_eq!(reply, &[0x00, 0xAB]);
    assert_eq!(client.ctap_status(), Some(0x00));

    // Short request > 255 bytes uses 0x90 chaining then a final 0x80 APDU.
    let chained: Vec<u8> = (0..600u16).map(|i| (i % 247) as u8).collect();
    let reply = exchange(
        &mut client,
        &mut server,
        &chained,
        false,
        true,
        &[0x00, 0xCD],
    )
    .unwrap();
    assert_eq!(reply, &[0x00, 0xCD]);

    // 300-byte payload: first 240 chained, final 60 (still > 255? no, 60).
    let medium: Vec<u8> = (0..300u16).map(|i| (i % 239) as u8).collect();
    let reply = exchange(&mut client, &mut server, &medium, false, false, &[0x00]).unwrap();
    assert_eq!(reply, &[0x00]);

    // Extended APDU request.
    let extended_payload: Vec<u8> = (0..600u16).map(|i| (i % 241) as u8).collect();
    let mut out = [0u8; 2048];
    let n = client
        .begin_message(&extended_payload, true, true, 0, &mut out)
        .unwrap();
    assert_eq!(&out[..5], &[0x80, 0x10, 0x80, 0x00, 0x00]);
    let mut srv = [0u8; 2048];
    let ApduAction::ProcessCtap = server.handle_apdu(&out[..n], 0, &mut srv).unwrap() else {
        panic!("extended APDU must complete in one step");
    };
    assert!(server.request_extended());
    assert_eq!(server.request(), &extended_payload[..]);

    let big_reply: Vec<u8> = (0..600u16).map(|i| (i % 251) as u8).collect();
    let m = server.respond(&big_reply, 0, &mut srv).unwrap();
    assert_eq!(&srv[..m], &[&big_reply[..], &[0x90, 0x00]].concat()[..]);
    assert_eq!(client.feed(&srv[..m], 0, &mut out), Ok(ClientStep::Done));
    assert_eq!(client.response(), &big_reply[..]);
}

#[test]
fn large_short_response_is_reassembled_through_get_response() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);

    let reply: Vec<u8> = (0..700u16).map(|i| (i % 256) as u8).collect();
    let got = exchange(&mut client, &mut server, &[0x02], false, true, &reply).unwrap();
    assert_eq!(got, reply);
    assert_eq!(client.ctap_status(), Some(0x00));
    // Exactly 700 bytes would need 3 APDUs (256 + 256 + 188).
    assert!(!client.in_flight());

    // 256-byte response fits one short APDU without 61XX.
    let exact: Vec<u8> = vec![0x33; 256];
    let got = exchange(&mut client, &mut server, &[0x02], false, true, &exact).unwrap();
    assert_eq!(got, exact);

    // 257-byte response uses one 61XX round.
    let over: Vec<u8> = vec![0x44; 257];
    let got = exchange(&mut client, &mut server, &[0x02], false, true, &over).unwrap();
    assert_eq!(got, over);
}

#[test]
fn ctap_error_status_is_returned_inside_normal_response() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);

    // CTAP2 errors are carried as the first payload byte with SW=9000.
    let got = exchange(&mut client, &mut server, &[0x04], false, true, &[0x2D]).unwrap();
    assert_eq!(got, &[0x2D]);
    assert_eq!(client.ctap_status(), Some(0x2D));
}

#[test]
fn async_status_polling_flow() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);

    let mut out = [0u8; 1024];
    let mut srv = [0u8; 1024];
    let payload = [0x01u8, 0x02, 0x03];
    let mut n = client
        .begin_message(&payload, false, true, 0, &mut out)
        .unwrap();
    let ApduAction::ProcessCtap = server.handle_apdu(&out[..n], 0, &mut srv).unwrap() else {
        panic!("expected ProcessCtap");
    };
    assert_eq!(server.request(), &payload);

    // Server: 9100 processing -> client immediately polls NFCCTAP_GETRESPONSE.
    let m = server
        .respond_status(STATUS_PROCESSING, 5, &mut srv)
        .unwrap();
    let ClientStep::Send(k) = client.feed(&srv[..m], 5, &mut out).unwrap() else {
        panic!("expected NFCCTAP_GETRESPONSE");
    };
    assert_eq!(&out[..k], &[0x80, 0x11, 0x00, 0x00, 0x00]);
    assert_eq!(client.last_status(), STATUS_PROCESSING);
    n = k;

    // Poll while still processing: server repeats 9100.
    let ApduAction::Respond(m) = server.handle_apdu(&out[..n], 10, &mut srv).unwrap() else {
        panic!("expected status reply");
    };
    assert_eq!(&srv[..m], &[0x01, 0x91, 0x00]);
    let ClientStep::Send(k) = client.feed(&srv[..m], 10, &mut out).unwrap() else {
        panic!("expected another NFCCTAP_GETRESPONSE");
    };
    n = k;

    // Server switches to UP_NEEDED; the next poll carries the new status.
    let m = server
        .respond_status(STATUS_UP_NEEDED, 20, &mut srv)
        .unwrap();
    assert_eq!(&srv[..m], &[0x02, 0x91, 0x00]);
    let ApduAction::Respond(m) = server.handle_apdu(&out[..n], 21, &mut srv).unwrap() else {
        panic!("expected status reply");
    };
    assert_eq!(&srv[..m], &[0x02, 0x91, 0x00]);
    let ClientStep::Send(k) = client.feed(&srv[..m], 21, &mut out).unwrap() else {
        panic!("expected another NFCCTAP_GETRESPONSE");
    };
    assert_eq!(client.last_status(), STATUS_UP_NEEDED);
    n = k;

    // Completion arrives on the next GETRESPONSE.
    server.finish(&[0x00, 0xDE, 0xAD], 40).unwrap();
    let ApduAction::Respond(m) = server.handle_apdu(&out[..n], 40, &mut srv).unwrap() else {
        panic!("expected final reply");
    };
    assert_eq!(&srv[..m], &[0x00, 0xDE, 0xAD, 0x90, 0x00]);
    assert_eq!(client.feed(&srv[..m], 40, &mut out), Ok(ClientStep::Done));
    assert_eq!(client.response(), &[0x00, 0xDE, 0xAD]);
}

#[test]
fn async_then_chained_response() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);

    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let mut n = client
        .begin_message(&[0x02], false, true, 0, &mut out)
        .unwrap();
    let ApduAction::ProcessCtap = server.handle_apdu(&out[..n], 0, &mut srv).unwrap() else {
        panic!("expected ProcessCtap");
    };
    let m = server
        .respond_status(STATUS_PROCESSING, 1, &mut srv)
        .unwrap();
    let ClientStep::Send(k) = client.feed(&srv[..m], 1, &mut out).unwrap() else {
        panic!("expected GETRESPONSE");
    };
    n = k;

    let reply: Vec<u8> = (0..600u16).map(|i| (i % 256) as u8).collect();
    server.finish(&reply, 2).unwrap();

    // Client polls; server hands over chunks with 61XX until done.
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 16, "poll loop did not converge");
        let ApduAction::Respond(m) = server.handle_apdu(&out[..n], 3, &mut srv).unwrap() else {
            panic!("expected response");
        };
        match client.feed(&srv[..m], 3, &mut out).unwrap() {
            ClientStep::Send(k) => n = k,
            ClientStep::Done => break,
        }
    }
    assert_eq!(client.response(), &reply[..]);
}

#[test]
fn timeout_while_polling_getresponse() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);
    assert_eq!(client.deadline_ms(), RESPONSE_TIMEOUT_MS);

    let mut out = [0u8; 128];
    let mut srv = [0u8; 128];
    let n = client
        .begin_message(&[0x01], false, true, 0, &mut out)
        .unwrap();
    let ApduAction::ProcessCtap = server.handle_apdu(&out[..n], 0, &mut srv).unwrap() else {
        panic!("expected ProcessCtap");
    };
    let m = server
        .respond_status(STATUS_PROCESSING, 1, &mut srv)
        .unwrap();
    let ClientStep::Send(_) = client.feed(&srv[..m], 1, &mut out).unwrap() else {
        panic!("expected GETRESPONSE");
    };
    assert_eq!(client.deadline_ms(), RESPONSE_TIMEOUT_MS);
    // The deadline is inclusive: feeding at exactly the deadline is allowed...
    let n = 5;
    let ApduAction::Respond(m) = server
        .handle_apdu(
            &[0x80, 0x11, 0x00, 0x00, 0x00][..n],
            RESPONSE_TIMEOUT_MS,
            &mut srv,
        )
        .unwrap()
    else {
        panic!("expected status reply");
    };
    assert_eq!(
        client.feed(&srv[..m], RESPONSE_TIMEOUT_MS, &mut out),
        Ok(ClientStep::Send(5))
    );
    // ...one millisecond later the exchange times out.
    assert_eq!(
        client.feed(&srv[..m], RESPONSE_TIMEOUT_MS + 1, &mut out),
        Err(NfcError::Timeout)
    );
    assert!(!client.in_flight());
    assert_eq!(
        client.feed(&srv[..m], RESPONSE_TIMEOUT_MS + 2, &mut out),
        Err(NfcError::InvalidState)
    );
}

#[test]
fn unexpected_status_words_and_9100_without_opt_in() {
    let mut client = NfcClient::new();
    let mut server = NfcServer::new();
    select_pair(&mut client, &mut server);

    let mut out = [0u8; 64];
    let mut srv = [0u8; 64];
    // Client does not advertise GETRESPONSE support.
    let n = client
        .begin_message(&[0x01], false, false, 0, &mut out)
        .unwrap();
    let ApduAction::ProcessCtap = server.handle_apdu(&out[..n], 0, &mut srv).unwrap() else {
        panic!("expected ProcessCtap");
    };
    assert_eq!(
        server.respond_status(STATUS_PROCESSING, 1, &mut srv),
        Err(NfcError::GetResponseUnsupported)
    );
    // Reject an unsolicited 9100.
    assert_eq!(
        client.feed(&[0x01, 0x91, 0x00], 1, &mut out),
        Err(NfcError::UnexpectedResponse)
    );
    // Start a new request after the failure.
    let reply = exchange(
        &mut client,
        &mut server,
        &[0x04],
        false,
        false,
        &[0x00, 0x01],
    )
    .unwrap();
    assert_eq!(reply, &[0x00, 0x01]);

    // Error status word from the server surfaces as NfcError::Status.
    let n = client
        .begin_message(&[0x04], false, false, 0, &mut out)
        .unwrap();
    assert_eq!(
        client.feed(&[0x69, 0x85], 1, &mut out),
        Err(NfcError::Status(SW_CONDITIONS_NOT_SATISFIED))
    );
    let _ = n;

    // Short/truncated response APDU.
    let n = client
        .begin_message(&[0x04], false, false, 0, &mut out)
        .unwrap();
    assert_eq!(
        client.feed(&[0x69], 1, &mut out),
        Err(NfcError::UnexpectedResponse)
    );
    let _ = n;
}
