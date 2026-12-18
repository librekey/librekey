//! CTAPHID link layer (one per transport) and the multi-transport router.
//!
//! * [`CtapHidLink`] owns the CTAPHID channel table, packet reassembly and
//!   transmission buffer of **one** transport. It answers `INIT`/`PING`
//!   locally, validates channel IDs / lengths / sequence numbers, and hands
//!   complete messages (`CBOR`, `CANCEL`, `WINK`, `MSG`, ...) to the engine.
//! * [`Router`] owns the single [`Authenticator`] engine and the links for
//!   USB and BLE, routes incoming reports to the right link, and drains the
//!   engine's outbox back into the originating link.
//! * NFC carries raw CTAP2 CBOR messages in ISO7816-4 APDUs (no CTAPHID);
//!   [`Router::on_nfc_ctap`] / [`Router::poll_nfc_response`] bridge that
//!   transport without allocating a CTAPHID link.
//!
//! CTAPHID channel IDs are scoped per transport, so a USB response can never
//! be delivered on the BLE link even if the channel IDs collide.

use crate::authenticator::{
    Authenticator, BROADCAST_CID, CTAPHID_PROTOCOL_VERSION, DEVICE_CAPABILITIES,
    DEVICE_VERSION_BUILD, DEVICE_VERSION_MAJOR, DEVICE_VERSION_MINOR, HID_PACKET_SIZE,
    MAX_CHANNELS, MAX_MSG, MAX_TX, hid_cmd, hid_err,
};
use crate::platform::{Platform, TRANSPORT_BLE, TRANSPORT_NFC, TRANSPORT_USB, TransportId};
use crate::storage::Storage;

#[derive(Clone, Copy)]
struct RxState {
    active: bool,
    cid: u32,
    cmd: u8,
    total: usize,
    got: usize,
    seq: u8,
}

#[derive(Clone, Copy)]
struct TxState {
    active: bool,
    cid: u32,
    cmd: u8,
    len: usize,
    offset: usize,
    seq: u8,
}

/// A complete CTAPHID message assembled by a link, waiting for the engine.
#[derive(Clone, Copy)]
pub struct Inbound {
    pub cid: u32,
    pub cmd: u8,
    pub len: usize,
}

pub struct CtapHidLink {
    transport: TransportId,
    channels: [u32; MAX_CHANNELS],
    channel_rr: usize,
    channel_counter: u32,
    rx: RxState,
    rx_buf: [u8; MAX_MSG],
    tx: TxState,
    tx_buf: [u8; MAX_TX],
}

impl CtapHidLink {
    pub fn new(transport: TransportId, seed: u32) -> Self {
        Self {
            transport,
            channels: [0; MAX_CHANNELS],
            channel_rr: 0,
            channel_counter: seed,
            rx: RxState {
                active: false,
                cid: 0,
                cmd: 0,
                total: 0,
                got: 0,
                seq: 0,
            },
            rx_buf: [0; MAX_MSG],
            tx: TxState {
                active: false,
                cid: 0,
                cmd: 0,
                len: 0,
                offset: 0,
                seq: 0,
            },
            tx_buf: [0; MAX_TX],
        }
    }

    pub fn transport(&self) -> TransportId {
        self.transport
    }

    /// Queue a response message (`CBOR`, `WINK`, `ERROR`, ...) for this link.
    #[inline(never)]
    pub fn queue_tx(&mut self, cid: u32, cmd: u8, payload: &[u8]) -> bool {
        if self.tx.active || payload.len() > MAX_TX {
            return false;
        }
        self.tx_buf[..payload.len()].copy_from_slice(payload);
        self.tx = TxState {
            active: true,
            cid,
            cmd,
            len: payload.len(),
            offset: 0,
            seq: 0,
        };
        true
    }

    /// Queue a response whose payload is currently in `rx_buf[..len]`.
    fn queue_tx_from_rx(&mut self, cid: u32, cmd: u8, len: usize) -> bool {
        if self.tx.active || len > MAX_TX {
            return false;
        }
        let Self {
            tx, tx_buf, rx_buf, ..
        } = self;
        tx_buf[..len].copy_from_slice(&rx_buf[..len]);
        *tx = TxState {
            active: true,
            cid,
            cmd,
            len,
            offset: 0,
            seq: 0,
        };
        true
    }

