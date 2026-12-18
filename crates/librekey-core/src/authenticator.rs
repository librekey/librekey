//! The chip-independent CTAP2 engine: command dispatch, deferred user
//! confirmation / onboard PIN pending operations and CTAP2 keepalives.
//!
//! User interaction happens through [`Platform::set_prompt`] +
//! [`Platform::poll_user`]: whenever the engine starts waiting for the user it
//! records a [`Pending`] operation, sends a [`Prompt`], and `tick()` polls
//! semantic [`UserEvent`]s until the user confirms, denies, cancels, enters a
//! PIN, or the 30 s timeout fires.

use crate::ctap2;
use crate::ctap2::get_assertion::{PendingGetAssertion, StatelessCredential};
use crate::ctap2::make_credential::PendingMakeCredential;
use crate::error::{CtapError, CtapResult, StorageError};
pub use crate::platform::Operation;
use crate::platform::{PinBuffer, PinInput, PinPurpose, Platform, Prompt, TransportId, UserEvent};
use crate::state::{
    MAX_CREDENTIALS, MAX_PIN_RETRIES, State, UV_MODE_CLIENT_PIN, UV_MODE_INTERNAL_PIN,
};
use crate::storage::{HOT_DATA_LEN, Storage};

/// CTAPHID report size exchanged over USB HID interrupt endpoints.
pub const HID_PACKET_SIZE: usize = 64;
/// Largest CTAPHID message payload accepted from the host (excluding CID/cmd).
/// Advertised as `maxMsgSize` in getInfo.
pub const MAX_MSG: usize = 1024;
/// Largest CTAPHID response payload produced by the core (status + CBOR).
pub const MAX_TX: usize = 1024;
/// Largest largeBlobs fragment: `maxMsgSize - 64` (CTAP 2.1 §6.10).
pub const MAX_FRAGMENT_LENGTH: usize = MAX_MSG - 64;
/// Number of simultaneously allocated CTAPHID channels.
pub const MAX_CHANNELS: usize = 4;
/// How long the authenticator waits for a touch or PIN entry before timing out.
pub const UP_TIMEOUT_MS: u64 = 30_000;
/// CTAP 2.1 §6.6: without a display, `authenticatorReset` is only accepted
/// during this time after power-up.
pub const RESET_WINDOW_MS: u64 = 10_000;
/// How long an assertion sequence (getAssertion -> getNextAssertion) stays
/// usable, and how long largeBlobs fragment staging stays bound to its
/// originating transport/channel. Also the idle extension on each
/// getNextAssertion.
pub const ASSERTION_SEQUENCE_TIMEOUT_MS: u64 = 30_000;
/// CTAPHID keepalive (UPNEEDED) cadence while waiting for the user.
pub const KEEPALIVE_INTERVAL_MS: u64 = 100;
/// CTAP 2.2 §11.3: an NFC tap grants `nfcUserPresent` for 120 s.
pub const NFC_PRESENCE_WINDOW_MS: u64 = 120_000;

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

/// CTAPHID capability bits (INIT response); NMSG is set because CTAP1/U2F is not implemented.
pub const CAPABILITY_WINK: u8 = 0x01;
pub const CAPABILITY_CBOR: u8 = 0x04;
pub const CAPABILITY_NMSG: u8 = 0x08;
pub const DEVICE_CAPABILITIES: u8 = CAPABILITY_WINK | CAPABILITY_CBOR | CAPABILITY_NMSG;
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

/// pinUvAuthToken permission bits (CTAP 2.1 §6.5.5.7).
pub mod perm {
    pub const MC: u32 = 0x01;
    pub const GA: u32 = 0x02;
    pub const CM: u32 = 0x04;
    pub const BE: u32 = 0x08;
    pub const LBW: u32 = 0x10;
    pub const ACFG: u32 = 0x20;
    /// Every permission bit CTAP 2.1 defines; bits outside this mask are ignored.
    pub const DEFINED: u32 = MC | GA | CM | BE | LBW | ACFG;
    /// Permissions this authenticator implements; CM/BE are not supported.
    pub const SUPPORTED: u32 = MC | GA | LBW | ACFG;
    /// Permissions granted by the legacy getPINToken (0x05) subcommand.
    pub const LEGACY_DEFAULT: u32 = MC | GA;
}

/// Idle timeout of a pinUvAuthToken (CTAP 2.1 §6.5.5.7: initial usage time
/// limit is 30 s; the timer restarts with every accepted use).
pub const PIN_TOKEN_TIMEOUT_MS: u64 = 30_000;
/// Consecutive wrong clientPIN proofs in one power cycle after which PIN
/// proofs stop until reboot (CTAP 2.1 §6.5.5.7.2), so software on the host
/// cannot use up the retry budget without the user ever unplugging the device.
pub const PIN_AUTH_BLOCK_STREAK: u8 = 3;

/// A permission-scoped pinUvAuthToken (CTAP 2.1 §6.5.5.7).
#[derive(Clone, Copy)]
pub(crate) struct PinToken {
    pub value: [u8; 32],
    /// PIN/UV protocol version this token was issued under (1 or 2).
    pub protocol: u8,
    pub permissions: u32,
    /// RP the token is bound to (set at issuance or on first mc/ga use).
    pub rp_id_hash: Option<[u8; 32]>,
    pub last_used_ms: u64,
}

/// Result of one CTAP2 command: either a response was written or the
/// operation is waiting for the user.
pub(crate) enum Outcome {
    Done(usize),
    Pending,
}

/// Marks the single stateless (wrapped credential ID) candidate in
/// [`AssertionSet::indices`].
pub(crate) const STATELESS_MARKER: u8 = 0xFF;

