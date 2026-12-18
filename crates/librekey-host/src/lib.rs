//! Host-side test harness for `librekey-core`.
//!
//! Provides a deterministic [`HostPlatform`] (seeded DRBG + scripted user
//! events + recorded prompts) and a [`VirtualAuthenticator`] that speaks
//! CTAPHID over an in-memory 64-byte-report "USB cable", exactly like the
//! firmware's host would. Used by integration tests and as a reference
//! implementation for writing a chip port. The user-facing desktop simulator
//! lives in the sibling project `librepass` (`../librepass`), which reuses
//! `librekey-core` directly.

use std::collections::VecDeque;

use librekey_core::authenticator::{
    Authenticator, BROADCAST_CID, DEVICE_CAPABILITIES, HID_PACKET_SIZE, hid_cmd,
};
use librekey_core::crypto::Drbg;
use librekey_core::platform::{
    Operation, PinBuffer, PinInput, PinPurpose, Prompt, PromptSink, Rng, TRANSPORT_BLE,
    TRANSPORT_USB, TransportId, UiPlatform, UserEvent, UserInput,
};
use librekey_core::router::Router;
use librekey_core::storage::{MemoryStorage, Storage};

pub mod value;

/// Errors returned by the virtual host side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostError {
    /// The device answered with CTAPHID_ERROR carrying this code (CTAP2 or
    /// CTAPHID status code, depending on the command).
    Device(u8),
    /// The host-side pump loop hit its tick budget without a response.
    HostTimeout,
    /// The device sent a malformed packet.
    Malformed,
}

/// Owned copy of the last [`Prompt`] sent by the core (for test assertions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordedPrompt {
    None,
    Touch {
        operation: Operation,
        rp_id: Option<String>,
        user_name: Option<String>,
        transport: TransportId,
    },
    Pin {
        purpose: PinPurpose,
        retries_left: u8,
        min_len: u8,
        max_len: u8,
        transport: TransportId,
    },
}

/// Deterministic platform: SHA-256 DRBG seeded by the caller, a queue of
/// scripted [`UserEvent`]s, and a record of the prompts the core sent.
///
/// With `auto_present = true` (default), touch prompts are confirmed
/// automatically; PIN prompts are never auto-answered.
pub struct HostPlatform {
    drbg: Drbg,
    pub auto_present: bool,
    pub prompt: RecordedPrompt,
    pub prompt_history: Vec<RecordedPrompt>,
    events: VecDeque<UserEvent>,
    transport_mask: u8,
    has_display: bool,
}

impl HostPlatform {
    pub fn new(seed: &[u8]) -> Self {
        Self {
            drbg: Drbg::from_seed(seed),
            auto_present: true,
            prompt: RecordedPrompt::None,
            prompt_history: Vec::new(),
            events: VecDeque::new(),
            // The virtual authenticator exposes both links unless a test
            // narrows the mask (mirroring USB-only / BLE-only boards).
            transport_mask: TRANSPORT_USB | TRANSPORT_BLE,
            // Like most boards, the default virtual authenticator has no
            // display, so authenticatorReset obeys its power-up window.
            has_display: false,
        }
    }

    /// Restrict which transports the router allocates links for.
    pub fn with_transports(mut self, mask: u8) -> Self {
        self.transport_mask = mask;
        self
    }

    /// Say whether the simulated board has a display (see
    /// [`librekey_core::platform::UiPlatform::has_display`]).
    pub fn set_has_display(&mut self, has_display: bool) {
        self.has_display = has_display;
    }

    pub fn push_event(&mut self, event: UserEvent) {
        self.events.push_back(event);
    }

    pub fn push_confirm(&mut self) {
        self.push_event(UserEvent::Confirm);
    }

    pub fn push_deny(&mut self) {
        self.push_event(UserEvent::Deny);
    }

    pub fn push_cancel(&mut self) {
        self.push_event(UserEvent::Cancel);
    }

    /// Script an onboard PIN entry.
    pub fn push_pin(&mut self, pin: &str) {
        let buf = PinBuffer::new(pin.as_bytes()).expect("PIN fits in PinBuffer");
        self.push_event(UserEvent::Pin(PinInput::Entered(buf)));
    }

    pub fn push_pin_cancel(&mut self) {
        self.push_event(UserEvent::Pin(PinInput::Cancel));
    }