    pub fn queue_error(&mut self, cid: u32, code: u8) -> bool {
        self.queue_tx(cid, hid_cmd::ERROR, &[code])
    }

    /// Pop the next 64-byte report for this transport, if any.
    pub fn next_packet(&mut self, out: &mut [u8; HID_PACKET_SIZE]) -> bool {
        if !self.tx.active {
            return false;
        }
        out.fill(0);
        let t = &mut self.tx;
        out[0..4].copy_from_slice(&t.cid.to_be_bytes());
        if t.offset == 0 {
            // CTAPHID: the initial packet carries the command with bit 7 set.
            out[4] = 0x80 | (t.cmd & 0x7f);
            out[5..7].copy_from_slice(&(t.len as u16).to_be_bytes());
            let n = core::cmp::min(57, t.len);
            out[7..7 + n].copy_from_slice(&self.tx_buf[..n]);
            t.offset = n;
            if n == t.len {
                t.active = false;
            }
        } else {
            // Continuation packets carry a 7-bit sequence number (bit 7 clear).
            out[4] = t.seq & 0x7f;
            let n = core::cmp::min(59, t.len - t.offset);
            out[5..5 + n].copy_from_slice(&self.tx_buf[t.offset..t.offset + n]);
            t.offset += n;
            t.seq = (t.seq + 1) & 0x7f;
            if t.offset >= t.len {
                t.active = false;
            }
        }
        true
    }

    /// Feed one 64-byte report. Returns `Some(Inbound)` when a complete
    /// message is ready; its payload is then available via
    /// [`Self::inbound_payload`] until the next call to `handle_packet`.
    pub fn handle_packet(&mut self, report: &[u8], _now_ms: u64) -> Option<Inbound> {
        if report.len() < HID_PACKET_SIZE {
            return None;
        }
        let report = &report[..HID_PACKET_SIZE];
        let cid = u32::from_be_bytes([report[0], report[1], report[2], report[3]]);
        if report[4] & 0x80 != 0 {
            // Initialization packet: CMD (bit 7 set) | BCNT | payload.
            let cmd = report[4] & 0x7f;
            let bcnt = u16::from_be_bytes([report[5], report[6]]) as usize;
            let payload = &report[7..];
            self.rx.active = false;
            self.handle_init_packet(cid, cmd, bcnt, payload)
        } else {
            // Continuation packet: SEQ (0..=0x7f) | payload.
            let seq = report[4] & 0x7f;
            let payload = &report[5..];
            self.handle_cont_packet(cid, seq, payload)
        }
    }

    pub fn inbound_payload(&self, len: usize) -> &[u8] {
        &self.rx_buf[..len]
    }

