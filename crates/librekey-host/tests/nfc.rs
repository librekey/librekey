//! CTAP2-over-NFC integration: Router <-> NfcService <-> NfcClient.

use librekey_core::platform::{TRANSPORT_NFC, TRANSPORT_USB};
use librekey_core::router::Router;
use librekey_core::storage::MemoryStorage;
use librekey_host::{HostPlatform, RecordedPrompt, VirtualAuthenticator, encode};
use librekey_nfc::{ClientStep, CtapBackend, NfcClient, NfcService, NfcStep};

struct Bridge<'a> {
    router: &'a mut Router<MemoryStorage, HostPlatform>,
}

impl CtapBackend for Bridge<'_> {
    fn dispatch(&mut self, request: &[u8], out: &mut [u8], now_ms: u64) -> Option<usize> {
        self.router.on_nfc_ctap(request, now_ms);
        self.router.poll_nfc_response(out)
    }
    fn poll_response(&mut self, out: &mut [u8], now_ms: u64) -> Option<usize> {
        self.router.tick(now_ms);
        self.router.poll_nfc_response(out)
    }
    fn nfc_tap(&mut self, now_ms: u64) {
        self.router.note_nfc_tap(now_ms);
    }
    fn nfc_cancel(&mut self) {
        self.router.cancel_nfc();
    }
}

fn mc_plain(rp: &str, cdh: u8) -> Vec<u8> {
    encode(|w| {
        w.map(4)?;
        w.uint(1)?;
        w.bytes(&[cdh; 32])?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp)?;
        w.uint(3)?;
        w.map(1)?;
        w.text("id")?;
        w.bytes(b"user-1")?;
        w.uint(4)?;
        w.array(1)?;
        w.map(2)?;
        w.text("type")?;
        w.text("public-key")?;
        w.text("alg")?;
        w.int(-7)?;
        Ok(())
    })
}

fn new_va(seed: &[u8]) -> VirtualAuthenticator {
    let platform = HostPlatform::new(seed).with_transports(TRANSPORT_USB | TRANSPORT_NFC);
    let mut va = VirtualAuthenticator::with_parts(MemoryStorage::new(4096), platform);
    va.platform_mut().auto_present = false;
    va
}

fn select(client: &mut NfcClient, service: &mut NfcService, bridge: &mut Bridge, now: u64) {
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let n = client.select(now, &mut out).unwrap();
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], now, bridge, &mut srv)
        .unwrap();
    assert_eq!(client.feed(&srv[..m], now, &mut out), Ok(ClientStep::Done));
}

/// Drive a CTAP2 request through the NFC stack. When the service defers
/// (9100), `on_poll` runs after each status poll so the test can arm a tap.
fn run_message(
    client: &mut NfcClient,
    service: &mut NfcService,
    bridge: &mut Bridge,
    request: &[u8],
    now: u64,
    mut on_poll: impl FnMut(&mut NfcService, &mut Bridge),
) -> Vec<u8> {
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let mut n = client
        .begin_message(request, false, true, now, &mut out)
        .unwrap();
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 32, "NFC exchange did not converge");
        let step = service
            .handle_apdu(&out[..n], now, bridge, &mut srv)
            .unwrap_or_else(|e| panic!("service error: {e:?}"));
        let NfcStep::Respond(m) = step;
        match client
            .feed(&srv[..m], now, &mut out)
            .unwrap_or_else(|e| panic!("{e:?}"))
        {
            ClientStep::Send(k) => {
                n = k;
                if service.is_awaiting() {
                    on_poll(service, bridge);
                }
            }
            ClientStep::Done => break,
        }
    }
    client.response().to_vec()
}

#[test]
fn nfc_get_info_advertises_nfc_and_tap_satisfies_presence() {
    let mut va = new_va(b"nfc-tap-seed");
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut bridge = Bridge {
        router: va.router_mut(),
    };

    // SELECT arms nfcUserPresent for 120 s.
    select(&mut client, &mut service, &mut bridge, 10);

    let info = run_message(
        &mut client,
        &mut service,
        &mut bridge,
        &[0x04, 0xA0],
        10,
        |_, _| {},
    );
    assert_eq!(info[0], 0x00);
    let nfc_pos = info
        .windows(3)
        .position(|w| w == b"nfc")
        .expect("getInfo transports must include \"nfc\"");
    assert!(nfc_pos > 0);

    // makeCredential over NFC completes without any touch event because the
    // tap (SELECT) armed nfcUserPresent.
    let mut mc = vec![0x01];
    mc.extend_from_slice(&mc_plain("nfc.example", 7));
    let resp = run_message(&mut client, &mut service, &mut bridge, &mc, 20, |_, _| {});
    assert_eq!(resp[0], 0x00, "makeCredential failed: {:?}", resp[0]);
    let engine = bridge.router.engine();
    assert!(!engine.is_waiting_for_user());
    assert!(!matches!(
        engine.platform_ref().prompt,
        RecordedPrompt::Touch { .. }
    ));
}