/// Candidate credentials remembered between getAssertion and getNextAssertion.
#[derive(Clone)]
pub(crate) struct AssertionSet {
    pub rp_id_hash: [u8; 32],
    pub rp_id_len: u8,
    pub rp_id: [u8; 64],
    pub client_data_hash: [u8; 32],
    pub uv: bool,
    pub up: bool,
    /// Candidate list: `0..MAX_CREDENTIALS` is an index into
    /// `state.creds`; [`STATELESS_MARKER`] refers to `stateless`.
    pub indices: [u8; MAX_CREDENTIALS],
    pub stateless: Option<StatelessCredential>,
    pub count: u8,
    pub next: u8,
    pub ext: crate::ctap2::get_assertion::AssertionExtensions,
    /// Transport/channel that started the assertion sequence; only that
    /// origin may call getNextAssertion.
    pub origin: Origin,
    /// Wall-clock deadline (ms) after which the sequence is no longer usable.
    pub deadline_ms: u64,
}

impl Drop for AssertionSet {
    fn drop(&mut self) {
        // A stateless credential carries its private key inside the assertion
        // set; wipe it on every path that drops the set (next command, reset,
        // idle expiry, error, ...).
        if let Some(s) = self.stateless.as_mut() {
            crate::crypto::zeroize(&mut s.private_key);
            crate::crypto::zeroize(&mut s.cred_blob);
            crate::crypto::zeroize(&mut s.cred_id);
        }
    }
}

/// Where an operation came from so responses go back to the same transport /
/// CTAPHID channel. Local board-menu workflows use `Local` instead of a
/// sentinel channel ID.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Host { transport: TransportId, cid: u32 },
    Local,
}

impl Origin {
    pub(crate) fn host(transport: TransportId, cid: u32) -> Self {
        Self::Host { transport, cid }
    }

    /// Transport used for UI prompts; local menu work is shown on USB (the
    /// only transport with a built-in UI on current boards).
    pub(crate) fn transport(self) -> TransportId {
        match self {
            Self::Host { transport, .. } => transport,
            Self::Local => TransportId::Usb,
        }
    }

    pub(crate) fn is_local(self) -> bool {
        matches!(self, Self::Local)
    }

    /// True when this origin is `transport`/`cid` (never true for `Local`).
    pub(crate) fn matches_host(self, transport: TransportId, cid: u32) -> bool {
        matches!(self, Self::Host { transport: t, cid: c } if t == transport && c == cid)
    }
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
///
/// No heap in `no_std` firmware: this enum lives once inside `Authenticator`,
/// and its inline credential buffers dominate the struct anyway.
#[allow(clippy::large_enum_variant)]
pub(crate) enum UvResume {
    /// Local menu workflow: nothing protocol-level to resume.
    None,
    MakeCredential(PendingMakeCredential),
    GetAssertion {
        set: AssertionSet,
        up_req: bool,
    },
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

/// Outgoing message queued by the engine; the [`crate::router::Router`]
/// drains these into the CTAPHID link of the originating transport.
pub struct OutMsg {
    pub transport: TransportId,
    pub cid: u32,
    pub cmd: u8,
    len: usize,
    data: [u8; MAX_TX],
}

impl OutMsg {
    const EMPTY: Self = Self {
        transport: TransportId::Usb,
        cid: 0,
        cmd: 0,
        len: 0,
        data: [0; MAX_TX],
    };

    pub fn payload(&self) -> &[u8] {
        &self.data[..self.len]
    }
}

/// Number of outgoing messages the engine can buffer.
pub const OUTBOX_LEN: usize = 3;

/// Fixed-capacity FIFO of preallocated [`OutMsg`] buffers.
///
/// The payload buffers live in `slots` for the lifetime of the authenticator,
/// so queueing a response copies only its actual bytes (no `[0u8; MAX_TX]`
/// stack temporary, no clearing of unused tail) and draining advances a
/// small index ring instead of shifting 1 KiB messages around.
struct Outbox {
    slots: [OutMsg; OUTBOX_LEN],
    used: [bool; OUTBOX_LEN],
    /// FIFO order of the used slot indices (oldest first).
    order: [u8; OUTBOX_LEN],
    count: usize,
}

impl Outbox {
    const fn new() -> Self {
        Self {
            slots: [const { OutMsg::EMPTY }; OUTBOX_LEN],
            used: [false; OUTBOX_LEN],
            order: [0; OUTBOX_LEN],
            count: 0,
        }
    }

    fn remove_order(&mut self, pos: usize) {
        for j in pos..self.count - 1 {
            self.order[j] = self.order[j + 1];
        }
        self.count -= 1;
    }

    fn push(&mut self, transport: TransportId, cid: u32, cmd: u8, payload: &[u8]) -> bool {
        if payload.len() > MAX_TX {
            return false;
        }
        let mut slot = self.used.iter().position(|&used| !used);
        // A full outbox may only hold keepalives; a real response is more
        // important than a keepalive, so reclaim the oldest keepalive slot.
        if slot.is_none() && cmd != hid_cmd::KEEPALIVE {
            for pos in 0..self.count {
                let i = self.order[pos] as usize;
                if self.slots[i].cmd == hid_cmd::KEEPALIVE {
                    self.used[i] = false;
                    self.remove_order(pos);
                    slot = Some(i);
                    break;
                }
            }
        }
        let Some(i) = slot else {
            return false;
        };
        let msg = &mut self.slots[i];
        msg.transport = transport;
        msg.cid = cid;
        msg.cmd = cmd;
        msg.len = payload.len();
        msg.data[..payload.len()].copy_from_slice(payload);
        self.used[i] = true;
        self.order[self.count] = i as u8;
        self.count += 1;
        true
    }

    fn pop(&mut self) -> Option<OutMsg> {
        if self.count == 0 {
            return None;
        }
        let i = self.order[0] as usize;
        self.remove_order(0);
        self.used[i] = false;
        Some(core::mem::replace(&mut self.slots[i], OutMsg::EMPTY))
    }