    fn handle_init_packet(
        &mut self,
        cid: u32,
        cmd: u8,
        bcnt: usize,
        payload: &[u8],
    ) -> Option<Inbound> {
        if cmd == hid_cmd::INIT {
            // CTAPHID_INIT payload is the 8-byte nonce.
            if bcnt != 8 {
                self.queue_error(cid, hid_err::INVALID_LEN);
                return None;
            }
            if cid != BROADCAST_CID && !self.channels.contains(&cid) {
                self.queue_error(cid, hid_err::INVALID_CHANNEL);
                return None;
            }
            let mut nonce = [0u8; 8];
            nonce.copy_from_slice(&payload[..8]);
            let assigned = if cid == BROADCAST_CID {
                self.alloc_channel()
            } else {
                cid
            };
            let mut resp = [0u8; 17];
            resp[..8].copy_from_slice(&nonce);
            resp[8..12].copy_from_slice(&assigned.to_be_bytes());
            resp[12] = CTAPHID_PROTOCOL_VERSION;
            resp[13] = DEVICE_VERSION_MAJOR;
            resp[14] = DEVICE_VERSION_MINOR;
            resp[15] = DEVICE_VERSION_BUILD;
            resp[16] = DEVICE_CAPABILITIES;
            // CTAP 2.1 §8.2.9.1.3: the reply travels on the channel the INIT
            // was received on — the broadcast channel for a new allocation,
            // the already allocated CID for a re-synchronisation. The newly
            // allocated CID only appears in the payload. Hosts discard frames
            // whose CID differs from the one they are listening on (Chrome,
            // libfido2), so queueing the reply on `assigned` makes the device
            // unreachable for every real client.
            self.queue_tx(cid, hid_cmd::INIT, &resp);
            return None;
        }
        // A CANCEL on an unallocated CID (the broadcast one included) is not
        // an error: the engine ignores it or cancels with it, and a CANCEL is
        // never answered (CTAP 2.1 §11.2.9.1.5).
        if cmd != hid_cmd::CANCEL && !self.channels.contains(&cid) {
            self.queue_error(cid, hid_err::INVALID_CHANNEL);
            return None;
        }
        if bcnt > MAX_MSG {
            self.queue_error(cid, hid_err::INVALID_LEN);
            return None;
        }
        if cmd == hid_cmd::PING {
            // PING is echoed by the link itself, no engine involvement.
            if bcnt <= 57 {
                self.queue_tx(cid, hid_cmd::PING, &payload[..bcnt]);
                return None;
            }
            self.rx_buf[..57].copy_from_slice(&payload[..57]);
            self.rx = RxState {
                active: true,
                cid,
                cmd,
                total: bcnt,
                got: 57,
                seq: 0,
            };
            return None;
        }
        if bcnt <= 57 {
            self.rx_buf[..bcnt].copy_from_slice(&payload[..bcnt]);
            return Some(Inbound {
                cid,
                cmd,
                len: bcnt,
            });
        }
        if payload.len() < 57 {
            return None;
        }
        self.rx_buf[..57].copy_from_slice(&payload[..57]);
        self.rx = RxState {
            active: true,
            cid,
            cmd,
            total: bcnt,
            got: 57,
            seq: 0,
        };
        None
    }

    fn handle_cont_packet(&mut self, cid: u32, seq: u8, payload: &[u8]) -> Option<Inbound> {
        if !self.rx.active || self.rx.cid != cid || seq != (self.rx.seq & 0x7f) {
            self.rx.active = false;
            if self.channels.contains(&cid) {
                self.queue_error(cid, hid_err::INVALID_SEQ);
            }
            return None;
        }
        let need = self.rx.total - self.rx.got;
        let n = core::cmp::min(need, payload.len());
        self.rx_buf[self.rx.got..self.rx.got + n].copy_from_slice(&payload[..n]);
        self.rx.got += n;
        self.rx.seq = (self.rx.seq + 1) & 0x7f;
        if self.rx.got >= self.rx.total {
            let cid = self.rx.cid;
            let cmd = self.rx.cmd;
            let len = self.rx.total;
            self.rx.active = false;
            if cmd == hid_cmd::PING {
                // Echo the fully reassembled PING payload directly from the
                // receive buffer (avoids a 1 KiB stack temporary).
                self.queue_tx_from_rx(cid, hid_cmd::PING, len);
                return None;
            }
            return Some(Inbound { cid, cmd, len });
        }
        None
    }

    fn alloc_channel(&mut self) -> u32 {
        let idx = self.channel_rr % MAX_CHANNELS;
        self.channel_rr = self.channel_rr.wrapping_add(1);
        loop {
            self.channel_counter = self.channel_counter.wrapping_add(0x9E37_79B9);
            let cid = self.channel_counter | 0x1000_0000;
            if cid != BROADCAST_CID && !self.channels.contains(&cid) {
                self.channels[idx] = cid;
                return cid;
            }
        }
    }
}

const LINK_COUNT: usize = 2;
/// NFC has no CTAPHID channel; responses are stored under this private id.
const NFC_CHANNEL_ID: u32 = 0;

fn link_index(t: TransportId) -> Option<usize> {
    match t {
        TransportId::Usb => Some(0),
        TransportId::Ble => Some(1),
        TransportId::Nfc | TransportId::Other(_) => None,
    }
}