    pub fn pending_events(&self) -> usize {
        self.events.len()
    }
}

impl Rng for HostPlatform {
    fn fill_random(&mut self, out: &mut [u8]) {
        self.drbg.fill(out);
    }
}

impl PromptSink for HostPlatform {
    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        let recorded = match prompt {
            Prompt::None => RecordedPrompt::None,
            Prompt::Touch {
                operation,
                rp_id,
                user_name,
                transport,
            } => RecordedPrompt::Touch {
                operation,
                rp_id: rp_id.map(str::to_string),
                user_name: user_name.map(str::to_string),
                transport,
            },
            Prompt::Pin {
                purpose,
                retries_left,
                min_len,
                max_len,
                transport,
            } => RecordedPrompt::Pin {
                purpose,
                retries_left,
                min_len,
                max_len,
                transport,
            },
        };
        self.prompt = recorded.clone();
        self.prompt_history.push(recorded);
    }
}

impl UserInput for HostPlatform {
    fn poll_user(&mut self) -> UserEvent {
        // The router also polls the platform while idle (board-local UI).
        // Scripted events only answer a visible prompt, so leave them queued.
        if matches!(self.prompt, RecordedPrompt::None) {
            return UserEvent::None;
        }
        if let Some(ev) = self.events.pop_front() {
            return ev;
        }
        if self.auto_present && matches!(self.prompt, RecordedPrompt::Touch { .. }) {
            return UserEvent::Confirm;
        }
        UserEvent::None
    }
}

impl UiPlatform for HostPlatform {
    fn transport_mask(&self) -> u8 {
        self.transport_mask
    }

    fn has_display(&self) -> bool {
        self.has_display
    }
}

struct Incoming {
    cmd: u8,
    total: usize,
    data: Vec<u8>,
}

/// Simulated device: one [`Router`] with USB and BLE CTAPHID links, driven
/// through an in-memory transport.
///
/// Generic over the storage so flash-backed stores can be exercised with the
/// same flows; it defaults to [`MemoryStorage`].
pub struct VirtualAuthenticator<S: Storage = MemoryStorage> {
    router: Router<S, HostPlatform>,
    /// Simulated device clock in milliseconds.
    pub now_ms: u64,
    /// Allocated CTAPHID channel (after [`Self::init`]).
    pub channel: Option<u32>,
    /// Keepalive status bytes observed while servicing the last command.
    pub keepalives: Vec<u8>,
    /// How much the clock advances per pump iteration.
    pub tick_step_ms: u64,
    nonce_counter: u64,
}

impl VirtualAuthenticator<MemoryStorage> {
    pub fn new(seed: &[u8], storage_capacity: usize) -> Self {
        Self::with_parts(
            MemoryStorage::new(storage_capacity),
            HostPlatform::new(seed),
        )
    }

    /// Clone the persisted storage (for reboot / persistence tests).
    pub fn storage_snapshot(&mut self) -> MemoryStorage {
        self.router.engine_mut().storage_mut().clone()
    }
}

impl<S: Storage> VirtualAuthenticator<S> {
    pub fn with_parts(storage: S, platform: HostPlatform) -> Self {
        Self {
            router: Router::new(storage, platform),
            now_ms: 0,
            channel: None,
            keepalives: Vec::new(),
            tick_step_ms: 10,
            nonce_counter: 0,
        }
    }

    pub fn inner(&self) -> &Authenticator<S, HostPlatform> {
        self.router.engine()
    }

    pub fn inner_mut(&mut self) -> &mut Authenticator<S, HostPlatform> {
        self.router.engine_mut()
    }

    pub fn router(&self) -> &Router<S, HostPlatform> {
        &self.router
    }

    pub fn router_mut(&mut self) -> &mut Router<S, HostPlatform> {
        &mut self.router
    }

    pub fn platform(&self) -> &HostPlatform {
        self.router.engine().platform_ref()
    }

    pub fn platform_mut(&mut self) -> &mut HostPlatform {
        self.router.engine_mut().platform_mut()
    }

    /// Run CTAPHID_INIT on the broadcast channel over USB and store the CID.
    pub fn init(&mut self) -> Result<u32, HostError> {
        let cid = self.init_on(TransportId::Usb)?;
        self.channel = Some(cid);
        Ok(cid)
    }