    /// Offer queued messages to `send` in FIFO order. `send` returns `true`
    /// when the message was accepted (or should be dropped) and `false` when
    /// the destination link is busy. Busy messages stay queued in order while
    /// messages for ready links are still delivered, so one slow transport
    /// cannot block another (only the small index ring is compacted).
    fn drain(&mut self, mut send: impl FnMut(TransportId, u32, u8, &[u8]) -> bool) {
        let mut pos = 0;
        while pos < self.count {
            let i = self.order[pos] as usize;
            let msg = &self.slots[i];
            if send(msg.transport, msg.cid, msg.cmd, msg.payload()) {
                self.used[i] = false;
                self.remove_order(pos);
                // Same position now holds the next message.
            } else {
                pos += 1;
            }
        }
    }
}

pub struct Authenticator<S: Storage, P: Platform> {
    pub(crate) storage: S,
    pub(crate) platform: P,
    pub(crate) state: State,
    /// Serialized large-blob array, persisted outside the v7 credential
    /// snapshot when the storage provides a dedicated region.
    pub(crate) large_blob: crate::state::LargeBlob,
    /// True when the in-memory large-blob array differs from storage.
    pub(crate) large_blob_dirty: bool,
    /// True when the dedicated large-blob region has not been populated yet
    /// (fresh device, post-reset, or migration from an embedded v6 snapshot);
    /// the blob must be committed before the v7 snapshot references it.
    pub(crate) large_blob_migrate: bool,

    // Outgoing responses/keepalives (consumed by the Router).
    outbox: Outbox,

    // CTAP2 runtime state (cleared on power cycle / reset)
    pub(crate) key_agreement: Option<[u8; 32]>,
    pub(crate) pin_token: Option<PinToken>,
    pub(crate) pending: Option<Pending>,
    pub(crate) last_assertion: Option<AssertionSet>,
    /// Origin that started the current largeBlobs `set` staging;
    /// `Origin::Local` means no staging is active (largeBlobs is host-only).
    pub(crate) large_blob_origin: Origin,
    /// Deadline (ms) for continuing a staged largeBlobs `set`.
    pub(crate) large_blob_deadline_ms: u64,

    // Volatile state of a multi-fragment largeBlobs write (CTAP 2.1 §6.10).
    pub(crate) large_blob_next_offset: u16,
    pub(crate) large_blob_expected_len: u16,
    pub(crate) large_blob_pending: [u8; crate::state::LARGE_BLOB_MAX_LEN],

    /// Result of a local-menu PIN change once it finishes.
    local_change_result: Option<CtapResult<()>>,
    /// Consecutive explicit denials per transport (anti-hammering cooldown).
    deny_streak: [u8; 3],
    cooldown_until_ms: [u64; 3],
    /// Wrong clientPIN proofs since boot or the last correct one. RAM only: a
    /// power cycle starts it over.
    pub(crate) pin_fail_streak: u8,

    wink_until_ms: u64,
    /// CTAP 2.2 §11.3 NFC `nfcUserPresent` flag: set by a tap/activation and
    /// valid for 120 s; consumed by the next user-presence test.
    nfc_presence_until_ms: u64,
    /// Engine time of the first clock reading; stands for power-up when
    /// deciding whether a reset is still inside its window.
    pub(crate) power_up_ms: Option<u64>,
    /// Set when authenticatorReset completed, consumed by the platform/firmware
    /// so transport-level state (BLE bonds, pairing) can be cleared too.
    reset_performed: bool,
    /// True when the persisted snapshot failed to load. Protocol handling is
    /// locked to getInfo/reset until an explicit reset clears the device, so a
    /// corrupt snapshot is never silently replaced by fresh state.
    pub(crate) state_corrupt: bool,
}

/// Minimum PIN length in Unicode code points (never below MIN_PIN_LEN).
fn auth_min_len(state: &State) -> usize {
    core::cmp::max(state.min_pin_length as usize, MIN_PIN_LEN as usize)
}

fn transport_index(t: TransportId) -> usize {
    match t {
        TransportId::Usb => 0,
        TransportId::Ble => 1,
        TransportId::Nfc | TransportId::Other(_) => 2,
    }
}

impl<S: Storage, P: Platform> Authenticator<S, P> {
    /// Create the authenticator, loading persisted state from `storage`.
    ///
    /// A missing snapshot (fresh device) yields fresh state. A corrupt or
    /// unreadable snapshot puts the engine into a locked state
    /// ([`Authenticator::is_state_corrupt`]): only `getInfo`, `reset`,
    /// local factory reset and PIN-independent UI work continue, and no
    /// commit may overwrite the damaged snapshot until the reset succeeds.
    pub fn new(mut storage: S, platform: P) -> Self {
        let (mut state, large_blob, large_blob_migrate, load_failed) =
            match Self::load_persisted(&mut storage) {
                Ok((s, blob, migrate)) => (s, blob, migrate, false),
                // Empty medium (fresh device) is `Ok`; anything else is a
                // damaged snapshot and locks the engine.
                Err(_) => (State::fresh(), crate::state::LargeBlob::fresh(), true, true),
            };
        let state_corrupt = load_failed || storage.snapshot_corrupt();
        if !state_corrupt {
            let mut hot = [0u8; HOT_DATA_LEN];
            if storage.read_hot(&mut hot) {
                state.apply_hot(&hot);
            }
        }
        Self {
            storage,
            platform,
            state,
            large_blob,
            large_blob_dirty: false,
            large_blob_migrate,
            outbox: Outbox::new(),
            key_agreement: None,
            pin_token: None,
            pending: None,
            last_assertion: None,
            large_blob_origin: Origin::Local,
            large_blob_deadline_ms: 0,
            large_blob_next_offset: 0,
            large_blob_expected_len: 0,
            large_blob_pending: [0; crate::state::LARGE_BLOB_MAX_LEN],
            local_change_result: None,
            deny_streak: [0; 3],
            cooldown_until_ms: [0; 3],
            pin_fail_streak: 0,
            wink_until_ms: 0,
            nfc_presence_until_ms: 0,
            power_up_ms: None,
            reset_performed: false,
            state_corrupt,
        }
    }