/// Multi-transport router: one CTAP2 engine, and a CTAPHID link only for the
/// transports the platform advertises (USB-only boards do not allocate the
/// BLE link's buffers, and vice versa).
pub struct Router<S: Storage, P: Platform> {
    engine: Authenticator<S, P>,
    links: [Option<CtapHidLink>; LINK_COUNT],
}

impl<S: Storage, P: Platform> Router<S, P> {
    pub fn new(storage: S, platform: P) -> Self {
        let mut engine = Authenticator::new(storage, platform);
        let mut mask = engine.platform_ref().transport_mask();
        if mask & (TRANSPORT_USB | TRANSPORT_BLE | TRANSPORT_NFC) == 0 {
            // Platforms that predate masks or report only unknown transports
            // default to USB, matching getInfo's fallback.
            mask |= TRANSPORT_USB;
        }
        let mut seeds = [0u8; 8];
        engine.platform_mut().fill_random(&mut seeds);
        let mut links: [Option<CtapHidLink>; LINK_COUNT] = [const { None }; LINK_COUNT];
        if mask & TRANSPORT_USB != 0 {
            links[0] = Some(CtapHidLink::new(
                TransportId::Usb,
                u32::from_le_bytes([seeds[0], seeds[1], seeds[2], seeds[3]]),
            ));
        }
        if mask & TRANSPORT_BLE != 0 {
            links[1] = Some(CtapHidLink::new(
                TransportId::Ble,
                u32::from_le_bytes([seeds[4], seeds[5], seeds[6], seeds[7]]),
            ));
        }
        Self { engine, links }
    }

