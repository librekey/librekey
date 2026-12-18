//! P3: CTAPHID link isolation and multi-transport routing (USB + BLE).

use librekey_core::authenticator::{BROADCAST_CID, hid_cmd};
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
fn cancel_is_never_answered_and_only_reaches_its_own_transport() {
    let mut va = VirtualAuthenticator::new(b"cancel-scope-seed", 4096);
    let usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();
    va.platform_mut().auto_present = false;
    let mut pkt = [0u8; librekey_core::authenticator::HID_PACKET_SIZE];

    // Nothing pending: a CANCEL on the own, the broadcast or an unknown CID
    // produces no output on either link.
    for cid in [usb, BROADCAST_CID, 0xDEAD_BEEF] {
        va.send_message(cid, hid_cmd::CANCEL, &[]);
    }
    assert!(
        !va.router_mut().next_packet(TransportId::Usb, &mut pkt),
        "CANCEL must never be answered"
    );

    // Other commands on an unknown CID still get INVALID_CHANNEL.
    va.send_message(0xDEAD_BEEF, hid_cmd::PING, b"x");
    assert!(va.router_mut().next_packet(TransportId::Usb, &mut pkt));
    assert_eq!(pkt[4], 0x80 | hid_cmd::ERROR);
    assert_eq!(
        pkt[7],
        librekey_core::authenticator::hid_err::INVALID_CHANNEL
    );

    // A USB operation is waiting for touch.
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain("cancel.example", 3));
    va.send_message(usb, hid_cmd::CBOR, &payload);
    assert!(matches!(va.pump(usb, 3), Err(HostError::HostTimeout)));

    // Broadcast CANCEL arriving on BLE belongs to another transport, and an
    // unknown non-broadcast CID is ignored: neither touches the USB
    // operation and neither is answered.
    va.send_message_on(TransportId::Ble, BROADCAST_CID, hid_cmd::CANCEL, &[]);
    va.send_message(0xDEAD_BEEF, hid_cmd::CANCEL, &[]);
    assert!(va.inner().is_waiting_for_user());
    assert!(!va.router_mut().next_packet(TransportId::Usb, &mut pkt));
    assert!(!va.router_mut().next_packet(TransportId::Ble, &mut pkt));

    // Broadcast CANCEL over USB aborts it; the answer goes to the operation's
    // own channel with KEEPALIVE_CANCEL.
    va.send_message(BROADCAST_CID, hid_cmd::CANCEL, &[]);
    assert!(!va.inner().is_waiting_for_user());
    match va.pump(usb, 10) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::KeepaliveCancel.code()),
        other => panic!("expected KEEPALIVE_CANCEL, got {other:?}"),
    }
    // Nothing was sent to the broadcast CID itself.
    va.send_message(usb, hid_cmd::PING, b"drain");
    let mut saw_broadcast = false;
    while va.router_mut().next_packet(TransportId::Usb, &mut pkt) {
        let pcid = u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]);
        saw_broadcast |= pcid == BROADCAST_CID;
    }
    assert!(!saw_broadcast);

    // The same rule on BLE: a BLE operation falls to a BLE broadcast CANCEL
    // and not to one on USB.
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain("cancel.example", 4));
    va.send_message_on(TransportId::Ble, ble, hid_cmd::CBOR, &payload);
    assert!(matches!(
        va.pump_on(TransportId::Ble, ble, 3),
        Err(HostError::HostTimeout)
    ));
    va.send_message(BROADCAST_CID, hid_cmd::CANCEL, &[]);
    assert!(va.inner().is_waiting_for_user());
    va.send_message_on(TransportId::Ble, BROADCAST_CID, hid_cmd::CANCEL, &[]);
    assert!(!va.inner().is_waiting_for_user());
    match va.pump_on(TransportId::Ble, ble, 10) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::KeepaliveCancel.code()),
        other => panic!("expected KEEPALIVE_CANCEL on BLE, got {other:?}"),
    }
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

fn mc_resident(rp: &str, user: &[u8]) -> Vec<u8> {
    encode(|w| {
        w.map(5)?;
        w.uint(1)?;
        w.bytes(&[0x5a; 32])?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp)?;
        w.uint(3)?;
        w.map(1)?;
        w.text("id")?;
        w.bytes(user)?;
        w.uint(4)?;
        w.array(1)?;
        w.map(2)?;
        w.text("type")?;
        w.text("public-key")?;
        w.text("alg")?;
        w.int(-7)?;
        w.uint(7)?;
        w.map(2)?;
        w.text("rk")?;
        w.bool(true)?;
        w.text("uv")?;
        w.bool(false)?;
        Ok(())
    })
}