    /// Load the credential snapshot and large-blob array, validating the
    /// blob region when the storage supports the split v7 layout.
    fn load_persisted(
        storage: &mut S,
    ) -> Result<(State, crate::state::LargeBlob, bool), StorageError> {
        let has_state = storage.state_len() != 0;
        let (state, legacy_blob) = State::load(storage)?;
        if storage.supports_large_blobs() {
            if let Some(blob) = legacy_blob {
                // v6/v5 snapshot: the blob region still needs to be populated.
                return Ok((state, blob, true));
            }
            if !has_state {
                // Fresh device: write the default array before the first v7
                // snapshot lands.
                return Ok((state, crate::state::LargeBlob::fresh(), true));
            }
            let mut raw = [0u8; crate::state::LARGE_BLOB_MAX_LEN];
            let n = storage.read_large_blob(&mut raw)?;
            if n == 0 {
                return Err(StorageError::Corrupt);
            }
            let mut blob = crate::state::LargeBlob::fresh();
            blob.set(&raw[..n]).map_err(|_| StorageError::Corrupt)?;
            Ok((state, blob, false))
        } else {
            match legacy_blob {
                Some(blob) => Ok((state, blob, false)),
                None if !has_state => Ok((state, crate::state::LargeBlob::fresh(), false)),
                // A v7 snapshot without a large-blob region is unsupported.
                None => Err(StorageError::Corrupt),
            }
        }
    }

    /// True when persisted state failed to load and the device is locked
    /// until a reset. The firmware can surface this on the board UI.
    pub fn is_state_corrupt(&self) -> bool {
        self.state_corrupt
    }

    /// Generate and store the device secret used to wrap non-discoverable
    /// credential IDs if it does not exist yet. Returns `true` when a fresh
    /// key was created (state must then be committed).
    pub(crate) fn ensure_device_key(&mut self) -> bool {
        if self.state.device_key.iter().any(|&b| b != 0) {
            return false;
        }
        loop {
            let mut k = [0u8; 32];
            self.platform.fill_random(&mut k);
            if k.iter().any(|&b| b != 0) {
                self.state.device_key = k;
                return true;
            }
        }
    }

