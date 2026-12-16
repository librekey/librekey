//! The chip-independent CTAP2 engine: command dispatch, deferred user
//! confirmation / onboard PIN pending operations and CTAP2 keepalives.
//!
//! User interaction happens through [`Platform::set_prompt`] +
//! [`Platform::poll_user`]: whenever the engine starts waiting for the user it
//! records a [`Pending`] operation, sends a [`Prompt`], and `tick()` polls
//! semantic [`UserEvent`]s until the user confirms, denies, cancels, enters a
//! PIN, or the 30 s timeout fires.

use crate::ctap2;
use crate::ctap2::get_assertion::PendingGetAssertion;
use crate::ctap2::make_credential::PendingMakeCredential;
use crate::error::{CtapError, CtapResult};
use crate::platform::{
    PinBuffer, PinInput, PinPurpose, Platform, Prompt, TransportId, UserEvent,
};
pub use crate::platform::Operation;
use crate::state::{
    MAX_CREDENTIALS, MAX_PIN_RETRIES, State, UV_MODE_CLIENT_PIN, UV_MODE_INTERNAL_PIN,
};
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
/// How long the authenticator waits for a touch or PIN entry before timing out.
pub const UP_TIMEOUT_MS: u64 = 30_000;
/// CTAPHID keepalive (UPNEEDED) cadence while waiting for the user.
pub const KEEPALIVE_INTERVAL_MS: u64 = 100;

/// Minimum onboard PIN length.
pub const MIN_PIN_LEN: u8 = 4;
/// Maximum onboard PIN length (CTAP2 limit).
pub const MAX_PIN_LEN: u8 = 63;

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
/// operation is waiting for the user.
pub(crate) enum Outcome {
    Done(usize),
    Pending,
}

/// Candidate credentials remembered between getAssertion and getNextAssertion.
#[derive(Clone)]
pub(crate) struct AssertionSet {
    pub rp_id_hash: [u8; 32],
    pub rp_id_len: u8,
    pub rp_id: [u8; 64],
    pub client_data_hash: [u8; 32],
    pub uv: bool,
    pub up: bool,
    pub indices: [u8; MAX_CREDENTIALS],
    pub count: u8,
    pub next: u8,
}

/// Where a pending operation came from so the response goes back to the same
/// transport / CTAPHID channel.
#[derive(Clone, Copy)]
pub(crate) struct Origin {
    pub cid: u32,
    pub transport: TransportId,
}

pub(crate) enum Pending {
    MakeCredential {
        origin: Origin,
        deadline_ms: u64,
        last_keepalive_ms: u64,
        inner: PendingMakeCredential,
    },
    GetAssertion {
        origin: Origin,
        deadline_ms: u64,
        last_keepalive_ms: u64,
        inner: PendingGetAssertion,
    },
    Reset {
        origin: Origin,
        deadline_ms: u64,
        last_keepalive_ms: u64,
    },
    /// Waiting for onboard PIN entry (internal UV mode or local menu).
    Uv {
        origin: Origin,
        deadline_ms: u64,
        last_keepalive_ms: u64,
        stage: PinStage,
        resume: UvResume,
    },
}

/// State of the onboard PIN interaction.
pub(crate) enum PinStage {
    Verify,
    SetFirst,
    SetFirstConfirm(PinBuffer),
    ChangeOld,
    ChangeNew,
    ChangeNewConfirm(PinBuffer),
}

/// What to do after the onboard PIN succeeded.
pub(crate) enum UvResume {
    /// Local menu workflow: nothing protocol-level to resume.
    None,
    MakeCredential(PendingMakeCredential),
    GetAssertion { set: AssertionSet, up_req: bool },
}

impl Pending {
    pub(crate) fn origin(&self) -> Origin {
        match self {
            Pending::MakeCredential { origin, .. }
            | Pending::GetAssertion { origin, .. }
            | Pending::Reset { origin, .. }
            | Pending::Uv { origin, .. } => *origin,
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
    tx_transport: TransportId,

    // CTAP2 runtime state (cleared on power cycle / reset)
    pub(crate) key_agreement: Option<[u8; 32]>,
    pub(crate) pin_token: Option<[u8; 32]>,
    pub(crate) pending: Option<Pending>,
    pub(crate) last_assertion: Option<AssertionSet>,

    /// Result of a local-menu PIN change once it finishes.
    local_change_result: Option<CtapResult<()>>,
    /// Consecutive explicit denials per transport (anti-hammering cooldown).
    deny_streak: [u8; 3],
    cooldown_until_ms: [u64; 3],

    wink_until_ms: u64,
}

fn transport_index(t: TransportId) -> usize {
    match t {
        TransportId::Usb => 0,
        TransportId::Ble => 1,
        TransportId::Other(_) => 2,
    }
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
            tx_transport: TransportId::Usb,
            key_agreement: None,
            pin_token: None,
            pending: None,
            last_assertion: None,
            local_change_result: None,
            deny_streak: [0; 3],
            cooldown_until_ms: [0; 3],
            wink_until_ms: 0,
        }
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }

