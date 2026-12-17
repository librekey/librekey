extern crate std;
use super::*;
use crate::apdu::SW_CONDITIONS_NOT_SATISFIED;
use crate::client::{ClientStep, NfcClient};
use std::vec;
use std::vec::Vec;

#[derive(Default)]
struct MockBackend {
    reply: Vec<u8>,
    defer: bool,
    ready: Option<Vec<u8>>,
    tap_count: u32,
    cancel_count: u32,
    dispatched: Vec<Vec<u8>>,
}

impl CtapBackend for MockBackend {
    fn dispatch(&mut self, request: &[u8], out: &mut [u8], _now_ms: u64) -> Option<usize> {
        self.dispatched.push(request.to_vec());
        if self.defer {
            return None;
        }
        let n = self.reply.len();
        out[..n].copy_from_slice(&self.reply);
        Some(n)
    }
    fn poll_response(&mut self, out: &mut [u8], _now_ms: u64) -> Option<usize> {
        let reply = self.ready.take()?;
        let n = reply.len();
        out[..n].copy_from_slice(&reply);
        Some(n)
    }
    fn nfc_tap(&mut self, _now_ms: u64) {
        self.tap_count += 1;
    }
    fn nfc_cancel(&mut self) {
        self.cancel_count += 1;
    }
}

fn select(client: &mut NfcClient, service: &mut NfcService, backend: &mut MockBackend, now: u64) {
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let n = client.select(now, &mut out).unwrap();
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], now, backend, &mut srv)
        .unwrap();
    assert_eq!(client.feed(&srv[..m], now, &mut out), Ok(ClientStep::Done));
    assert!(client.is_selected());
}

#[test]
fn select_taps_and_sync_command_round_trips() {
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut backend = MockBackend {
        reply: vec![0x00, 0xA1, 0xB2, 0xC3],
        ..Default::default()
    };
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];

    select(&mut client, &mut service, &mut backend, 0);
    assert_eq!(backend.tap_count, 1);
    assert_eq!(service.status_hint(), STATUS_PROCESSING);

    let request = [0x04, 0xA1];
    let mut n = client
        .begin_message(&request, false, true, 10, &mut out)
        .unwrap();
    loop {
        match service.handle_apdu(&out[..n], 10, &mut backend, &mut srv) {
            Ok(NfcStep::Respond(m)) => match client.feed(&srv[..m], 10, &mut out) {
                Ok(ClientStep::Send(k)) => n = k,
                Ok(ClientStep::Done) => break,
                Err(e) => panic!("client error: {e:?}"),
            },
            Err(e) => panic!("service error: {e:?}"),
        }
    }
    assert_eq!(client.ctap_status(), Some(0x00));
    assert_eq!(client.response(), &[0x00, 0xA1, 0xB2, 0xC3]);
    assert_eq!(backend.dispatched, vec![request.to_vec()]);
    assert_eq!(backend.tap_count, 1, "subsequent APDUs must not re-arm tap");
    assert!(!service.is_awaiting());
}

#[test]
fn deferred_command_uses_9100_and_finishes_on_tick() {
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut backend = MockBackend {
        defer: true,
        ..Default::default()
    };
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];

    select(&mut client, &mut service, &mut backend, 0);
    let request = [0x02, 0x00];
    let mut n = client
        .begin_message(&request, false, true, 10, &mut out)
        .unwrap();
    let mut saw_status = false;
    let mut ticked = false;
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 32, "deferred exchange did not converge");
        match service.handle_apdu(&out[..n], 20, &mut backend, &mut srv) {
            Ok(NfcStep::Respond(m)) => match client.feed(&srv[..m], 20, &mut out) {
                Ok(ClientStep::Send(k)) => n = k,
                Ok(ClientStep::Done) => break,
                Err(e) => panic!("client error: {e:?}"),
            },
            Err(e) => panic!("service error: {e:?}"),
        }
        if service.is_awaiting() {
            saw_status = true;
            assert_eq!(client.last_status(), STATUS_UP_NEEDED);
            assert_eq!(service.status_hint(), STATUS_UP_NEEDED);
            if !ticked {
                backend.ready = Some(vec![0x00, 0xDE, 0xAD]);
                service.tick(30, &mut backend);
                assert!(!service.is_awaiting());
                ticked = true;
            }
        }
    }
    assert!(
        saw_status,
        "deferred request must send a 9100 status update"
    );
    assert!(ticked);
    assert_eq!(client.response(), &[0x00, 0xDE, 0xAD]);
}

#[test]
fn deferred_without_getresponse_fails_with_6985() {
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut backend = MockBackend {
        defer: true,
        ..Default::default()
    };
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];

    select(&mut client, &mut service, &mut backend, 0);
    let request = [0x02, 0x00];
    let n = client
        .begin_message(&request, false, false, 10, &mut out)
        .unwrap();
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], 10, &mut backend, &mut srv)
        .unwrap();
    assert_eq!(
        client.feed(&srv[..m], 10, &mut out),
        Err(crate::NfcError::Status(SW_CONDITIONS_NOT_SATISFIED))
    );
    assert_eq!(backend.cancel_count, 1);
    assert!(!service.is_awaiting());
}

#[test]
fn release_cancels_pending_work_and_resets_applet() {
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut backend = MockBackend {
        defer: true,
        ..Default::default()
    };
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];

    select(&mut client, &mut service, &mut backend, 0);
    let n = client
        .begin_message(&[0x02, 0x00], false, true, 10, &mut out)
        .unwrap();
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], 10, &mut backend, &mut srv)
        .unwrap();
    let _ = client.feed(&srv[..m], 10, &mut out).unwrap();
    assert!(service.is_awaiting());

    service.on_released(&mut backend);
    assert_eq!(backend.cancel_count, 1);
    assert!(!service.is_awaiting());
    // Server was reset: a repeated SELECT must re-arm the tap as well.
    let mut fresh_client = NfcClient::new();
    select(&mut fresh_client, &mut service, &mut backend, 40);
    assert_eq!(backend.tap_count, 2);
}

#[test]
fn on_activated_arms_tap_directly() {
    let mut service = NfcService::new();
    let mut backend = MockBackend::default();
    service.on_activated(&mut backend, 5);
    assert_eq!(backend.tap_count, 1);
}
