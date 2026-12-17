//! P3: CTAPHID link isolation and multi-transport routing (USB + BLE).

use librekey_core::authenticator::hid_cmd;
use librekey_core::error::CtapError;
use librekey_core::platform::TransportId;
use librekey_host::{HostError, VirtualAuthenticator, encode};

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

#[test]
fn links_have_independent_channels_and_pings() {
    let mut va = VirtualAuthenticator::new(b"links-seed", 4096);
    let usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();
    assert_ne!(usb, ble);

    // PING is echoed on its own transport only.
    assert_eq!(
        va.transact(usb, hid_cmd::PING, b"usb-ping").unwrap(),
        b"usb-ping"
    );
    assert_eq!(
        va.transact_on(TransportId::Ble, ble, hid_cmd::PING, b"ble-ping")
            .unwrap(),
        b"ble-ping"
    );

    // A channel allocated on USB is unknown to the BLE link.
    assert!(matches!(
        va.transact_on(TransportId::Ble, usb, hid_cmd::PING, b"cross"),
        Err(HostError::Device(0x0B))
    ));
    assert!(matches!(
        va.transact(ble, hid_cmd::PING, b"cross"),
        Err(HostError::Device(0x0B))
    ));
}

#[test]
fn pending_operation_on_one_transport_makes_the_other_busy() {
    let mut va = VirtualAuthenticator::new(b"busy-seed", 4096);
    let usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();
    va.platform_mut().auto_present = false;

    // Start a makeCredential over USB; it waits for touch.
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain("usb.example", 1));
    va.send_message(usb, hid_cmd::CBOR, &payload);
    assert!(matches!(
        va.pump_on(TransportId::Usb, usb, 3),
        Err(HostError::HostTimeout)
    ));

    // getInfo over BLE is rejected with CTAP2_ERR_OPERATION_PENDING.
    match va.ctap2_on(TransportId::Ble, ble, 0x04, &[0xa0]) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::OperationPending.code()),
        other => panic!("expected OPERATION_PENDING, got {other:?}"),
    }

    // CANCEL on BLE must not abort the USB operation (CANCEL has no reply).
    va.send_message_on(TransportId::Ble, ble, hid_cmd::CANCEL, &[]);
    assert!(va.inner().is_waiting_for_user());
    assert!(matches!(
        va.pump_on(TransportId::Ble, ble, 2),
        Err(HostError::HostTimeout)
    ));

    // CANCEL on USB aborts it and the error goes back on the USB channel.
    va.send_message(usb, hid_cmd::CANCEL, &[]);
    match va.pump_on(TransportId::Usb, usb, 10) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::KeepaliveCancel.code()),
        other => panic!("expected KEEPALIVE_CANCEL, got {other:?}"),
    }
    assert!(!va.inner().is_waiting_for_user());

    // And BLE did not receive the cancellation error.
    assert!(matches!(
        va.pump_on(TransportId::Ble, ble, 2),
        Err(HostError::HostTimeout)
    ));
}

#[test]
fn deferred_response_is_delivered_on_the_originating_transport() {
    let mut va = VirtualAuthenticator::new(b"route-seed", 4096);
    let usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();
    va.platform_mut().auto_present = false;

    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain("ble.example", 2));
    va.send_message_on(TransportId::Ble, ble, hid_cmd::CBOR, &payload);
    assert!(matches!(
        va.pump_on(TransportId::Ble, ble, 3),
        Err(HostError::HostTimeout)
    ));

    // The prompt shows the BLE transport.
    assert!(matches!(
        va.platform().prompt,
        librekey_host::RecordedPrompt::Touch {
            transport: TransportId::Ble,
            ..
        }
    ));

    // A keepalive while waiting is sent on the BLE link only.
    let _ = va.pump_on(TransportId::Ble, ble, 12);
    assert!(matches!(
        va.pump_on(TransportId::Usb, usb, 1),
        Err(HostError::HostTimeout)
    ));

    va.platform_mut().push_confirm();
    let mut got_ble = false;
    for _ in 0..10 {
        if let Ok(resp) = va.pump_on(TransportId::Ble, ble, 1) {
            assert_eq!(resp[0], 0x00);
            got_ble = true;
            break;
        }
    }
    assert!(got_ble, "response must arrive on the BLE link");
    assert!(matches!(
        va.pump_on(TransportId::Usb, usb, 1),
        Err(HostError::HostTimeout)
    ));
}

#[test]
fn wink_is_handled_per_transport() {
    let mut va = VirtualAuthenticator::new(b"wink-seed", 4096);
    let ble = va.init_on(TransportId::Ble).unwrap();
    assert_eq!(
        va.transact_on(TransportId::Ble, ble, hid_cmd::WINK, &[])
            .unwrap(),
        b""
    );
    assert_eq!(
        va.inner().activity(va.now_ms),
        librekey_core::authenticator::Activity::Wink
    );
}

#[test]
fn idle_tick_polls_platform_and_keeps_scripted_events() {
    let mut va = VirtualAuthenticator::new(b"idle-seed", 4096);
    va.platform_mut().auto_present = false;
    va.platform_mut().push_confirm();
    let now = va.now_ms;
    va.router_mut().tick(now);
    assert_eq!(
        va.platform().pending_events(),
        1,
        "idle poll must not consume events"
    );
    assert!(matches!(
        va.platform().prompt,
        librekey_host::RecordedPrompt::None
    ));
}
