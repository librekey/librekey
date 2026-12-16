//! The chip-independent CTAP2 authenticator: CTAPHID transport state machine,
//! command dispatch, user-presence pending operations and CTAP2 keepalives.
//!
//! # Driving the authenticator
//!
//! The firmware feeds every 64-byte HID report from the host into
//! [`Authenticator::handle_packet`], calls [`Authenticator::tick`] regularly
//! (every ~10 ms) so user-presence timeouts and keepalives work, and drains
//! outgoing reports with [`Authenticator::next_packet`] into the HID IN
//! endpoint. All methods are non-blocking and single-threaded.

use crate::ctap2;
use crate::ctap2::get_assertion::PendingGetAssertion;
use crate::ctap2::make_credential::PendingMakeCredential;
use crate::error::{CtapError, CtapResult};
use crate::platform::{Platform, Presence};
use crate::state::{MAX_CREDENTIALS, State};
use crate::storage::Storage;

/// CTAPHID report size exchanged over USB HID interrupt endpoints.
pub const HID_PACKET_SIZE: usize = 64;
/// Largest CTAPHID message payload accepted from the host (excluding CID/cmd).
/// Advertised as `maxMsgSize` in getInfo.
pub const MAX_MSG: usize = 1024;
/// Largest CTAPHID response payload produced by the core (status + CBOR).
pub const MAX_TX: usize = 768;
/// Number of simultaneously allocated CTAPHID channels.
pub const MAX_CHANNELS: usize = 4;
/// How long the authenticator waits for a touch before timing out.
pub const UP_TIMEOUT_MS: u64 = 30_000;
/// CTAPHID keepalive (UPNEEDED) cadence while waiting for a touch.
pub const KEEPALIVE_INTERVAL_MS: u64 = 100;

/// CTAPHID broadcast channel ID.
pub const BROADCAST_CID: u32 = 0xFFFF_FFFF;

pub mod hid_cmd {
    pub const PING: u8 = 0x01;
    pub const MSG: u8 = 0x03;
    pub const LOCK: u8 = 0x04;
    pub const INIT: u8 = 0x06;
    pub const WINK: u8 = 0x08;
    pub const CBOR: u8 = 0x10;
    pub const CANCEL: u8 = 0x11;
    pub const KEEPALIVE: u8 = 0x3B;
    pub const ERROR: u8 = 0x3F;
}

pub mod hid_err {
    pub const INVALID_CMD: u8 = 0x01;
    pub const INVALID_PAR: u8 = 0x02;
    pub const INVALID_LEN: u8 = 0x03;
    pub const INVALID_SEQ: u8 = 0x04;
    pub const MSG_TIMEOUT: u8 = 0x05;
    pub const CHANNEL_BUSY: u8 = 0x06;
    pub const INVALID_CHANNEL: u8 = 0x0B;
    pub const OTHER: u8 = 0x7F;
}

/// CTAPHID keepalive status values.
pub mod keepalive_status {
    pub const PROCESSING: u8 = 1;
    pub const UPNEEDED: u8 = 2;
}

/// CTAPHID device capabilities byte (INIT response).
pub const CAPABILITY_CBOR: u8 = 0x04;
/// CTAPHID protocol version (2 = FIDO2).
pub const CTAPHID_PROTOCOL_VERSION: u8 = 0x02;
/// Device version reported in the CTAPHID_INIT response.
pub const DEVICE_VERSION_MAJOR: u8 = 0;
pub const DEVICE_VERSION_MINOR: u8 = 1;
pub const DEVICE_VERSION_BUILD: u8 = 0;

/// Human-visible LED/activity hint for the board layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    Idle,
    WaitingForUser,
    Wink,
}

/// Result of one CTAP2 command: either a response was written or the
/// operation is waiting for user presence.
pub(crate) enum Outcome {
    Done(usize),
    Pending,
}

/// Candidate credentials remembered between getAssertion and getNextAssertion.
#[derive(Clone)]
pub(crate) struct AssertionSet {
    pub rp_id_hash: [u8; 32],
    pub client_data_hash: [u8; 32],
    pub uv: bool,
    pub up: bool,
    pub indices: [u8; MAX_CREDENTIALS],
    pub count: u8,
    pub next: u8,
}