    pub fn storage_mut(&mut self) -> &mut S {
        &mut self.storage
    }

    pub fn platform_ref(&self) -> &P {
        &self.platform
    }

    pub fn platform_mut(&mut self) -> &mut P {
        &mut self.platform
    }

    /// Persist the current state snapshot.
    pub fn commit_state(&mut self) -> CtapResult<()> {
        self.state.commit(&mut self.storage).map_err(|e| e.as_ctap())
    }

    /// Select the UV entry mode and persist it.
    ///
    /// * `false` — clientPIN only (host collects the PIN; default).
    /// * `true` — onboard PIN (`getInfo` advertises `uv=true`,
    ///   `clientPin=false`; `authenticatorClientPIN` is rejected).
    pub fn set_uv_mode(&mut self, internal_pin: bool) -> CtapResult<()> {
        let mode = if internal_pin { UV_MODE_INTERNAL_PIN } else { UV_MODE_CLIENT_PIN };
        if self.state.uv_mode == mode {
            return Ok(());
        }
        let old = self.state.uv_mode;
        self.state.uv_mode = mode;
        if let Err(e) = self.state.commit(&mut self.storage) {
            self.state.uv_mode = old;
            return Err(e.as_ctap());
        }
        // Switching modes invalidates protocol-issued PIN tokens.
        self.pin_token = None;
        Ok(())
    }

    /// Start the local-menu "change PIN" workflow. Progress is reported via
    /// [`Prompt::Pin`]; the final outcome is read with
    /// [`Self::take_change_pin_result`].
    pub fn start_change_pin(&mut self, now_ms: u64) -> CtapResult<()> {
        if self.pending.is_some() {
            return Err(CtapError::OperationPending);
        }
        if !self.state.uv_internal() {
            return Err(CtapError::UnsupportedOption);
        }
        if !self.state.pin_set {
            return Err(CtapError::PinNotSet);
        }
        if self.state.pin_retries == 0 {
            return Err(CtapError::PinBlocked);
        }
        self.local_change_result = None;
        let origin = Origin { cid: 0, transport: TransportId::Usb };
        self.enter_uv(origin, now_ms, PinStage::ChangeOld, UvResume::None);
        Ok(())
    }

    /// Outcome of the most recent local PIN change, once finished.
    pub fn take_change_pin_result(&mut self) -> Option<CtapResult<()>> {
        self.local_change_result.take()
    }

    /// True while an operation is waiting for the user.
    pub fn is_waiting_for_user(&self) -> bool {
        self.pending.is_some()
    }

    /// Engine-side pending operation activity (prefer [`crate::ui::render`]
    /// for LED patterns; this is a coarse hint).
    pub fn activity(&self, now_ms: u64) -> Activity {
        if self.pending.is_some() {
            Activity::WaitingForUser
        } else if now_ms < self.wink_until_ms {
            Activity::Wink
        } else {
            Activity::Idle
        }
    }