    /// Run CTAPHID_INIT on the broadcast channel over the given transport.
    /// Channels are per transport, so USB and BLE have independent CIDs.
    pub fn init_on(&mut self, transport: TransportId) -> Result<u32, HostError> {
        self.nonce_counter += 1;
        let payload = self.nonce_counter.to_be_bytes();
        let resp = self.transact_on(transport, BROADCAST_CID, hid_cmd::INIT, &payload)?;
        if resp.len() < 17 || resp[..8] != payload {
            return Err(HostError::Malformed);
        }
        let cid = u32::from_be_bytes([resp[8], resp[9], resp[10], resp[11]]);
        if resp[12] != 2 {
            return Err(HostError::Malformed);
        }
        debug_assert_eq!(resp[16], DEVICE_CAPABILITIES);
        Ok(cid)
    }

    pub fn transact(&mut self, cid: u32, cmd: u8, payload: &[u8]) -> Result<Vec<u8>, HostError> {
        self.transact_on(TransportId::Usb, cid, cmd, payload)
    }

    pub fn transact_on(
        &mut self,
        transport: TransportId,
        cid: u32,
        cmd: u8,
        payload: &[u8],
    ) -> Result<Vec<u8>, HostError> {
        self.transact_ticks_on(transport, cid, cmd, payload, 4000)
    }

    pub fn transact_ticks(
        &mut self,
        cid: u32,
        cmd: u8,
        payload: &[u8],
        max_pumps: u32,
    ) -> Result<Vec<u8>, HostError> {
        self.transact_ticks_on(TransportId::Usb, cid, cmd, payload, max_pumps)
    }

    pub fn transact_ticks_on(
        &mut self,
        transport: TransportId,
        cid: u32,
        cmd: u8,
        payload: &[u8],
        max_pumps: u32,
    ) -> Result<Vec<u8>, HostError> {
        self.send_message_on(transport, cid, cmd, payload);
        self.pump_on(transport, cid, max_pumps)
    }

    /// Deliver a CTAPHID message over USB (one or more 64-byte reports).
    pub fn send_message(&mut self, cid: u32, cmd: u8, payload: &[u8]) {
        self.send_message_on(TransportId::Usb, cid, cmd, payload);
    }

    /// Deliver a CTAPHID message over the given transport.
    pub fn send_message_on(&mut self, transport: TransportId, cid: u32, cmd: u8, payload: &[u8]) {
        // Host -> device: packetize the message.
        let mut packets: Vec<[u8; HID_PACKET_SIZE]> = Vec::new();
        let first_len = payload.len().min(57);
        let mut pkt = [0u8; HID_PACKET_SIZE];
        pkt[..4].copy_from_slice(&cid.to_be_bytes());
        pkt[4] = 0x80 | (cmd & 0x7f);
        pkt[5..7].copy_from_slice(&(payload.len() as u16).to_be_bytes());
        pkt[7..7 + first_len].copy_from_slice(&payload[..first_len]);
        packets.push(pkt);
        let mut off = first_len;
        let mut seq = 0u8;
        while off < payload.len() {
            let mut p = [0u8; HID_PACKET_SIZE];
            p[..4].copy_from_slice(&cid.to_be_bytes());
            p[4] = seq & 0x7f;
            let n = (payload.len() - off).min(59);
            p[5..5 + n].copy_from_slice(&payload[off..off + n]);
            packets.push(p);
            off += n;
            seq += 1;
        }
        for p in &packets {
            self.router.on_report(transport, p, self.now_ms);
        }
    }

    /// Clock the device over USB until a complete message for `cid` arrives.
    pub fn pump(&mut self, cid: u32, max_pumps: u32) -> Result<Vec<u8>, HostError> {
        self.pump_on(TransportId::Usb, cid, max_pumps)
    }