pub(crate) enum Pending {
    MakeCredential {
        cid: u32,
        deadline_ms: u64,
        last_keepalive_ms: u64,
        inner: PendingMakeCredential,
    },
    GetAssertion {
        cid: u32,
        deadline_ms: u64,
        last_keepalive_ms: u64,
        inner: PendingGetAssertion,
    },
    Reset {
        cid: u32,
        deadline_ms: u64,
        last_keepalive_ms: u64,
    },
}

impl Pending {
    pub(crate) fn cid(&self) -> u32 {
        match self {
            Pending::MakeCredential { cid, .. }
            | Pending::GetAssertion { cid, .. }
            | Pending::Reset { cid, .. } => *cid,
        }
    }
}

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

pub struct Authenticator<S: Storage, P: Platform> {
    pub(crate) storage: S,
    pub(crate) platform: P,
    pub(crate) state: State,

    // CTAPHID channel table
    channels: [u32; MAX_CHANNELS],
    channel_rr: usize,
    channel_counter: u32,

    // CTAPHID receive reassembly
    rx: RxState,
    rx_buf: [u8; MAX_MSG],

    // CTAPHID transmit (one message being streamed out)
    tx: TxState,
    tx_buf: [u8; MAX_TX],

    // CTAP2 runtime state (cleared on power cycle / reset)
    pub(crate) key_agreement: Option<[u8; 32]>,
    pub(crate) pin_token: Option<[u8; 32]>,
    pub(crate) pending: Option<Pending>,
    pub(crate) last_assertion: Option<AssertionSet>,

    wink_until_ms: u64,
}