fn ga_resident(rp: &str, cdh: u8) -> Vec<u8> {
    encode(|w| {
        w.map(3)?;
        w.uint(1)?;
        w.text(rp)?;
        w.uint(2)?;
        w.bytes(&[cdh; 32])?;
        w.uint(5)?;
        w.map(2)?;
        w.text("up")?;
        w.bool(true)?;
        w.text("uv")?;
        w.bool(false)?;
        Ok(())
    })
}

#[test]
fn get_next_assertion_is_bound_to_its_channel_and_expires() {
    let mut va = VirtualAuthenticator::new(b"assertion-origin-seed", 4096);
    let _usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();

    va.ctap2(0x01, &mc_resident("assert.example", b"user-1"))
        .unwrap();
    va.ctap2(0x01, &mc_resident("assert.example", b"user-2"))
        .unwrap();

    // Start an assertion sequence on USB (two resident credentials).
    va.ctap2(0x02, &ga_resident("assert.example", 0x30))
        .unwrap();

    // A getNextAssertion from another channel is rejected AND leaves the
    // sequence owned by USB intact.
    match va.ctap2_on(TransportId::Ble, ble, 0x08, &[0xa0]) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::NotAllowed.code()),
        other => panic!("expected NOT_ALLOWED on foreign channel, got {other:?}"),
    }
    va.ctap2(0x08, &[0xa0]).unwrap();
    // Exhausted: the set is dropped.
    match va.ctap2(0x08, &[0xa0]) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::NotAllowed.code()),
        other => panic!("expected NOT_ALLOWED when exhausted, got {other:?}"),
    }

    // Idle expiry: after ASSERTION_SEQUENCE_TIMEOUT_MS the sequence is gone.
    va.ctap2(0x02, &ga_resident("assert.example", 0x31))
        .unwrap();
    va.now_ms += 31_000;
    match va.ctap2(0x08, &[0xa0]) {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::NotAllowed.code()),
        other => panic!("expected NOT_ALLOWED after expiry, got {other:?}"),
    }
}

#[test]
fn router_only_allocates_links_advertised_by_the_platform() {
    use librekey_core::platform::{TRANSPORT_BLE, TRANSPORT_USB};
    use librekey_core::storage::MemoryStorage;
    use librekey_host::HostPlatform;

    let platform = HostPlatform::new(b"usb-only-seed").with_transports(TRANSPORT_USB);
    let mut va = VirtualAuthenticator::with_parts(MemoryStorage::new(4096), platform);
    let usb = va.init().unwrap();
    assert_eq!(
        va.transact(usb, hid_cmd::PING, b"usb-only").unwrap(),
        b"usb-only"
    );
    // No BLE link was allocated, so BLE reports are ignored.
    assert!(matches!(
        va.init_on(TransportId::Ble),
        Err(HostError::HostTimeout)
    ));

    let platform = HostPlatform::new(b"ble-only-seed").with_transports(TRANSPORT_BLE);
    let mut va = VirtualAuthenticator::with_parts(MemoryStorage::new(4096), platform);
    let ble = va.init_on(TransportId::Ble).unwrap();
    assert_eq!(
        va.transact_on(TransportId::Ble, ble, hid_cmd::PING, b"ble-only")
            .unwrap(),
        b"ble-only"
    );
    assert!(matches!(va.init(), Err(HostError::HostTimeout)));
}

#[test]
fn busy_link_does_not_block_other_transport_or_reorder_its_own_queue() {
    let mut va = VirtualAuthenticator::new(b"fair-outbox-seed", 4096);
    let usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();

    // First BLE response stays in the BLE link tx buffer (host not reading).
    va.send_message_on(TransportId::Ble, ble, hid_cmd::CBOR, &[0x04, 0xa0]);
    // Second BLE request: its response waits in the engine outbox (link busy).
    va.send_message_on(TransportId::Ble, ble, hid_cmd::CBOR, &[0x04, 0xa0]);

    // A USB response must reach the USB link immediately even though the
    // older BLE message is still waiting for its busy link.
    va.send_message(usb, hid_cmd::CBOR, &[0x04, 0xa0]);
    let mut pkt = [0u8; 64];
    assert!(va.router_mut().next_packet(TransportId::Usb, &mut pkt));
    assert_eq!(u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]), usb);
    assert_eq!(pkt[4], 0x80 | hid_cmd::CBOR);

    // Drain BLE: both queued BLE responses eventually arrive, in order.
    let mut cbor_responses = 0usize;
    for _ in 0..64 {
        while va.router_mut().next_packet(TransportId::Ble, &mut pkt) {
            if pkt[4] == (0x80 | hid_cmd::CBOR) {
                assert_eq!(u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]), ble);
                cbor_responses += 1;
            }
        }
        let now = va.now_ms;
        va.router_mut().tick(now);
        if cbor_responses == 2 {
            break;
        }
    }
    assert_eq!(cbor_responses, 2);
}