    /// Clock the device (`tick` + drain reports of `transport`) until a
    /// complete message for `cid` arrives or `max_pumps` iterations elapse.
    pub fn pump_on(
        &mut self,
        transport: TransportId,
        cid: u32,
        max_pumps: u32,
    ) -> Result<Vec<u8>, HostError> {
        // Device -> host: pump tick() and drain outgoing packets.
        let mut incoming: Option<Incoming> = None;
        for _ in 0..max_pumps {
            self.router.tick(self.now_ms);
            let mut out = [0u8; HID_PACKET_SIZE];
            while self.router.next_packet(transport, &mut out) {
                let pcid = u32::from_be_bytes([out[0], out[1], out[2], out[3]]);
                // The reply to CTAPHID_INIT on the broadcast CID carries the
                // newly assigned channel ID, so accept any channel for it.
                if pcid != cid && cid != BROADCAST_CID {
                    continue;
                }
                if out[4] & 0x80 != 0 {
                    let pcmd = out[4] & 0x7f;
                    let bcnt = u16::from_be_bytes([out[5], out[6]]) as usize;
                    if pcmd == hid_cmd::KEEPALIVE {
                        if bcnt >= 1 {
                            self.keepalives.push(out[7]);
                        }
                        continue;
                    }
                    if bcnt <= 57 {
                        let body = out[7..7 + bcnt].to_vec();
                        if pcmd == hid_cmd::ERROR {
                            let code = *body.first().unwrap_or(&0);
                            return Err(HostError::Device(code));
                        }
                        // A CTAP2 error is a CBOR response carrying a single
                        // non-zero status byte (not a CTAPHID_ERROR packet).
                        if pcmd == hid_cmd::CBOR && body.first().copied().unwrap_or(0) != 0 {
                            return Err(HostError::Device(body[0]));
                        }
                        return Ok(body);
                    }
                    let take = bcnt.min(57);
                    incoming = Some(Incoming {
                        cmd: pcmd,
                        total: bcnt,
                        data: out[7..7 + take].to_vec(),
                    });
                } else {
                    let inc = incoming.as_mut().ok_or(HostError::Malformed)?;
                    let need = inc.total - inc.data.len();
                    let n = need.min(59);
                    inc.data.extend_from_slice(&out[5..5 + n]);
                    if inc.data.len() == inc.total {
                        let inc = incoming.take().unwrap();
                        if inc.cmd == hid_cmd::ERROR {
                            let code = *inc.data.first().unwrap_or(&0);
                            return Err(HostError::Device(code));
                        }
                        if inc.cmd == hid_cmd::CBOR && inc.data.first().copied().unwrap_or(0) != 0 {
                            return Err(HostError::Device(inc.data[0]));
                        }
                        return Ok(inc.data);
                    }
                }
            }
            self.now_ms += self.tick_step_ms;
        }
        Err(HostError::HostTimeout)
    }

    /// Send a CTAP2 command over an allocated channel (allocating one lazily).
    /// `params` is the CBOR-encoded parameter map (empty for commands without
    /// parameters). Returns the CBOR response with the 0x00 status byte stripped.
    pub fn ctap2(&mut self, cmd: u8, params: &[u8]) -> Result<Vec<u8>, HostError> {
        let cid = match self.channel {
            Some(c) => c,
            None => self.init()?,
        };
        self.ctap2_cid(TransportId::Usb, cid, cmd, params)
    }

    /// Send a CTAP2 command over an explicit transport + channel.
    pub fn ctap2_on(
        &mut self,
        transport: TransportId,
        cid: u32,
        cmd: u8,
        params: &[u8],
    ) -> Result<Vec<u8>, HostError> {
        self.ctap2_cid(transport, cid, cmd, params)
    }

    fn ctap2_cid(
        &mut self,
        transport: TransportId,
        cid: u32,
        cmd: u8,
        params: &[u8],
    ) -> Result<Vec<u8>, HostError> {
        self.keepalives.clear();
        let mut payload = Vec::with_capacity(1 + params.len());
        payload.push(cmd);
        payload.extend_from_slice(params);
        let resp = self.transact_on(transport, cid, hid_cmd::CBOR, &payload)?;
        if resp.is_empty() || resp[0] != 0x00 {
            return Err(HostError::Malformed);
        }
        Ok(resp[1..].to_vec())
    }

    pub fn get_info(&mut self) -> Result<Vec<u8>, HostError> {
        self.ctap2(0x04, &[0xa0])
    }
}

/// Helper: encode a CBOR value using a closure (used by tests and the CLI).
pub fn encode(
    f: impl FnOnce(&mut librekey_core::cbor::Writer<'_>) -> Result<(), librekey_core::cbor::Error>,
) -> Vec<u8> {
    let mut buf = vec![0u8; 2048];
    let mut w = librekey_core::cbor::Writer::new(&mut buf);
    f(&mut w).expect("encode test CBOR");
    let n = w.len();
    buf.truncate(n);
    buf
}