    pub fn engine(&self) -> &Authenticator<S, P> {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut Authenticator<S, P> {
        &mut self.engine
    }

    pub fn link_mut(&mut self, transport: TransportId) -> Option<&mut CtapHidLink> {
        link_index(transport).and_then(|i| self.links[i].as_mut())
    }

    /// Feed one 64-byte report from `transport`.
    pub fn on_report(&mut self, transport: TransportId, report: &[u8], now_ms: u64) {
        let Self { engine, links } = self;
        let Some(link) = link_index(transport).and_then(|i| links[i].as_mut()) else {
            return;
        };
        if let Some(inbound) = link.handle_packet(report, now_ms) {
            engine.handle_message(
                transport,
                inbound.cid,
                inbound.cmd,
                link.inbound_payload(inbound.len),
                now_ms,
            );
        }
        Self::drain(engine, links);
    }

    /// Pop the next 64-byte report to send on `transport`, if any.
    pub fn next_packet(&mut self, transport: TransportId, out: &mut [u8; HID_PACKET_SIZE]) -> bool {
        match link_index(transport).and_then(|i| self.links[i].as_mut()) {
            Some(link) => link.next_packet(out),
            None => false,
        }
    }

    /// Feed one raw CTAP2 CBOR message (command byte + CBOR) received over
    /// NFC. The response is not sent anywhere yet: collect it with
    /// [`Self::poll_nfc_response`] once ready (usually immediately; async
    /// operations wait for `confirm`/timeout and are reported via
    /// `NFCCTAP_GETRESPONSE` by the NFC layer).
    ///
    /// A touch on the NFC reader is itself the user-presence gesture, so
    /// call [`Self::note_nfc_tap`] when the applet is selected or the target
    /// is activated.
    pub fn on_nfc_ctap(&mut self, payload: &[u8], now_ms: u64) {
        self.engine.handle_message(
            TransportId::Nfc,
            NFC_CHANNEL_ID,
            hid_cmd::CBOR,
            payload,
            now_ms,
        );
        let _ = self.engine.try_nfc_confirm(now_ms);
        let Self { engine, links } = self;
        Self::drain(engine, links);
    }

    /// Record an NFC tap (`nfcUserPresent`, valid for 120 s).
    pub fn note_nfc_tap(&mut self, now_ms: u64) {
        self.engine.note_nfc_tap(now_ms);
    }

    /// Pop the CTAP2 response (`CTAP status || CBOR`) for the most recent
    /// NFC request, if ready. Returns the number of bytes written to `out`.
    pub fn poll_nfc_response(&mut self, out: &mut [u8]) -> Option<usize> {
        let mut got = None;
        let Self { engine, links } = self;
        engine.flush_outbox(|transport, cid, cmd, payload| {
            if transport == TransportId::Nfc {
                // Only CBOR responses belong on the NFC wire; stray CTAPHID
                // messages are dropped. Keep queued if the caller buffer is
                // too small so no response is silently lost.
                if cmd != hid_cmd::CBOR {
                    return true;
                }
                if payload.len() > out.len() {
                    return false;
                }
                out[..payload.len()].copy_from_slice(payload);
                got = Some(payload.len());
                true
            } else {
                match link_index(transport).and_then(|i| links[i].as_mut()) {
                    None => true,
                    Some(link) => link.queue_tx(cid, cmd, payload),
                }
            }
        });
        got
    }

    /// Abort a pending NFC operation and discard its queued responses
    /// (field released / applet deselected).
    pub fn cancel_nfc(&mut self) {
        self.engine.cancel_transport(TransportId::Nfc);
        self.engine.drop_outgoing(TransportId::Nfc);
    }

    /// Periodically poll the user, drive timeouts / keepalives and flush the
    /// engine outbox into the links. Call every few milliseconds.
    ///
    /// When no CTAP operation is pending the engine does not poll the
    /// platform, so the router polls it here: boards use this to service
    /// local UI (settings menu, keypad scanning, toast expiry). Any event
    /// returned in the idle state is ignored.
    #[inline(never)]
    pub fn tick(&mut self, now_ms: u64) {
        if self.engine.is_waiting_for_user() {
            self.engine.tick(now_ms);
        } else {
            let _ = self.engine.platform_mut().poll_user();
        }
        let Self { engine, links } = self;
        Self::drain(engine, links);
    }

    fn drain(engine: &mut Authenticator<S, P>, links: &mut [Option<CtapHidLink>; LINK_COUNT]) {
        engine.flush_outbox(|transport, cid, cmd, payload| {
            if transport == TransportId::Nfc {
                // Keep NFC responses queued until `poll_nfc_response` picks
                // them up; `tick` must not drop them.
                return false;
            }
            match link_index(transport).and_then(|i| links[i].as_mut()) {
                // No link for this transport (e.g. `Other`, or a transport the
                // platform does not advertise): drop instead of misrouting.
                None => true,
                Some(link) => link.queue_tx(cid, cmd, payload),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn init_packet(cid: u32, nonce: [u8; 8]) -> [u8; HID_PACKET_SIZE] {
        let mut packet = [0u8; HID_PACKET_SIZE];
        packet[..4].copy_from_slice(&cid.to_be_bytes());
        packet[4] = 0x80 | hid_cmd::INIT;
        packet[5..7].copy_from_slice(&8u16.to_be_bytes());
        packet[7..15].copy_from_slice(&nonce);
        packet
    }

    /// The 17-byte INIT reply payload carried by the single queued packet.
    fn take_init_reply(link: &mut CtapHidLink) -> ([u8; 4], [u8; 17]) {
        let mut packet = [0u8; HID_PACKET_SIZE];
        assert!(link.next_packet(&mut packet), "INIT must be answered");
        assert_eq!(packet[4], 0x80 | hid_cmd::INIT);
        assert_eq!(&packet[5..7], &17u16.to_be_bytes());
        let mut rest = [0u8; HID_PACKET_SIZE];
        assert!(!link.next_packet(&mut rest), "exactly one packet is queued");
        let mut payload = [0u8; 17];
        payload.copy_from_slice(&packet[7..24]);
        let mut cid = [0u8; 4];
        cid.copy_from_slice(&packet[..4]);
        (cid, payload)
    }

    fn allocated_cid(payload: &[u8; 17]) -> u32 {
        u32::from_be_bytes([payload[8], payload[9], payload[10], payload[11]])
    }

    /// CTAP 2.1 §8.2.9.1.3: an INIT that allocates a channel is sent on the
    /// broadcast channel and "the device then responds with the newly
    /// allocated channel in the response, using the broadcast channel". Hosts
    /// drop frames whose CID is not the one they are listening on (Chrome's
    /// `ParseInitReply`, libfido2's `rx_preamble`), so a reply queued on the
    /// new CID makes the device unreachable for every real client.
    #[test]
    fn init_reply_travels_on_the_broadcast_channel() {
        let mut link = CtapHidLink::new(TransportId::Usb, 7);
        let nonce = [0x11u8; 8];
        assert!(link.handle_packet(&init_packet(BROADCAST_CID, nonce), 0).is_none());

        let (reply_cid, reply) = take_init_reply(&mut link);
        assert_eq!(reply_cid, BROADCAST_CID.to_be_bytes());
        assert_eq!(&reply[..8], &nonce, "the nonce is echoed");
        let cid = allocated_cid(&reply);
        assert_ne!(cid, BROADCAST_CID, "a fresh channel is allocated");
        assert_eq!(reply[12], CTAPHID_PROTOCOL_VERSION);
        assert_eq!(reply[16], DEVICE_CAPABILITIES);

        // The channel named in the payload is the one that now carries traffic.
        let mut cbor = [0u8; HID_PACKET_SIZE];
        cbor[..4].copy_from_slice(&cid.to_be_bytes());
        cbor[4] = 0x80 | hid_cmd::CBOR;
        cbor[5..7].copy_from_slice(&1u16.to_be_bytes());
        cbor[7] = crate::ctap2::CMD_GET_INFO;
        let inbound = link.handle_packet(&cbor, 1).expect("the allocated CID is accepted");
        assert_eq!((inbound.cid, inbound.cmd, inbound.len), (cid, hid_cmd::CBOR, 1));
    }

    /// An INIT sent on an allocated CID re-synchronises that channel: the
    /// reply comes back on the same CID and the channel ID is kept.
    #[test]
    fn init_on_an_allocated_channel_resynchronises_that_channel() {
        let mut link = CtapHidLink::new(TransportId::Usb, 9);
        assert!(link.handle_packet(&init_packet(BROADCAST_CID, [1; 8]), 0).is_none());
        let (_, first) = take_init_reply(&mut link);
        let cid = allocated_cid(&first);

        assert!(link.handle_packet(&init_packet(cid, [2; 8]), 5).is_none());
        let (reply_cid, reply) = take_init_reply(&mut link);
        assert_eq!(reply_cid, cid.to_be_bytes());
        assert_eq!(&reply[..8], &[2u8; 8]);
        assert_eq!(allocated_cid(&reply), cid, "the channel is kept");

        let mut ping = [0u8; HID_PACKET_SIZE];
        ping[..4].copy_from_slice(&cid.to_be_bytes());
        ping[4] = 0x80 | hid_cmd::PING;
        ping[5..7].copy_from_slice(&3u16.to_be_bytes());
        ping[7..10].copy_from_slice(b"ok?");
        assert!(link.handle_packet(&ping, 6).is_none());
        let mut echoed = [0u8; HID_PACKET_SIZE];
        assert!(link.next_packet(&mut echoed));
        assert_eq!(&echoed[..4], &cid.to_be_bytes());
        assert_eq!(&echoed[7..10], b"ok?");
    }

    /// An INIT on a CID the link never allocated is still a protocol error.
    #[test]
    fn init_on_an_unknown_channel_is_rejected() {
        let mut link = CtapHidLink::new(TransportId::Usb, 11);
        assert!(link.handle_packet(&init_packet(0x1234_5678, [3; 8]), 0).is_none());
        let mut packet = [0u8; HID_PACKET_SIZE];
        assert!(link.next_packet(&mut packet));
        assert_eq!(packet[4], 0x80 | hid_cmd::ERROR);
        assert_eq!(&packet[..4], &0x1234_5678u32.to_be_bytes());
        assert_eq!(packet[7], hid_err::INVALID_CHANNEL);
    }
}