    /// True once after a successful `authenticatorReset`; lets the firmware
    /// clear transport-level state that the core cannot see (BLE bonds, etc.).
    pub fn take_reset_performed(&mut self) -> bool {
        core::mem::take(&mut self.reset_performed)
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Current serialized large-blob array.
    pub fn large_blob(&self) -> &[u8] {
        self.large_blob.as_bytes()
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

    /// Persist the full state snapshot. Bumps the snapshot epoch so hot
    /// records written for the previous snapshot are ignored after reboot.
    fn commit_full(&mut self) -> CtapResult<()> {
        let epoch = self.state.epoch;
        self.state.epoch = epoch.wrapping_add(1);
        let split = self.storage.supports_large_blobs();
        let mut snapshot_committed = false;
        let result = if split {
            if self.large_blob_migrate {
                // Populate the dedicated blob region *before* writing the v7
                // snapshot that stops embedding it; a crash in between leaves
                // the old v6 snapshot authoritative.
                match self.storage.commit_large_blob(self.large_blob.as_bytes()) {
                    Ok(()) => {
                        let r = self.state.commit_split(&mut self.storage);
                        snapshot_committed = r.is_ok();
                        r
                    }
                    Err(e) => Err(e),
                }
            } else {
                let r = self.state.commit_split(&mut self.storage);
                snapshot_committed = r.is_ok();
                if r.is_ok() && self.large_blob_dirty {
                    self.storage.commit_large_blob(self.large_blob.as_bytes())
                } else {
                    r
                }
            }
        } else {
            snapshot_committed = true;
            self.state
                .commit_embedded(&mut self.storage, &self.large_blob)
        };
        match result {
            Ok(()) => {
                self.large_blob_dirty = false;
                self.large_blob_migrate = false;
                Ok(())
            }
            Err(e) => {
                if !snapshot_committed {
                    self.state.epoch = epoch;
                }
                Err(e.as_ctap())
            }
        }
    }

    /// Persist the current state snapshot.
    pub fn commit_state(&mut self) -> CtapResult<()> {
        if self.state_corrupt {
            return Err(CtapError::Processing);
        }
        self.commit_full()
    }

    /// Persist changes that touch only the hot fields (global signature
    /// counter, PIN retries): a single small append instead of rewriting the
    /// whole snapshot. Falls back to a full commit when the storage has no
    /// hot region or its log is exhausted (folding the values into the new
    /// snapshot and clearing the log afterwards).
    pub(crate) fn persist_hot(&mut self) -> CtapResult<()> {
        if self.state_corrupt {
            return Err(CtapError::Processing);
        }
        if !self.storage.supports_hot() {
            return self.commit_full();
        }
        match self.storage.write_hot(&self.state.hot_bytes()) {
            Ok(()) => Ok(()),
            Err(StorageError::Full) => {
                self.commit_full()?;
                // The snapshot now carries these values under a new epoch, so
                // old hot records are unreachable; reclaim the region.
                let _ = self.storage.clear_hot();
                Ok(())
            }
            Err(e) => Err(e.as_ctap()),
        }
    }

    /// Reload the committed snapshot and matching hot record, discarding
    /// uncommitted in-memory changes.
    pub(crate) fn reload_state(&mut self) {
        if let Ok((mut s, blob, migrate)) = Self::load_persisted(&mut self.storage) {
            let mut hot = [0u8; HOT_DATA_LEN];
            if self.storage.read_hot(&mut hot) {
                s.apply_hot(&hot);
            }
            self.state = s;
            self.large_blob = blob;
            self.large_blob_dirty = false;
            self.large_blob_migrate = migrate;
        }
    }

    /// Apply an infallible state mutation and persist the full snapshot. If
    /// persistence fails, the in-memory state is restored from storage, so
    /// callers never hand-roll field-by-field rollback.
    pub(crate) fn commit_state_changes(&mut self, f: &mut dyn FnMut(&mut State)) -> CtapResult<()> {
        if self.state_corrupt {
            return Err(CtapError::Processing);
        }
        f(&mut self.state);
        match self.commit_full() {
            Ok(()) => Ok(()),
            Err(e) => {
                self.reload_state();
                Err(e)
            }
        }
    }

    /// Select the UV entry mode and persist it.
    ///
    /// * `false` — clientPIN only (host collects the PIN; default).
    /// * `true` — onboard PIN (`getInfo` advertises `uv=true`,
    ///   `clientPin=false`; `authenticatorClientPIN` is rejected).
    pub fn set_uv_mode(&mut self, internal_pin: bool) -> CtapResult<()> {
        if self.state_corrupt {
            return Err(CtapError::Processing);
        }
        let mode = if internal_pin {
            UV_MODE_INTERNAL_PIN
        } else {
            UV_MODE_CLIENT_PIN
        };
        if self.state.uv_mode == mode {
            return Ok(());
        }
        self.commit_state_changes(&mut |s| s.uv_mode = mode)?;
        // Switching modes invalidates protocol-issued PIN tokens.
        self.clear_pin_token();
        Ok(())
    }

    // -- pinUvAuthToken -----------------------------------------------------

    pub(crate) fn clear_pin_token(&mut self) {
        if let Some(mut t) = self.pin_token.take() {
            crate::crypto::zeroize(&mut t.value);
        }
    }

    /// Replace the clientPIN key-agreement scalar, wiping the previous one.
    pub(crate) fn set_key_agreement(&mut self, scalar: [u8; 32]) {
        if let Some(mut old) = self.key_agreement.take() {
            crate::crypto::zeroize(&mut old);
        }
        self.key_agreement = Some(scalar);
    }

    /// Issue a fresh permission-scoped token (called after PIN verification).
    pub(crate) fn issue_pin_token(
        &mut self,
        permissions: u32,
        rp_id_hash: Option<[u8; 32]>,
        now_ms: u64,
        protocol: u8,
    ) -> [u8; 32] {
        self.clear_pin_token();
        let mut value = [0u8; 32];
        self.platform.fill_random(&mut value);
        self.pin_token = Some(PinToken {
            value,
            protocol,
            permissions: permissions & perm::SUPPORTED,
            rp_id_hash,
            last_used_ms: now_ms,
        });
        value
    }

    /// Verify `pinUvAuthParam` for `msg` and require `permission`.
    ///
    /// Also enforces the idle timeout and the RP binding: a token issued
    /// without `rpId` (getPINToken / getPinUvAuthTokenUsingPinWithPermissions)
    /// is bound to the RP of its first makeCredential/getAssertion use.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn verify_pin_uv_auth(
        &mut self,
        protocol: u8,
        msg: &[u8],
        param: &[u8],
        permission: u32,
        rp_id_hash: Option<&[u8; 32]>,
        now_ms: u64,
    ) -> CtapResult<()> {
        self.verify_pin_uv_auth_parts(protocol, &[msg], param, permission, rp_id_hash, now_ms)
    }

    /// Like [`Self::verify_pin_uv_auth`] but the authenticated message is
    /// the concatenation of `parts` (avoids a scratch copy for large
    /// subCommandParams).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn verify_pin_uv_auth_parts(
        &mut self,
        protocol: u8,
        parts: &[&[u8]],
        param: &[u8],
        permission: u32,
        rp_id_hash: Option<&[u8; 32]>,
        now_ms: u64,
    ) -> CtapResult<()> {
        let Some(t) = self.pin_token.as_mut() else {
            return Err(CtapError::PinAuthInvalid);
        };
        if now_ms < t.last_used_ms || now_ms - t.last_used_ms > PIN_TOKEN_TIMEOUT_MS {
            self.clear_pin_token();
            return Err(CtapError::PinTokenExpired);
        }
        // The token is bound to the PIN/UV protocol that issued it: a protocol-2
        // token must not be accepted with a truncated protocol-1 parameter.
        if protocol != t.protocol {
            return Err(CtapError::PinAuthInvalid);
        }
        let mut mac = crate::crypto::HmacCtx::new(&t.value);
        for p in parts {
            mac.update(p);
        }
        let expected = mac.finalize();
        let want = if protocol == 1 { 16 } else { 32 };
        if param.len() != want || !crate::crypto::ct_eq(&expected[..want], param) {
            return Err(CtapError::PinAuthInvalid);
        }
        if permission != 0 && t.permissions & permission == 0 {
            return Err(CtapError::PinAuthInvalid);
        }
        if matches!(permission, perm::MC | perm::GA) {
            let h = rp_id_hash.ok_or(CtapError::MissingParameter)?;
            match t.rp_id_hash {
                Some(bound) if bound != *h => return Err(CtapError::PinAuthInvalid),
                Some(_) => {}
                None => t.rp_id_hash = Some(*h),
            }
        }
        t.last_used_ms = now_ms;
        Ok(())
    }

    /// After an operation that tested user presence, remove every permission
    /// except largeBlobWrite (CTAP 2.1 §6.5.5.7).
    pub(crate) fn pin_token_after_up(&mut self) {
        if let Some(t) = self.pin_token.as_mut() {
            t.permissions &= perm::LBW;
        }
    }