    // -- Prompt helpers -----------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn enter_touch(
        &mut self,
        pending: Pending,
        operation: Operation,
        rp_id: Option<&str>,
        user_name: Option<&str>,
        transport: TransportId,
    ) {
        self.pending = Some(pending);
        self.platform.set_prompt(Prompt::Touch { operation, rp_id, user_name, transport });
    }

    pub(crate) fn enter_uv(
        &mut self,
        origin: Origin,
        now_ms: u64,
        stage: PinStage,
        resume: UvResume,
    ) {
        let purpose = match stage {
            PinStage::Verify => PinPurpose::Verify,
            PinStage::SetFirst => PinPurpose::SetFirst,
            PinStage::SetFirstConfirm(_) => PinPurpose::ConfirmNew,
            PinStage::ChangeOld => PinPurpose::ChangeOld,
            PinStage::ChangeNew => PinPurpose::ChangeNew,
            PinStage::ChangeNewConfirm(_) => PinPurpose::ChangeNewConfirm,
        };
        self.set_pin_prompt(purpose, origin.transport);
        self.pending = Some(Pending::Uv {
            origin,
            deadline_ms: now_ms + UP_TIMEOUT_MS,
            last_keepalive_ms: now_ms,
            stage,
            resume,
        });
    }

    fn set_pin_prompt(&mut self, purpose: PinPurpose, transport: TransportId) {
        self.platform.set_prompt(Prompt::Pin {
            purpose,
            retries_left: self.state.pin_retries,
            min_len: MIN_PIN_LEN,
            max_len: MAX_PIN_LEN,
            transport,
        });
    }

    fn clear_prompt(&mut self) {
        self.platform.set_prompt(Prompt::None);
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

    /// Feed one 64-byte HID report received from the USB transport.
    pub fn handle_packet(&mut self, report: &[u8], now_ms: u64) {
        self.handle_packet_from(TransportId::Usb, report, now_ms);
    }

    /// Feed one 64-byte report from the given transport.
    pub fn handle_packet_from(&mut self, transport: TransportId, report: &[u8], now_ms: u64) {
        if report.len() < HID_PACKET_SIZE {
            return;
        }
        self.tx_transport = transport;
        let report = &report[..HID_PACKET_SIZE];
        let cid = u32::from_be_bytes([report[0], report[1], report[2], report[3]]);
        if report[4] & 0x80 == 0 {
            // Initialization packet: CID | CMD | BCNT(2) | payload(57)
            let cmd = report[4];
            let bcnt = u16::from_be_bytes([report[5], report[6]]) as usize;
            let payload = &report[7..];
            // A new initialization packet always aborts a partial message.
            self.rx.active = false;
            self.handle_init_packet(transport, cid, cmd, bcnt, payload, now_ms);
        } else {
            // Continuation packet: CID | SEQ(0x80|n) | payload(59)
            let seq = report[4] & 0x7f;
            let payload = &report[5..];
            self.handle_cont_packet(transport, cid, seq, payload, now_ms);
        }
    }

    fn handle_init_packet(
        &mut self,
        transport: TransportId,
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
            self.submit_message(transport, cid, cmd, &msg[..bcnt], now_ms);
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

    fn handle_cont_packet(
        &mut self,
        transport: TransportId,
        cid: u32,
        seq: u8,
        payload: &[u8],
        now_ms: u64,
    ) {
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
            self.submit_message(transport, cid, cmd, &msg[..len], now_ms);
        }
    }

    fn submit_message(
        &mut self,
        transport: TransportId,
        cid: u32,
        cmd: u8,
        payload: &[u8],
        now_ms: u64,
    ) {
        match cmd {
            hid_cmd::PING => {
                self.queue_tx(cid, hid_cmd::PING, payload);
            }
            hid_cmd::CBOR => {
                let mut out = [0u8; MAX_TX];
                match self.dispatch_cbor_payload(transport, cid, payload, &mut out, now_ms) {
                    Ok(Some(len)) => {
                        self.queue_tx(cid, hid_cmd::CBOR, &out[..len]);
                    }
                    Ok(None) => {
                        // Deferred until user confirmation: the response is
                        // queued later from finish_pending().
                    }
                    Err(e) => {
                        self.queue_error(cid, e.code());
                    }
                }
            }
            hid_cmd::CANCEL => {
                if let Some(p) = self.pending.take() {
                    let origin = p.origin();
                    self.clear_prompt();
                    self.queue_error(origin.cid, CtapError::KeepaliveCancel.code());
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
        transport: TransportId,
        cid: u32,
        payload: &[u8],
        out: &mut [u8; MAX_TX],
        now_ms: u64,
    ) -> CtapResult<Option<usize>> {
        let (&cmd, params) = payload.split_first().ok_or(CtapError::InvalidLength)?;
        self.dispatch_ctap2(Origin { cid, transport }, cmd, params, out, now_ms)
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

    /// Advance user polling, timeouts and keepalives. Call from the main loop
    /// every few milliseconds.
    pub fn tick(&mut self, now_ms: u64) {
        if self.pending.is_none() {
            return;
        }
        let event = self.platform.poll_user();
        match event {
            UserEvent::None => {}
            UserEvent::Confirm => {
                self.handle_confirm(now_ms);
                return;
            }
            UserEvent::Deny => {
                self.handle_deny(now_ms);
                return;
            }
            UserEvent::Cancel => {
                if let Some(p) = self.pending.take() {
                    let origin = p.origin();
                    self.clear_prompt();
                    self.queue_error(origin.cid, CtapError::KeepaliveCancel.code());
                }
                return;
            }
            UserEvent::Pin(input) => {
                self.handle_pin_event(input, now_ms);
                return;
            }
        }
        // Deadlines, keepalives.
        let mut expired: Option<Origin> = None;
        let mut keepalive: Option<Origin> = None;
        {
            let p = self.pending.as_mut().expect("checked above");
            let origin = p.origin();
            let (deadline, last_keepalive) = match p {
                Pending::MakeCredential { deadline_ms, last_keepalive_ms, .. }
                | Pending::GetAssertion { deadline_ms, last_keepalive_ms, .. }
                | Pending::Reset { deadline_ms, last_keepalive_ms, .. }
                | Pending::Uv { deadline_ms, last_keepalive_ms, .. } => {
                    (*deadline_ms, last_keepalive_ms)
                }
            };
            if now_ms >= deadline {
                expired = Some(origin);
            } else if now_ms >= *last_keepalive + KEEPALIVE_INTERVAL_MS {
                *last_keepalive = now_ms;
                keepalive = Some(origin);
            }
        }
        if let Some(origin) = expired {
            self.pending = None;
            self.clear_prompt();
            self.queue_error(origin.cid, CtapError::UserActionTimeout.code());
        } else if let Some(origin) = keepalive {
            if !self.tx.active {
                self.queue_tx(origin.cid, hid_cmd::KEEPALIVE, &[keepalive_status::UPNEEDED]);
            }
        }
    }

    fn handle_confirm(&mut self, now_ms: u64) {
        match self.pending.as_ref() {
            Some(Pending::Uv { .. }) => {
                // A confirm key press does not answer a PIN prompt.
                return;
            }
            Some(_) => {}
            None => return,
        }
        // Anti-hammering cooldown after repeated explicit denials.
        let idx = transport_index(self.pending.as_ref().unwrap().origin().transport);
        if now_ms < self.cooldown_until_ms[idx] {
            return;
        }
        self.deny_streak[idx] = 0;
        let p = self.pending.take().unwrap();
        self.clear_prompt();
        self.finish_pending(p);
    }

    fn handle_deny(&mut self, now_ms: u64) {
        let Some(p) = self.pending.take() else {
            return;
        };
        let origin = p.origin();
        self.clear_prompt();
        if matches!(p, Pending::Uv { .. }) {
            // Denying during PIN entry aborts the command.
            if origin.cid != 0 {
                self.queue_error(origin.cid, CtapError::KeepaliveCancel.code());
            } else {
                self.local_change_result = Some(Err(CtapError::KeepaliveCancel));
            }
            return;
        }
        let idx = transport_index(origin.transport);
        self.deny_streak[idx] = self.deny_streak[idx].saturating_add(1);
        if self.deny_streak[idx] >= 3 {
            self.deny_streak[idx] = 0;
            self.cooldown_until_ms[idx] = now_ms + 1_000;
        }
        self.queue_error(origin.cid, CtapError::OperationDenied.code());
    }

    fn handle_pin_event(&mut self, input: PinInput, now_ms: u64) {
        let is_pin_pending = matches!(self.pending, Some(Pending::Uv { .. }));
        if !is_pin_pending {
            return;
        }
        let Some(Pending::Uv { origin, stage, resume, .. }) = self.pending.take() else {
            return;
        };

        let pin = match input {
            PinInput::Cancel => {
                self.clear_prompt();
                if origin.cid != 0 {
                    self.queue_error(origin.cid, CtapError::KeepaliveCancel.code());
                } else {
                    self.local_change_result = Some(Err(CtapError::KeepaliveCancel));
                }
                return;
            }
            PinInput::Entered(pin) => pin,
        };

        let len = pin.len();
        if len < MIN_PIN_LEN as usize || len > MAX_PIN_LEN as usize {
            self.clear_prompt();
            self.queue_error(origin.cid, CtapError::PinPolicyViolation.code());
            return;
        }

        match stage {
            PinStage::Verify => {
                if self.pin_matches(&pin) {
                    if let Err(e) = self.pin_success_persist() {
                        self.clear_prompt();
                        self.queue_error(origin.cid, e.code());
                        return;
                    }
                    self.resume_after_uv(origin, resume, now_ms);
                } else {
                    let err = self.pin_fail_persist();
                    self.clear_prompt();
                    self.queue_error(origin.cid, err.code());
                }
            }
            PinStage::SetFirst => {
                let first = PinBuffer::new(pin.as_bytes()).unwrap();
                self.set_pin_prompt(PinPurpose::ConfirmNew, origin.transport);
                self.pending = Some(Pending::Uv {
                    origin,
                    deadline_ms: now_ms + UP_TIMEOUT_MS,
                    last_keepalive_ms: now_ms,
                    stage: PinStage::SetFirstConfirm(first),
                    resume,
                });
            }
            PinStage::SetFirstConfirm(first) => {
                if first.as_bytes() == pin.as_bytes() {
                    if let Err(e) = self.pin_store_new(&pin) {
                        self.clear_prompt();
                        self.queue_error(origin.cid, e.code());
                        return;
                    }
                    self.resume_after_uv(origin, resume, now_ms);
                } else {
                    // Mismatch: start over without consuming retries.
                    self.set_pin_prompt(PinPurpose::SetFirst, origin.transport);
                    self.pending = Some(Pending::Uv {
                        origin,
                        deadline_ms: now_ms + UP_TIMEOUT_MS,
                        last_keepalive_ms: now_ms,
                        stage: PinStage::SetFirst,
                        resume,
                    });
                }
            }
            PinStage::ChangeOld => {
                if self.pin_matches(&pin) {
                    if let Err(e) = self.pin_success_persist() {
                        self.clear_prompt();
                        self.local_change_result = Some(Err(e));
                        return;
                    }
                    self.set_pin_prompt(PinPurpose::ChangeNew, origin.transport);
                    self.pending = Some(Pending::Uv {
                        origin,
                        deadline_ms: now_ms + UP_TIMEOUT_MS,
                        last_keepalive_ms: now_ms,
                        stage: PinStage::ChangeNew,
                        resume,
                    });
                } else {
                    let err = self.pin_fail_persist();
                    self.clear_prompt();
                    self.local_change_result = Some(Err(err));
                    if origin.cid != 0 {
                        self.queue_error(origin.cid, err.code());
                    }
                }
            }
            PinStage::ChangeNew => {
                let first = PinBuffer::new(pin.as_bytes()).unwrap();
                self.set_pin_prompt(PinPurpose::ChangeNewConfirm, origin.transport);
                self.pending = Some(Pending::Uv {
                    origin,
                    deadline_ms: now_ms + UP_TIMEOUT_MS,
                    last_keepalive_ms: now_ms,
                    stage: PinStage::ChangeNewConfirm(first),
                    resume,
                });
            }
            PinStage::ChangeNewConfirm(first) => {
                if first.as_bytes() == pin.as_bytes() {
                    let r = self.pin_store_new(&pin);
                    self.clear_prompt();
                    self.local_change_result = Some(r);
                } else {
                    self.set_pin_prompt(PinPurpose::ChangeNew, origin.transport);
                    self.pending = Some(Pending::Uv {
                        origin,
                        deadline_ms: now_ms + UP_TIMEOUT_MS,
                        last_keepalive_ms: now_ms,
                        stage: PinStage::ChangeNew,
                        resume,
                    });
                }
            }
        }
    }

    fn pin_matches(&self, pin: &PinBuffer) -> bool {
        let h = crate::ctap2::client_pin::pin_hash(pin.as_bytes());
        crate::crypto::ct_eq(&h, &self.state.pin_hash)
    }

    /// Reset the retry counter after a successful verification (persisted).
    fn pin_success_persist(&mut self) -> CtapResult<()> {
        if self.state.pin_retries != MAX_PIN_RETRIES {
            self.state.pin_retries = MAX_PIN_RETRIES;
            self.state.commit(&mut self.storage).map_err(|e| e.as_ctap())?;
        }
        Ok(())
    }

    /// Decrement retries, persist, and return the CTAP error to report.
    fn pin_fail_persist(&mut self) -> CtapError {
        self.state.pin_retries = self.state.pin_retries.saturating_sub(1);
        let _ = self.state.commit(&mut self.storage);
        if self.state.pin_retries == 0 {
            CtapError::PinBlocked
        } else {
            CtapError::PinInvalid
        }
    }

    fn pin_store_new(&mut self, pin: &PinBuffer) -> CtapResult<()> {
        let old_hash = self.state.pin_hash;
        let old_set = self.state.pin_set;
        let old_retries = self.state.pin_retries;
        self.state.pin_hash = crate::ctap2::client_pin::pin_hash(pin.as_bytes());
        self.state.pin_set = true;
        self.state.pin_retries = MAX_PIN_RETRIES;
        if let Err(e) = self.state.commit(&mut self.storage) {
            self.state.pin_hash = old_hash;
            self.state.pin_set = old_set;
            self.state.pin_retries = old_retries;
            return Err(e.as_ctap());
        }
        self.pin_token = None;
        Ok(())
    }

    fn resume_after_uv(&mut self, origin: Origin, resume: UvResume, now_ms: u64) {
        match resume {
            UvResume::None => {
                self.clear_prompt();
                self.local_change_result = Some(Ok(()));
            }
            UvResume::MakeCredential(inner) => {
                let mut rp_buf = [0u8; 64];
                let rp_len = inner.rp_id_len as usize;
                rp_buf[..rp_len].copy_from_slice(&inner.rp_id[..rp_len]);
                let mut user_buf = [0u8; 32];
                let user_len = inner.user_name_len as usize;
                user_buf[..user_len].copy_from_slice(inner.user_name());
                let rp = core::str::from_utf8(&rp_buf[..rp_len]).ok();
                let user = core::str::from_utf8(&user_buf[..user_len]).ok();
                self.enter_touch(
                    Pending::MakeCredential {
                        origin,
                        deadline_ms: now_ms + UP_TIMEOUT_MS,
                        last_keepalive_ms: now_ms,
                        inner,
                    },
                    Operation::MakeCredential,
                    rp,
                    user,
                    origin.transport,
                );
            }
            UvResume::GetAssertion { set, up_req } => {
                if up_req {
                    let mut rp_buf = [0u8; 64];
                    let rp_len = set.rp_id_len as usize;
                    rp_buf[..rp_len].copy_from_slice(&set.rp_id[..rp_len]);
                    let rp = core::str::from_utf8(&rp_buf[..rp_len]).ok();
                    self.enter_touch(
                        Pending::GetAssertion {
                            origin,
                            deadline_ms: now_ms + UP_TIMEOUT_MS,
                            last_keepalive_ms: now_ms,
                            inner: PendingGetAssertion { set },
                        },
                        Operation::GetAssertion,
                        rp,
                        None,
                        origin.transport,
                    );
                } else {
                    let mut out = [0u8; MAX_TX];
                    let r = ctap2::get_assertion::finish_first(
                        self,
                        PendingGetAssertion { set },
                        &mut out[1..],
                    );
                    self.clear_prompt();
                    self.complete_cbor(origin.cid, &mut out, r);
                }
            }
        }
    }

    fn finish_pending(&mut self, p: Pending) {
        match p {
            Pending::MakeCredential { origin, inner, .. } => {
                let mut out = [0u8; MAX_TX];
                let r = ctap2::make_credential::finish(self, inner, &mut out[1..]);
                self.complete_cbor(origin.cid, &mut out, r);
            }
            Pending::GetAssertion { origin, inner, .. } => {
                let mut out = [0u8; MAX_TX];
                let r = ctap2::get_assertion::finish_first(self, inner, &mut out[1..]);
                self.complete_cbor(origin.cid, &mut out, r);
            }
            Pending::Reset { origin, .. } => {
                let r = self.do_reset();
                let mut out = [0u8; MAX_TX];
                match r {
                    Ok(()) => {
                        out[1] = 0xA0; // empty map
                        self.complete_cbor(origin.cid, &mut out, Ok(1));
                    }
                    Err(e) => self.queue_error(origin.cid, e.code()),
                }
            }
            Pending::Uv { .. } => {}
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
        let mode = self.state.uv_mode;
        self.state.clear();
        // reset clears credentials, PIN and pairing state but keeps the
        // board-selected UV mode configuration.
        self.state.uv_mode = mode;
        self.key_agreement = None;
        self.pin_token = None;
        self.last_assertion = None;
        self.deny_streak = [0; 3];
        Ok(())
    }
}
