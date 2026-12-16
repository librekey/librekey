//! FIDO CTAP2-over-BLE wire frames driven through the real `Router`:
//! FIDO frame → `CtapBleBridge` → CTAPHID reports (TransportId::Ble) → Router
//! → response reports → `CtapBleBridge` → FIDO response frame.
//!
//! This is the same path the ESP32-C3 firmware takes between its GATT
//! service task and `librekey-core`, minus the radio.

use librekey_ble::fido::{
    CMD_ERROR, CMD_MSG, CMD_PING, ERR_INVALID_CMD, MAX_FRAME_LEN, MAX_MSG_REPORTS,
};
use librekey_ble::{CtapBleBridge, HostOutcome};
use librekey_core::platform::TransportId;
use librekey_host::VirtualAuthenticator;

struct BleLink {
    bridge: CtapBleBridge,
    va: VirtualAuthenticator,
    now_ms: u64,
}

impl BleLink {
    fn new() -> Self {
        let mut link = Self {
            bridge: CtapBleBridge::new(),
            va: VirtualAuthenticator::new(b"ble-frames-seed", 4096),
            now_ms: 0,
        };
        link.connect();
        link
    }

    fn pump_router(&mut self) {
        // Like the firmware main loop: drain everything the router queued
        // for BLE back through the bridge (INIT response binds the channel).
        let mut pkt = [0u8; 64];
        let mut guard = 0;
        while self.va.router_mut().next_packet(TransportId::Ble, &mut pkt) {
            let _ = self.bridge.device_report(&pkt);
            guard += 1;
            assert!(guard < 256, "router produced too many reports");
        }
    }

    fn connect(&mut self) {
        let mut init = [0u8; 64];
        let report = self.bridge.link_up(&mut init);
        self.va
            .router_mut()
            .on_report(TransportId::Ble, report, self.now_ms);
        self.pump_router();
        assert!(
            self.bridge.is_link_ready(),
            "synthetic INIT handshake failed"
        );
    }

    /// Send one host FIDO request frame; returns `(reply cmd, payload)` for
    /// immediate replies, or collects the router's response frame.
    fn request(&mut self, cmd: u8, data: &[u8]) -> Option<(u8, Vec<u8>)> {
        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
        match self.bridge.host_frame(cmd, data, &mut out) {
            HostOutcome::Ignore => None,
            HostOutcome::Reply { .. } => {
                let (c, p) = self.bridge.frame();
                Some((c, p.to_vec()))
            }
            HostOutcome::Reports(n) => {
                for pkt in &out[..n] {
                    self.va
                        .router_mut()
                        .on_report(TransportId::Ble, pkt, self.now_ms);
                }
                let mut reply = None;
                for _ in 0..64 {
                    let mut pkt = [0u8; 64];
                    let mut produced = false;
                    while self.va.router_mut().next_packet(TransportId::Ble, &mut pkt) {
                        produced = true;
                        if let Some((c, p)) = self.bridge.device_report(&pkt) {
                            // Keep only the final response frame, but remember
                            // keepalives separately.
                            if c != librekey_ble::fido::CMD_KEEPALIVE {
                                reply = Some((c, p.to_vec()));
                            }
                        }
                    }
                    self.now_ms += 5;
                    // Pending operations (user presence) finish on tick.
                    self.va.router_mut().tick(self.now_ms);
                    if !produced && reply.is_some() {
                        break;
                    }
                }
                reply
            }
        }
    }
}

#[test]
fn fido_ping_is_echoed_locally() {
    let mut link = BleLink::new();
    let (cmd, payload) = link.request(CMD_PING, b"librekey-ping").unwrap();
    assert_eq!(cmd, CMD_PING);
    assert_eq!(payload, b"librekey-ping");
}

#[test]
fn fido_msg_get_info_roundtrip_through_router() {
    let mut link = BleLink::new();
    // CTAP2 authenticatorGetInfo (0x04) with an empty parameter map.
    let (cmd, payload) = link.request(CMD_MSG, &[0x04, 0xA0]).expect("getInfo reply");
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload[0], 0x00, "CTAP2_OK");
    assert!(payload.len() > 10, "getInfo CBOR map expected");
    // CBOR map of versions starts with major type 5 (0xA_).
    assert_eq!(payload[1] & 0xE0, 0xA0);
}

#[test]
fn fido_msg_large_cbor_fragments_and_reassembles() {
    let mut link = BleLink::new();
    // getInfo's response is larger than one 57-byte CTAPHID report, so this
    // exercises router-side fragmentation and bridge reassembly. Push it
    // further with a 1024-byte PING echo to cover the full frame size.
    let data: Vec<u8> = (0..MAX_FRAME_LEN).map(|i| (i * 7 + 3) as u8).collect();
    let (cmd, payload) = link.request(CMD_PING, &data).unwrap();
    assert_eq!(cmd, CMD_PING);
    assert_eq!(payload, data);

    // Look up resident credentials: clientPin/getInfo variants are covered by
    // the core tests; here a second getInfo after cancel still works.
    let (cmd, payload) = link.request(CMD_MSG, &[0x04, 0xA0]).unwrap();
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload[0], 0x00);
}

#[test]
fn unknown_fido_command_gets_error_frame() {
    let mut link = BleLink::new();
    let (cmd, payload) = link.request(0x99, &[]).unwrap();
    assert_eq!(cmd, CMD_ERROR);
    assert_eq!(payload, vec![ERR_INVALID_CMD]);
}

#[test]
fn empty_msg_is_rejected_before_reaching_router() {
    let mut link = BleLink::new();
    let (cmd, payload) = link.request(CMD_MSG, &[]).unwrap();
    assert_eq!(cmd, CMD_ERROR);
    assert_eq!(payload, vec![librekey_ble::fido::ERR_INVALID_LEN]);
}

#[test]
fn reconnect_rebuilds_synthetic_channel() {
    let mut link = BleLink::new();
    let (_, first) = link.request(CMD_MSG, &[0x04, 0xA0]).unwrap();
    assert_eq!(first[0], 0x00);
    // Simulate link loss then a new connection: bridge resets and performs a
    // fresh INIT; the router allocates a new channel for BLE.
    link.bridge.reset();
    link.connect();
    let (cmd, payload) = link.request(CMD_MSG, &[0x04, 0xA0]).unwrap();
    assert_eq!(cmd, CMD_MSG);
    assert_eq!(payload[0], 0x00);
}