    /// Start the local-menu "change PIN" workflow. Progress is reported via
    /// [`Prompt::Pin`]; the final outcome is read with
    /// [`Self::take_change_pin_result`].
    pub fn start_change_pin(&mut self, now_ms: u64) -> CtapResult<()> {
        if self.pending.is_some() {
            return Err(CtapError::OperationPending);
        }
        if self.state_corrupt {
            return Err(CtapError::Processing);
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
        self.enter_uv(Origin::Local, now_ms, PinStage::ChangeOld, UvResume::None);
        Ok(())
    }

    /// Perform a factory reset from the device's local menu (the board UI
    /// has already shown its own confirmation screen). Refused while another
    /// operation is waiting for the user.
    pub fn local_factory_reset(&mut self) -> CtapResult<()> {
        if self.pending.is_some() {
            return Err(CtapError::OperationPending);
        }
        self.do_reset()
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
        self.platform.set_prompt(Prompt::Touch {
            operation,
            rp_id,
            user_name,
            transport,
        });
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
        self.set_pin_prompt(purpose, origin.transport());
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

    // -- Outgoing messages --------------------------------------------------

    fn queue_tx(&mut self, origin: Origin, cmd: u8, payload: &[u8]) -> bool {
        let Origin::Host { transport, cid } = origin else {
            // Local board-menu work has no host request to answer.
            return false;
        };
        self.outbox.push(transport, cid, cmd, payload)
    }

    /// Transport-level CTAPHID error (e.g. `INVALID_CMD`, `MSG_CANCELED`).
    fn queue_error(&mut self, origin: Origin, code: u8) {
        self.queue_tx(origin, hid_cmd::ERROR, &[code]);
    }

    /// CTAP2 command error: per CTAPHID/CTAP2 this is a `CTAPHID_CBOR`
    /// response whose payload is the single CTAP status byte, never a
    /// `CTAPHID_ERROR` packet (whose payload space is transport errors only).
    fn respond_ctap_error(&mut self, origin: Origin, error: CtapError) {
        if origin.is_local() {
            return;
        }
        self.queue_tx(origin, hid_cmd::CBOR, &[error.code()]);
    }

    /// Pop the oldest queued outgoing message, if any.
    pub fn pop_out(&mut self) -> Option<OutMsg> {
        self.outbox.pop()
    }

    /// Offer queued outgoing messages to `send` in FIFO order (see
    /// [`Outbox::drain`]).
    pub(crate) fn flush_outbox(&mut self, send: impl FnMut(TransportId, u32, u8, &[u8]) -> bool) {
        self.outbox.drain(send);
    }

    /// Feed one completely reassembled CTAPHID message from a transport link.
    pub fn handle_message(
        &mut self,
        transport: TransportId,
        cid: u32,
        cmd: u8,
        payload: &[u8],
        now_ms: u64,
    ) {
        self.power_up_ms.get_or_insert(now_ms);
        let origin = Origin::host(transport, cid);
        match cmd {
            hid_cmd::CBOR => {
                let mut out = [0u8; MAX_TX];
                match self.dispatch_cbor_payload(origin, payload, &mut out, now_ms) {
                    Ok(Some(len)) => {
                        self.queue_tx(origin, hid_cmd::CBOR, &out[..len]);
                    }
                    Ok(None) => {
                        // Deferred until user confirmation: the response is
                        // queued later from finish_pending().
                    }
                    Err(e) => {
                        self.respond_ctap_error(origin, e);
                    }
                }
            }
            hid_cmd::CANCEL => {
                // The CANCEL itself is never answered. It aborts the pending
                // host operation of this transport when it arrives on that
                // operation's channel or on the broadcast channel; board-menu
                // work (Origin::Local) is not something a host may cancel.
                let matches = matches!(
                    self.pending.as_ref(),
                    Some(p) if matches!(
                        p.origin(),
                        Origin::Host { transport: t, cid: c }
                            if t == transport && (cid == BROADCAST_CID || c == cid)
                    )
                );
                if matches && let Some(p) = self.pending.take() {
                    let origin = p.origin();
                    self.clear_prompt();
                    self.queue_error(origin, CtapError::KeepaliveCancel.code());
                }
            }
            hid_cmd::WINK => {
                self.wink_until_ms = now_ms + 2_000;
                self.queue_tx(origin, hid_cmd::WINK, &[]);
            }
            hid_cmd::MSG => {
                // CTAP1/U2F APDUs are not supported; passkeys use CTAPHID_CBOR.
                self.queue_error(origin, hid_err::INVALID_CMD);
            }
            _ => {
                self.queue_error(origin, hid_err::INVALID_CMD);
            }
        }
    }

    fn dispatch_cbor_payload(
        &mut self,
        origin: Origin,
        payload: &[u8],
        out: &mut [u8; MAX_TX],
        now_ms: u64,
    ) -> CtapResult<Option<usize>> {
        let (&cmd, params) = payload.split_first().ok_or(CtapError::InvalidLength)?;
        self.dispatch_ctap2(origin, cmd, params, out, now_ms)
    }

    // -- Time-driven work ---------------------------------------------------

    /// Advance user polling, timeouts and keepalives. Call from the main loop
    /// every few milliseconds.
    pub fn tick(&mut self, now_ms: u64) {
        self.power_up_ms.get_or_insert(now_ms);
        if self.pending.is_none() {
            return;
        }
        // An NFC tap is itself the user-presence gesture (CTAP 2.2 §11.3).
        self.try_nfc_confirm(now_ms);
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
                    if matches!(p, Pending::Uv { .. }) && origin.is_local() {
                        self.local_change_result = Some(Err(CtapError::KeepaliveCancel));
                    } else {
                        self.respond_ctap_error(origin, CtapError::KeepaliveCancel);
                    }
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
        if let Some(p) = self.pending.as_mut() {
            let origin = p.origin();
            let (deadline, last_keepalive) = match p {
                Pending::MakeCredential {
                    deadline_ms,
                    last_keepalive_ms,
                    ..
                }
                | Pending::GetAssertion {
                    deadline_ms,
                    last_keepalive_ms,
                    ..
                }
                | Pending::Reset {
                    deadline_ms,
                    last_keepalive_ms,
                    ..
                }
                | Pending::Uv {
                    deadline_ms,
                    last_keepalive_ms,
                    ..
                } => (*deadline_ms, last_keepalive_ms),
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
            self.respond_ctap_error(origin, CtapError::UserActionTimeout);
        } else if let Some(origin) = keepalive {
            // NFC clients poll with NFCCTAP_GETRESPONSE; CTAPHID keepalives
            // would only fill the shared outbox.
            if origin.transport() != TransportId::Nfc {
                self.queue_tx(origin, hid_cmd::KEEPALIVE, &[keepalive_status::UPNEEDED]);
            }
        }
    }

    /// Record an NFC tap: the touch gesture satisfies user presence for the
    /// next presence test within 120 s (CTAP 2.2 §11.3 `nfcUserPresent`).
    pub fn note_nfc_tap(&mut self, now_ms: u64) {
        self.nfc_presence_until_ms = now_ms.saturating_add(NFC_PRESENCE_WINDOW_MS);
    }

    /// Confirm a pending operation that arrived over NFC if the tap-derived
    /// presence flag is still valid. Returns true when a pending operation
    /// was confirmed (and the flag consumed).
    pub(crate) fn try_nfc_confirm(&mut self, now_ms: u64) -> bool {
        if now_ms > self.nfc_presence_until_ms {
            return false;
        }
        let Some(p) = self.pending.as_ref() else {
            return false;
        };
        if p.origin().transport() != TransportId::Nfc || matches!(p, Pending::Uv { .. }) {
            return false;
        }
        self.handle_confirm(now_ms);
        if self.pending.is_none() {
            self.nfc_presence_until_ms = 0;
            true
        } else {
            false
        }
    }

    /// Drop a pending operation and its queued responses that originated on
    /// `transport` (used when an NFC field is released or the applet is
    /// deselected).
    pub(crate) fn cancel_transport(&mut self, transport: TransportId) {
        let matches = matches!(
            self.pending.as_ref(),
            Some(p) if p.origin().transport() == transport
        );
        if matches {
            self.pending = None;
            self.clear_prompt();
        }
    }

    /// Drop every queued outgoing message addressed to `transport`.
    pub(crate) fn drop_outgoing(&mut self, transport: TransportId) {
        self.outbox.drain(|t, _, _, _| t == transport);
    }

    fn handle_confirm(&mut self, now_ms: u64) {
        let Some(p) = self.pending.take() else {
            return;
        };
        if matches!(p, Pending::Uv { .. }) {
            // A confirm key press does not answer a PIN prompt.
            self.pending = Some(p);
            return;
        }
        // Anti-hammering cooldown after repeated explicit denials.
        let idx = transport_index(p.origin().transport());
        if now_ms < self.cooldown_until_ms[idx] {
            self.pending = Some(p);
            return;
        }
        self.deny_streak[idx] = 0;
        self.clear_prompt();
        self.finish_pending(p, now_ms);
    }

    fn handle_deny(&mut self, now_ms: u64) {
        let Some(p) = self.pending.take() else {
            return;
        };
        let origin = p.origin();
        self.clear_prompt();
        if matches!(p, Pending::Uv { .. }) {
            // Denying during PIN entry aborts the command.
            if !origin.is_local() {
                self.respond_ctap_error(origin, CtapError::KeepaliveCancel);
            } else {
                self.local_change_result = Some(Err(CtapError::KeepaliveCancel));
            }
            return;
        }
        let idx = transport_index(origin.transport());
        self.deny_streak[idx] = self.deny_streak[idx].saturating_add(1);
        if self.deny_streak[idx] >= 3 {
            self.deny_streak[idx] = 0;
            self.cooldown_until_ms[idx] = now_ms + 1_000;
        }
        self.respond_ctap_error(origin, CtapError::OperationDenied);
    }

    fn handle_pin_event(&mut self, input: PinInput, now_ms: u64) {
        let is_pin_pending = matches!(self.pending, Some(Pending::Uv { .. }));
        if !is_pin_pending {
            return;
        }
        let Some(Pending::Uv {
            origin,
            stage,
            resume,
            ..
        }) = self.pending.take()
        else {
            return;
        };

        let pin = match input {
            PinInput::Cancel => {
                self.clear_prompt();
                if !origin.is_local() {
                    self.respond_ctap_error(origin, CtapError::KeepaliveCancel);
                } else {
                    self.local_change_result = Some(Err(CtapError::KeepaliveCancel));
                }
                return;
            }
            PinInput::Entered(pin) => pin,
        };

        let len = pin.len();
        if len < MIN_PIN_LEN as usize || len > MAX_PIN_LEN as usize {
            self.fail_pin_stage(origin, CtapError::PinPolicyViolation);
            return;
        }
        // New-PIN entries must also respect a raised minPINLength (the same
        // rule clientPIN enforces in `decrypt_new_pin`).
        if matches!(stage, PinStage::SetFirst | PinStage::ChangeNew)
            && (pin.char_count() as usize) < auth_min_len(&self.state)
        {
            self.fail_pin_stage(origin, CtapError::PinPolicyViolation);
            return;
        }

        match stage {
            PinStage::Verify => {
                if self.pin_matches(&pin) {
                    if let Err(e) = self.pin_success_persist() {
                        self.clear_prompt();
                        self.respond_ctap_error(origin, e);
                        return;
                    }
                    self.resume_after_uv(origin, resume, now_ms);
                } else {
                    let err = self.pin_fail_persist();
                    self.clear_prompt();
                    self.respond_ctap_error(origin, err);
                }
            }
            PinStage::SetFirst => {
                let first = pin.clone();
                self.set_pin_prompt(PinPurpose::ConfirmNew, origin.transport());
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
                        self.respond_ctap_error(origin, e);
                        return;
                    }
                    self.resume_after_uv(origin, resume, now_ms);
                } else {
                    // Mismatch: start over without consuming retries.
                    self.set_pin_prompt(PinPurpose::SetFirst, origin.transport());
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
                    self.set_pin_prompt(PinPurpose::ChangeNew, origin.transport());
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
                    if !origin.is_local() {
                        self.respond_ctap_error(origin, err);
                    }
                }
            }
            PinStage::ChangeNew => {
                let first = pin.clone();
                self.set_pin_prompt(PinPurpose::ChangeNewConfirm, origin.transport());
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
                    self.set_pin_prompt(PinPurpose::ChangeNew, origin.transport());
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

    /// Fail the current PIN stage: host requests get a CTAP2 status byte,
    /// local board-menu workflows record the error for the firmware to read.
    fn fail_pin_stage(&mut self, origin: Origin, error: CtapError) {
        self.clear_prompt();
        if origin.is_local() {
            self.local_change_result = Some(Err(error));
        } else {
            self.respond_ctap_error(origin, error);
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
            self.persist_hot()?;
        }
        Ok(())
    }

    /// Decrement retries, persist, and return the CTAP error to report.
    ///
    /// If the decremented counter cannot be made durable, fail closed: lock
    /// the PIN in RAM (`pin_retries = 0`) so the session cannot keep guessing
    /// while a reboot would restore the old, larger retry budget.
    fn pin_fail_persist(&mut self) -> CtapError {
        self.state.pin_retries = self.state.pin_retries.saturating_sub(1);
        if self.persist_hot().is_err() {
            self.state.pin_retries = 0;
            return CtapError::Processing;
        }
        if self.state.pin_retries == 0 {
            CtapError::PinBlocked
        } else {
            CtapError::PinInvalid
        }
    }

    fn pin_store_new(&mut self, pin: &PinBuffer) -> CtapResult<()> {
        if (pin.char_count() as usize) < auth_min_len(&self.state) {
            return Err(CtapError::PinPolicyViolation);
        }
        let new_hash = crate::ctap2::client_pin::pin_hash(pin.as_bytes());
        let codepoints = pin.char_count();
        self.commit_state_changes(&mut |s| {
            s.pin_hash = new_hash;
            s.pin_set = true;
            s.pin_retries = MAX_PIN_RETRIES;
            s.pin_len_codepoints = codepoints;
            s.force_pin_change = false;
        })?;
        self.clear_pin_token();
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
                    origin.transport(),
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
                        origin.transport(),
                    );
                } else {
                    let mut out = [0u8; MAX_TX];
                    let r = ctap2::get_assertion::finish_first(
                        self,
                        PendingGetAssertion { set },
                        &mut out[1..],
                        now_ms,
                    );
                    self.clear_prompt();
                    self.complete_cbor(origin, &mut out, r);
                }
            }
        }
    }