impl<S: Storage, P: Platform> Authenticator<S, P> {
    /// Create the authenticator, loading persisted state from `storage`.
    /// Corrupt or unreadable state falls back to a fresh state.
    pub fn new(mut storage: S, mut platform: P) -> Self {
        let state = State::load(&mut storage).unwrap_or_else(|_| State::fresh());
        let mut seed = [0u8; 4];
        platform.fill_random(&mut seed);
        Self {
            storage,
            platform,
            state,
            channels: [0; MAX_CHANNELS],
            channel_rr: 0,
            channel_counter: u32::from_le_bytes(seed),
            rx: RxState { active: false, cid: 0, cmd: 0, total: 0, got: 0, seq: 0 },
            rx_buf: [0; MAX_MSG],
            tx: TxState { active: false, cid: 0, cmd: 0, len: 0, offset: 0, seq: 0 },
            tx_buf: [0; MAX_TX],
            key_agreement: None,
            pin_token: None,
            pending: None,
            last_assertion: None,
            wink_until_ms: 0,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    pub fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
    }

    /// True while an operation is waiting for the user to touch the device.
    pub fn is_waiting_for_user(&self) -> bool {
        self.pending.is_some()
    }

    /// Activity hint for status LED.
    pub fn activity(&self, now_ms: u64) -> Activity {
        if self.pending.is_some() {
            Activity::WaitingForUser
        } else if now_ms < self.wink_until_ms {
            Activity::Wink
        } else {
            Activity::Idle
        }
    }

    // -- CTAPHID transmit ---------------------------------------------------

    fn queue_tx(&mut self, cid: u32, cmd: u8, payload: &[u8]) -> bool {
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

    fn queue_error(&mut self, cid: u32, code: u8) {
        self.queue_tx(cid, hid_cmd::ERROR, &[code]);
    }

    /// Pop the next 64-byte HID report to send to the host, if any.
    /// Returns `false` when no response is pending.
    pub fn next_packet(&mut self, out: &mut [u8; HID_PACKET_SIZE]) -> bool {
        if !self.tx.active {
            return false;
        }
        out.fill(0);
        let t = &mut self.tx;
        out[0..4].copy_from_slice(&t.cid.to_be_bytes());
        if t.offset == 0 {
            out[4] = t.cmd;
            out[5..7].copy_from_slice(&(t.len as u16).to_be_bytes());
            let n = core::cmp::min(57, t.len);
            out[7..7 + n].copy_from_slice(&self.tx_buf[..n]);
            t.offset = n;
            if n == t.len {
                t.active = false;
            }
        } else {
            out[4] = 0x80 | (t.seq & 0x7f);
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

    // -- CTAPHID receive ----------------------------------------------------

    /// Feed one 64-byte HID report received from the host.
    pub fn handle_packet(&mut self, report: &[u8], now_ms: u64) {
        if report.len() < HID_PACKET_SIZE {
            return;
        }
        let report = &report[..HID_PACKET_SIZE];
        let cid = u32::from_be_bytes([report[0], report[1], report[2], report[3]]);
        if report[4] & 0x80 == 0 {
            // Initialization packet: CID | CMD | BCNT(2) | payload(57)
            let cmd = report[4];
            let bcnt = u16::from_be_bytes([report[5], report[6]]) as usize;
            let payload = &report[7..];
            // A new initialization packet always aborts a partial message.
            self.rx.active = false;
            self.handle_init_packet(cid, cmd, bcnt, payload, now_ms);
        } else {
            // Continuation packet: CID | SEQ(0x80|n) | payload(59)
            let seq = report[4] & 0x7f;
            let payload = &report[5..];
            self.handle_cont_packet(cid, seq, payload, now_ms);
        }
    }

    fn handle_init_packet(
        &mut self,
        cid: u32,
        cmd: u8,
        bcnt: usize,
        payload: &[u8],
        now_ms: u64,
    ) {
        if cmd == hid_cmd::INIT {
            if bcnt != 12 {
                self.queue_error(cid, hid_err::INVALID_LEN);
                return;
            }
            if cid != BROADCAST_CID && !self.channels.contains(&cid) {
                self.queue_error(cid, hid_err::INVALID_CHANNEL);
                return;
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
            resp[16] = CAPABILITY_CBOR;
            self.queue_tx(assigned, hid_cmd::INIT, &resp);
            return;
        }

        // All other commands must use an allocated channel.
        if !self.channels.contains(&cid) {
            self.queue_error(cid, hid_err::INVALID_CHANNEL);
            return;
        }
        if bcnt > MAX_MSG {
            self.queue_error(cid, hid_err::INVALID_LEN);
            return;
        }
        if bcnt <= 57 {
            // Complete message in a single packet.
            let mut msg = [0u8; MAX_MSG];
            msg[..bcnt].copy_from_slice(&payload[..bcnt]);
            self.submit_message(cid, cmd, &msg[..bcnt], now_ms);
        } else {
            if payload.len() < 57 {
                return;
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
        }
    }

    fn handle_cont_packet(&mut self, cid: u32, seq: u8, payload: &[u8], now_ms: u64) {
        if !self.rx.active || self.rx.cid != cid || seq != (self.rx.seq & 0x7f) {
            self.rx.active = false;
            if self.channels.contains(&cid) {
                self.queue_error(cid, hid_err::INVALID_SEQ);
            }
            return;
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
            let mut msg = [0u8; MAX_MSG];
            msg[..len].copy_from_slice(&self.rx_buf[..len]);
            self.submit_message(cid, cmd, &msg[..len], now_ms);
        }
    }

    fn submit_message(&mut self, cid: u32, cmd: u8, payload: &[u8], now_ms: u64) {
        match cmd {
            hid_cmd::PING => {
                self.queue_tx(cid, hid_cmd::PING, payload);
            }
            hid_cmd::CBOR => {
                let mut out = [0u8; MAX_TX];
                match self.dispatch_cbor_payload(cid, payload, &mut out, now_ms) {
                    Ok(Some(len)) => {
                        self.queue_tx(cid, hid_cmd::CBOR, &out[..len]);
                    }
                    Ok(None) => {
                        // Deferred until user presence: the response is queued
                        // later from finish_pending().
                    }
                    Err(e) => {
                        self.queue_error(cid, e.code());
                    }
                }
            }
            hid_cmd::CANCEL => {
                if let Some(p) = self.pending.take() {
                    let pcid = p.cid();
                    self.queue_error(pcid, CtapError::KeepaliveCancel.code());
                }
                // No pending operation: CANCEL is silently ignored.
            }
            hid_cmd::WINK => {
                self.wink_until_ms = now_ms + 2_000;
                self.queue_tx(cid, hid_cmd::WINK, &[]);
            }
            hid_cmd::MSG => {
                // CTAP1/U2F APDUs are not supported; passkeys use CTAPHID_CBOR.
                self.queue_error(cid, hid_err::INVALID_CMD);
            }
            _ => {
                self.queue_error(cid, hid_err::INVALID_CMD);
            }
        }
    }

    /// Dispatch a CTAPHID_CBOR payload: first byte is the CTAP2 command,
    /// remaining bytes are its CBOR parameters. `out` receives the response
    /// payload (0x00 status byte + CBOR).
    fn dispatch_cbor_payload(
        &mut self,
        cid: u32,
        payload: &[u8],
        out: &mut [u8; MAX_TX],
        now_ms: u64,
    ) -> CtapResult<Option<usize>> {
        let (&cmd, params) = payload.split_first().ok_or(CtapError::InvalidLength)?;
        self.dispatch_ctap2(cid, cmd, params, out, now_ms)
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

    // -- Time-driven work ---------------------------------------------------

    /// Advance user-presence polling, timeouts and keepalives. Call from the
    /// main loop every few milliseconds.
    pub fn tick(&mut self, now_ms: u64) {
        if self.pending.is_none() {
            return;
        }
        match self.platform.user_presence() {
            Presence::Present => {
                if let Some(p) = self.pending.take() {
                    self.finish_pending(p);
                }
                return;
            }
            Presence::Canceled => {
                if let Some(p) = self.pending.take() {
                    let cid = p.cid();
                    self.queue_error(cid, CtapError::KeepaliveCancel.code());
                }
                return;
            }
            Presence::Idle => {}
        }

        let mut expired_cid: Option<u32> = None;
        let mut keepalive_cid: Option<u32> = None;
        {
            let p = self.pending.as_mut().expect("checked above");
            let cid = p.cid();
            let (deadline, last_keepalive) = match p {
                Pending::MakeCredential { deadline_ms, last_keepalive_ms, .. }
                | Pending::GetAssertion { deadline_ms, last_keepalive_ms, .. }
                | Pending::Reset { deadline_ms, last_keepalive_ms, .. } => {
                    (*deadline_ms, last_keepalive_ms)
                }
            };
            if now_ms >= deadline {
                expired_cid = Some(cid);
            } else if now_ms >= *last_keepalive + KEEPALIVE_INTERVAL_MS {
                *last_keepalive = now_ms;
                keepalive_cid = Some(cid);
            }
        }
        if let Some(cid) = expired_cid {
            self.pending = None;
            self.queue_error(cid, CtapError::UserActionTimeout.code());
        } else if let Some(cid) = keepalive_cid {
            if !self.tx.active {
                self.queue_tx(cid, hid_cmd::KEEPALIVE, &[keepalive_status::UPNEEDED]);
            }
        }
    }

    fn finish_pending(&mut self, p: Pending) {
        match p {
            Pending::MakeCredential { cid, inner, .. } => {
                let mut out = [0u8; MAX_TX];
                let r = ctap2::make_credential::finish(self, inner, &mut out[1..]);
                self.complete_cbor(cid, &mut out, r);
            }
            Pending::GetAssertion { cid, inner, .. } => {
                let mut out = [0u8; MAX_TX];
                let r = ctap2::get_assertion::finish_first(self, inner, &mut out[1..]);
                self.complete_cbor(cid, &mut out, r);
            }
            Pending::Reset { cid, .. } => {
                let r = self.do_reset();
                let mut out = [0u8; MAX_TX];
                match r {
                    Ok(()) => {
                        out[1] = 0xA0; // empty map
                        self.complete_cbor(cid, &mut out, Ok(1));
                    }
                    Err(e) => self.queue_error(cid, e.code()),
                }
            }
        }
    }

    fn complete_cbor(&mut self, cid: u32, out: &mut [u8; MAX_TX], r: CtapResult<usize>) {
        match r {
            Ok(n) => {
                out[0] = 0x00;
                self.queue_tx(cid, hid_cmd::CBOR, &out[..1 + n]);
            }
            Err(e) => self.queue_error(cid, e.code()),
        }
    }

    fn do_reset(&mut self) -> CtapResult<()> {
        self.storage.wipe().map_err(|e| e.as_ctap())?;
        self.state.clear();
        self.key_agreement = None;
        self.pin_token = None;
        self.last_assertion = None;
        Ok(())
    }
}