#[test]
fn nfc_deferred_request_completes_after_late_tap() {
    let mut va = new_va(b"nfc-late-tap-seed");
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut bridge = Bridge {
        router: va.router_mut(),
    };

    // Select at t=0 arms tap until 120_000; start makeCredential after expiry.
    select(&mut client, &mut service, &mut bridge, 0);
    let later = 120_001;
    let mut mc = vec![0x01];
    mc.extend_from_slice(&mc_plain("late.example", 9));

    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let mut n = client
        .begin_message(&mc, false, true, later, &mut out)
        .unwrap();
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], later, &mut bridge, &mut srv)
        .unwrap();
    assert!(service.is_awaiting(), "expired tap must defer with 9100");
    // First response is 9100 up-needed; client polls GETRESPONSE.
    let ClientStep::Send(k) = client.feed(&srv[..m], later, &mut out).unwrap() else {
        panic!("expected GETRESPONSE poll");
    };
    assert_eq!(client.last_status(), librekey_nfc::STATUS_UP_NEEDED);
    n = k;

    // Still waiting: GETRESPONSE returns 9100 again.
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], later, &mut bridge, &mut srv)
        .unwrap();
    let ClientStep::Send(next) = client.feed(&srv[..m], later, &mut out).unwrap() else {
        panic!("expected another GETRESPONSE poll");
    };
    assert!(bridge.router.engine().is_waiting_for_user());

    // A second tap while the phone is still in the field confirms it; the
    // next service tick delivers the response into NfcServer.
    let tapped = later + 500;
    bridge.router.note_nfc_tap(tapped);
    service.tick(tapped, &mut bridge);
    assert!(!service.is_awaiting());
    assert!(!bridge.router.engine().is_waiting_for_user());

    // Collect the final CTAP response (GETRESPONSE + ISO GET RESPONSE
    // chains, if any).
    let mut n = next;
    loop {
        let NfcStep::Respond(m) = service
            .handle_apdu(&out[..n], tapped, &mut bridge, &mut srv)
            .unwrap();
        match client.feed(&srv[..m], tapped, &mut out).unwrap() {
            ClientStep::Send(k) => n = k,
            ClientStep::Done => break,
        }
    }
    assert_eq!(client.ctap_status(), Some(0x00));
}

#[test]
fn nfc_release_cancels_pending_and_keeps_usb_working() {
    let mut va = new_va(b"nfc-release-seed");
    // USB link still works alongside NFC.
    let cid = va.init().unwrap();
    let mut client = NfcClient::new();
    let mut service = NfcService::new();
    let mut bridge = Bridge {
        router: va.router_mut(),
    };

    select(&mut client, &mut service, &mut bridge, 0);
    let later = 120_001;
    let mut out = [0u8; 2048];
    let mut srv = [0u8; 2048];
    let mut mc = vec![0x01];
    mc.extend_from_slice(&mc_plain("release.example", 3));
    let n = client
        .begin_message(&mc, false, true, later, &mut out)
        .unwrap();
    let NfcStep::Respond(m) = service
        .handle_apdu(&out[..n], later, &mut bridge, &mut srv)
        .unwrap();
    let _ = client.feed(&srv[..m], later, &mut out).unwrap();
    assert!(bridge.router.engine().is_waiting_for_user());

    // Field lost: pending NFC op is cancelled and the engine is free.
    service.on_released(&mut bridge);
    assert!(!bridge.router.engine().is_waiting_for_user());

    // A synchronous USB getInfo still works.
    let _ = cid;
    let mut resp = [0u8; 2048];
    // USB getInfo through the CTAPHID path.
    let info = va.ctap2(0x04, &[0xA0]).unwrap();
    assert!(info.windows(3).any(|w| w == b"nfc"));
    // No stale NFC response left behind.
    let bridge = Bridge {
        router: va.router_mut(),
    };
    assert_eq!(bridge.router.poll_nfc_response(&mut resp), None);
}

#[test]
fn nfc_response_does_not_leak_to_usb_keepalive_path() {
    let mut va = new_va(b"nfc-no-keepalive-seed");
    let cid = va.init().unwrap();
    // USB makeCredential waits for touch; an NFC tap must not satisfy a
    // USB-origin pending operation (nfcUserPresent only applies to NFC).
    let mut mc = vec![0x01];
    mc.extend_from_slice(&mc_plain("usb-mixed.example", 5));
    va.send_message(cid, librekey_core::authenticator::hid_cmd::CBOR, &mc);
    let _ = va.pump(cid, 0);
    assert!(va.inner().is_waiting_for_user());
    va.router_mut().note_nfc_tap(100);
    va.router_mut().tick(100);
    assert!(va.inner().is_waiting_for_user());
    // Response is not on the NFC path; the NFC poller must not steal USB
    // traffic.
    let mut buf = [0u8; 2048];
    assert_eq!(va.router_mut().poll_nfc_response(&mut buf), None);
    // A real touch (scripted event) completes the USB operation.
    va.platform_mut().push_confirm();
    let resp = va.pump(cid, 10).unwrap();
    assert_eq!(resp[0], 0x00);
}