    fn finish_pending(&mut self, p: Pending, now_ms: u64) {
        match p {
            Pending::MakeCredential { origin, inner, .. } => {
                let mut out = [0u8; MAX_TX];
                let r = ctap2::make_credential::finish(self, inner, &mut out[1..]);
                self.complete_cbor(origin, &mut out, r);
            }
            Pending::GetAssertion { origin, inner, .. } => {
                let mut out = [0u8; MAX_TX];
                let r = ctap2::get_assertion::finish_first(self, inner, &mut out[1..], now_ms);
                self.complete_cbor(origin, &mut out, r);
            }
            Pending::Reset { origin, .. } => {
                let r = self.do_reset();
                let mut out = [0u8; MAX_TX];
                match r {
                    Ok(()) => {
                        out[1] = 0xA0; // empty map
                        self.complete_cbor(origin, &mut out, Ok(1));
                    }
                    Err(e) => self.respond_ctap_error(origin, e),
                }
            }
            Pending::Uv { .. } => {}
        }
    }

    fn complete_cbor(&mut self, origin: Origin, out: &mut [u8; MAX_TX], r: CtapResult<usize>) {
        match r {
            Ok(n) => {
                out[0] = 0x00;
                self.queue_tx(origin, hid_cmd::CBOR, &out[..1 + n]);
            }
            Err(e) => self.respond_ctap_error(origin, e),
        }
    }

    fn do_reset(&mut self) -> CtapResult<()> {
        self.storage.wipe().map_err(|e| e.as_ctap())?;
        self.reset_performed = true;
        let mode = self.state.uv_mode;
        self.state.clear();
        // reset clears credentials, PIN and pairing state but keeps the
        // board-selected UV mode configuration.
        self.state.uv_mode = mode;
        self.large_blob = crate::state::LargeBlob::fresh();
        self.large_blob_dirty = false;
        // The wipe removed the dedicated blob region too; repopulate it before
        // the next v7 snapshot is written.
        self.large_blob_migrate = self.storage.supports_large_blobs();
        if let Some(mut k) = self.key_agreement.take() {
            crate::crypto::zeroize(&mut k);
        }
        self.clear_pin_token();
        self.last_assertion = None;
        self.large_blob_next_offset = 0;
        self.large_blob_expected_len = 0;
        self.large_blob_origin = Origin::Local;
        self.large_blob_deadline_ms = 0;
        self.deny_streak = [0; 3];
        self.pin_fail_streak = 0;
        self.state_corrupt = false;
        Ok(())
    }
}

impl<S: Storage, P: Platform> Drop for Authenticator<S, P> {
    fn drop(&mut self) {
        // Wipe secrets held in RAM when the engine is dropped (power-off paths
        // that unwind in host builds/tests, and explicit teardown in firmware).
        if let Some(mut k) = self.key_agreement.take() {
            crate::crypto::zeroize(&mut k);
        }
        self.clear_pin_token();
        // `pending` / `last_assertion` wipe their own key material on drop
        // (see the `Drop` impls on `PendingMakeCredential` / `AssertionSet`).
        self.pending = None;
        self.last_assertion = None;
        self.large_blob_origin = Origin::Local;
        self.state.wipe_secrets();
        crate::crypto::zeroize(&mut self.large_blob_pending);
    }
}
