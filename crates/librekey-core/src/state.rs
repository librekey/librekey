//! Authenticator persistent state: PIN material, credential table, counters.
//!
//! Serialized as a versioned snapshot with a small explicit layout (no serde):
//!
//! ```text
//! magic "LKS5" | epoch u32 | device_key 32 | pin_set u8 | pin_retries u8 | uv_mode u8 | next_seq u32 | cred_count u8
//! | min_pin_length u8 | pin_len_codepoints u8 | flags u8 | global_sign_count u32
//! | rp_count u8 | rp_hashes[32 x rp_count]
//! [pin_hash 16 bytes if pin_set]
//! cred_count x {
//!     cred_id 32 | rp_id_hash 32 | private_key 32 | sign_count u32 | seq u32 | flags u8
//!     user_id_len u8 | user_id | user_name_len u8 | user_name | user_display_len u8 | user_display
//!     cred_blob_len u8 | cred_blob
//! }
//! large_blob_len u16 | large_blob
//! ```
//!
//! `flags` bit 0 = forcePINChange, bit 1 = alwaysUv. `large_blob` holds the
//! serialized large-blob array (magic byte + entries + 16-byte SHA-256 prefix).
//!
//! All integers are big-endian. The layout is internal to the firmware; a
//! format change bumps the magic/version and wipes old state.
//!
//! `epoch` is bumped by every full snapshot commit. It is mirrored in the
//! separate hot-metadata record (sign counter + PIN retries) so a hot record
//! is only honoured when it belongs to the loaded snapshot.

use crate::error::StorageError;
use crate::storage::{
    Storage, HOT_DATA_LEN, HOT_OFF_EPOCH, HOT_OFF_PIN_RETRIES, HOT_OFF_SIGN_COUNT, PAGE_SIZE,
};

pub const MAX_CREDENTIALS: usize = 8;
pub const MAX_USER_ID_LEN: usize = 64;
pub const MAX_USER_NAME_LEN: usize = 32;
pub const MAX_USER_DISPLAY_NAME_LEN: usize = 32;
/// Credential IDs sent to relying parties are either 32 random bytes
/// (discoverable credentials stored in the state table) or an encrypted and
/// authenticated wrapper of the credential material (non-discoverable
/// credentials, see `cred_id.rs`).
pub const MAX_CRED_ID_LEN: usize = crate::cred_id::WRAPPED_CRED_ID_LEN;
pub const PIN_HASH_LEN: usize = 16;
pub const MAX_PIN_RETRIES: u8 = 8;
/// Fixed header: magic, epoch, device key and scalar fields (no credentials,
/// RP hashes, PIN hash or large blob).
const STATE_HEADER_LEN: usize = 4 + 4 + 32 + 1 + 1 + 1 + 4 + 1 + 1 + 1 + 1 + 4 + 1;
/// Maximum serialized size of one credential record.
const CRED_MAX_SERIALIZED_LEN: usize =
    32 + 32 + 32 + 4 + 4 + 1 + (1 + MAX_USER_ID_LEN) + (1 + MAX_USER_NAME_LEN)
    + (1 + MAX_USER_DISPLAY_NAME_LEN) + (1 + MAX_CRED_BLOB_LEN);

/// Largest snapshot the core will ever produce with [`MAX_CREDENTIALS`],
/// derived from the field limits so it cannot drift from the encoder.
pub const MAX_STATE_LEN: usize = STATE_HEADER_LEN
    + 32 * MAX_MIN_PIN_LENGTH_RP_IDS
    + PIN_HASH_LEN
    + MAX_CREDENTIALS * CRED_MAX_SERIALIZED_LEN
    + 2
    + LARGE_BLOB_MAX_LEN;

pub const STATE_MAGIC: [u8; 4] = *b"LKS5";

/// Maximum size of the credBlob extension value stored with a credential.
pub const MAX_CRED_BLOB_LEN: usize = 32;
/// Size of the persisted serialized large-blob array (CTAP 2.1 §6.10:
/// `maxSerializedLargeBlobArray` MUST be at least 1024 bytes).
pub const LARGE_BLOB_MAX_LEN: usize = 1024;
/// Minimum serialized large-blob array: magic byte + 16-byte hash prefix.
pub const LARGE_BLOB_MIN_LEN: usize = 17;
/// How many relying parties may be given the minPINLength extension output.
pub const MAX_MIN_PIN_LENGTH_RP_IDS: usize = 2;
/// Default minimum PIN length before `setMinPINLength` raises it.
pub const INITIAL_MIN_PIN_LENGTH: u8 = 4;
/// Maximum PIN length in Unicode code points.
pub const MAX_PIN_LENGTH: u8 = 63;

/// UV entry mode (persisted configuration).
pub const UV_MODE_CLIENT_PIN: u8 = 0;
pub const UV_MODE_INTERNAL_PIN: u8 = 1;

pub const CRED_FLAG_RK: u8 = 0x01;
/// credProtect level is stored in bits 1..=2: 0 = not set (level 1 default),
/// 1 = userVerificationOptional, 2 = userVerificationOptionalWithCredentialIDList,
/// 3 = userVerificationRequired.
pub const CRED_PROTECT_SHIFT: u8 = 1;
pub const CRED_PROTECT_MASK: u8 = 0x06;
/// A credBlob is stored with this credential.
pub const CRED_FLAG_CRED_BLOB: u8 = 0x08;

#[derive(Clone, Copy)]
pub struct StoredCredential {
    /// 32-byte random identifier of a discoverable credential. Non-discoverable
    /// credentials are not stored here (see `cred_id.rs`).
    pub cred_id: [u8; 32],
    pub rp_id_hash: [u8; 32],
    pub private_key: [u8; 32],
    pub sign_count: u32,
    /// Monotonic creation order; larger = newer.
    pub seq: u32,
    pub flags: u8,
    pub user_id_len: u8,
    pub user_id: [u8; MAX_USER_ID_LEN],
    pub user_name_len: u8,
    pub user_name: [u8; MAX_USER_NAME_LEN],
    pub user_display_len: u8,
    pub user_display: [u8; MAX_USER_DISPLAY_NAME_LEN],
    pub cred_blob_len: u8,
    pub cred_blob: [u8; MAX_CRED_BLOB_LEN],
}

impl Default for StoredCredential {
    fn default() -> Self {
        Self {
            cred_id: [0; 32],
            rp_id_hash: [0; 32],
            private_key: [0; 32],
            sign_count: 0,
            seq: 0,
            flags: 0,
            user_id_len: 0,
            user_id: [0; MAX_USER_ID_LEN],
            user_name_len: 0,
            user_name: [0; MAX_USER_NAME_LEN],
            user_display_len: 0,
            user_display: [0; MAX_USER_DISPLAY_NAME_LEN],
            cred_blob_len: 0,
            cred_blob: [0; MAX_CRED_BLOB_LEN],
        }
    }
}

impl StoredCredential {
    pub fn is_resident(&self) -> bool {
        self.flags & CRED_FLAG_RK != 0
    }

    /// credProtect level: 1 (optional), 2 (optional with credential ID list)
    /// or 3 (required). A record without the attribute reports level 1.
    pub fn cred_protect(&self) -> u8 {
        let v = (self.flags & CRED_PROTECT_MASK) >> CRED_PROTECT_SHIFT;
        if v == 0 { 1 } else { v }
    }

    pub fn user_id(&self) -> &[u8] {
        &self.user_id[..self.user_id_len as usize]
    }

    pub fn user_name(&self) -> &[u8] {
        &self.user_name[..self.user_name_len as usize]
    }

    pub fn user_display(&self) -> &[u8] {
        &self.user_display[..self.user_display_len as usize]
    }

    pub fn has_cred_blob(&self) -> bool {
        self.flags & CRED_FLAG_CRED_BLOB != 0
    }

    pub fn cred_blob(&self) -> &[u8] {
        &self.cred_blob[..self.cred_blob_len as usize]
    }

}

pub struct State {
    /// Snapshot generation, incremented by every full commit. Hot-region
    /// records carry the epoch they belong to.
    pub epoch: u32,
    /// Device-bound secret generated on first use. It wraps non-discoverable
    /// credential IDs and is never exposed to transports.
    pub device_key: [u8; 32],
    pub pin_set: bool,
    pub pin_hash: [u8; PIN_HASH_LEN],
    /// Remaining PIN attempts before the authenticator blocks PIN until reset.
    pub pin_retries: u8,
    /// [`UV_MODE_CLIENT_PIN`] (host clientPIN) or [`UV_MODE_INTERNAL_PIN`]
    /// (onboard keypad/display, `uv=true` and `clientPin=false`).
    pub uv_mode: u8,
    /// Next credential creation sequence number.
    pub next_seq: u32,
    pub creds: [StoredCredential; MAX_CREDENTIALS],
    pub cred_count: usize,
    /// Minimum PIN length (raised by `authenticatorConfig setMinPINLength`).
    pub min_pin_length: u8,
    /// Length of the current PIN in Unicode code points (0 when unset).
    pub pin_len_codepoints: u8,
    /// `setMinPINLength` requested a PIN change before the next UV operation.
    pub force_pin_change: bool,
    /// Every makeCredential/getAssertion requires user verification.
    pub always_uv: bool,
    /// Global signature counter used by discoverable credentials.
    pub global_sign_count: u32,
    pub min_pin_length_rp_count: u8,
    /// SHA-256 hashes of RP IDs allowed to receive the minPINLength output.
    pub min_pin_length_rp_hashes: [[u8; 32]; MAX_MIN_PIN_LENGTH_RP_IDS],
    pub large_blob_len: u16,
    /// Serialized large-blob array (see CTAP 2.1 §6.10.3).
    pub large_blob: [u8; LARGE_BLOB_MAX_LEN],
}

impl State {
    pub fn fresh() -> Self {
        let mut s = Self {
            epoch: 0,
            device_key: [0; 32],
            pin_set: false,
            pin_hash: [0; PIN_HASH_LEN],
            pin_retries: MAX_PIN_RETRIES,
            uv_mode: UV_MODE_CLIENT_PIN,
            next_seq: 1,
            creds: [StoredCredential::default_const(); MAX_CREDENTIALS],
            cred_count: 0,
            min_pin_length: INITIAL_MIN_PIN_LENGTH,
            pin_len_codepoints: 0,
            force_pin_change: false,
            always_uv: false,
            global_sign_count: 0,
            min_pin_length_rp_count: 0,
            min_pin_length_rp_hashes: [[0; 32]; MAX_MIN_PIN_LENGTH_RP_IDS],
            large_blob_len: LARGE_BLOB_MIN_LEN as u16,
            large_blob: [0; LARGE_BLOB_MAX_LEN],
        };
        // Empty large-blob array: magic byte 0x80 followed by the 16-byte
        // SHA-256 prefix of the preceding bytes.
        s.large_blob[0] = 0x80;
        s.large_blob[1..LARGE_BLOB_MIN_LEN]
            .copy_from_slice(&crate::crypto::sha256(&[0x80])[..16]);
        s
    }

    pub fn uv_internal(&self) -> bool {
        self.uv_mode == UV_MODE_INTERNAL_PIN
    }

    pub fn min_pin_length_rp_hashes(&self) -> &[[u8; 32]] {
        &self.min_pin_length_rp_hashes[..self.min_pin_length_rp_count as usize]
    }

    pub fn min_pin_length_allowed_for(&self, rp_id_hash: &[u8; 32]) -> bool {
        self.min_pin_length_rp_hashes().iter().any(|h| h == rp_id_hash)
    }

    pub fn large_blob(&self) -> &[u8] {
        &self.large_blob[..self.large_blob_len as usize]
    }

    /// Fill `device_key` with platform randomness if it has not been
    /// provisioned yet. Returns `true` when a new key was generated (the
    /// caller must commit the state to persist it).
    pub fn ensure_device_key(&mut self, fill_random: &mut dyn FnMut(&mut [u8])) -> bool {
        if self.device_key.iter().any(|&b| b != 0) {
            return false;
        }
        loop {
            fill_random(&mut self.device_key);
            if self.device_key.iter().any(|&b| b != 0) {
                return true;
            }
        }
    }

    /// Encoded size of the current state, derived from the same field walk
    /// that [`State::commit`] uses.
    pub fn serialized_len(&self) -> usize {
        let mut sink = SizeSink(0);
        self.emit(&mut sink);
        sink.0
    }

    /// Hot metadata record (little-endian): sign counter + PIN retries +
    /// snapshot epoch. Persisted separately from the main snapshot.
    pub fn hot_bytes(&self) -> [u8; HOT_DATA_LEN] {
        let mut b = [0u8; HOT_DATA_LEN];
        b[HOT_OFF_SIGN_COUNT..HOT_OFF_SIGN_COUNT + 4]
            .copy_from_slice(&self.global_sign_count.to_le_bytes());
        b[HOT_OFF_PIN_RETRIES] = self.pin_retries;
        b[HOT_OFF_EPOCH..HOT_OFF_EPOCH + 4].copy_from_slice(&self.epoch.to_le_bytes());
        b
    }

    /// Apply a hot record if it belongs to the loaded snapshot epoch and is
    /// in range. Returns `true` when applied.
    pub fn apply_hot(&mut self, data: &[u8; HOT_DATA_LEN]) -> bool {
        let epoch = u32::from_le_bytes([
            data[HOT_OFF_EPOCH],
            data[HOT_OFF_EPOCH + 1],
            data[HOT_OFF_EPOCH + 2],
            data[HOT_OFF_EPOCH + 3],
        ]);
        if epoch != self.epoch {
            return false;
        }
        let retries = data[HOT_OFF_PIN_RETRIES];
        if retries > MAX_PIN_RETRIES {
            return false;
        }
        let count = u32::from_le_bytes([
            data[HOT_OFF_SIGN_COUNT],
            data[HOT_OFF_SIGN_COUNT + 1],
            data[HOT_OFF_SIGN_COUNT + 2],
            data[HOT_OFF_SIGN_COUNT + 3],
        ]);
        self.global_sign_count = count;
        self.pin_retries = retries;
        true
    }

    pub fn find_by_cred_id(&self, cred_id: &[u8]) -> Option<usize> {
        self.creds[..self.cred_count]
            .iter()
            .position(|c| c.cred_id.as_slice() == cred_id)
    }

    pub fn add_credential(&mut self, cred: StoredCredential) -> Result<usize, ()> {
        if self.cred_count >= MAX_CREDENTIALS {
            return Err(());
        }
        self.creds[self.cred_count] = cred;
        self.cred_count += 1;
        Ok(self.cred_count - 1)
    }

    pub fn remove_credential(&mut self, index: usize) {
        if index >= self.cred_count {
            return;
        }
        for i in index..self.cred_count - 1 {
            self.creds[i] = self.creds[i + 1];
        }
        self.cred_count -= 1;
        // Wipe the duplicated private key left in the vacated slot before
        // zeroing the record.
        crate::crypto::zeroize(&mut self.creds[self.cred_count].private_key);
        self.creds[self.cred_count] = StoredCredential::default();
    }

    /// Wipe key material held in memory (credential private keys, PIN hash).
    pub fn wipe_secrets(&mut self) {
        for c in self.creds.iter_mut() {
            crate::crypto::zeroize(&mut c.private_key);
        }
        crate::crypto::zeroize(&mut self.pin_hash);
        crate::crypto::zeroize(&mut self.device_key);
    }

    pub fn clear(&mut self) {
        self.wipe_secrets();
        *self = Self::fresh();
    }

    /// Walk the state fields once and push them into `sink`.
    fn emit(&self, sink: &mut dyn ByteSink) {
        sink.push(&STATE_MAGIC);
        sink.push(&self.epoch.to_be_bytes());
        sink.push(&self.device_key);
        sink.push(&[u8::from(self.pin_set), self.pin_retries, self.uv_mode]);
        sink.push(&self.next_seq.to_be_bytes());
        let cfg = (u8::from(self.force_pin_change)) | (u8::from(self.always_uv) << 1);
        sink.push(&[
            self.cred_count as u8,
            self.min_pin_length,
            self.pin_len_codepoints,
            cfg,
        ]);
        sink.push(&self.global_sign_count.to_be_bytes());
        sink.push(&[self.min_pin_length_rp_count]);
        for h in self.min_pin_length_rp_hashes() {
            sink.push(h);
        }
        if self.pin_set {
            sink.push(&self.pin_hash);
        }
        for c in &self.creds[..self.cred_count] {
            sink.push(&c.cred_id);
            sink.push(&c.rp_id_hash);
            sink.push(&c.private_key);
            sink.push(&c.sign_count.to_be_bytes());
            sink.push(&c.seq.to_be_bytes());
            sink.push(&[c.flags, c.user_id_len]);
            sink.push(c.user_id());
            sink.push(&[c.user_name_len]);
            sink.push(c.user_name());
            sink.push(&[c.user_display_len]);
            sink.push(c.user_display());
            sink.push(&[c.cred_blob_len]);
            sink.push(c.cred_blob());
        }
        sink.push(&self.large_blob_len.to_be_bytes());
        sink.push(self.large_blob());
    }

    /// Serialize and atomically commit to `storage`.
    pub fn commit<S: Storage>(&self, storage: &mut S) -> Result<(), StorageError> {
        let total = self.serialized_len();
        if total > storage.capacity() || total > MAX_STATE_LEN {
            return Err(StorageError::Full);
        }
        storage.begin_commit(total)?;
        let mut sink = PageSink::new(storage);
        self.emit(&mut sink);
        let r = sink.finish();
        match r {
            Ok(()) => storage.finish_commit(),
            Err(e) => {
                storage.abort_commit();
                Err(e)
            }
        }
    }

    /// Load the latest committed snapshot. A device with no stored snapshot
    /// yields [`State::fresh`].
    pub fn load<S: Storage>(storage: &mut S) -> Result<Self, StorageError> {
        let total = storage.state_len();
        if total == 0 {
            return Ok(Self::fresh());
        }
        if total > storage.capacity() || total > MAX_STATE_LEN {
            return Err(StorageError::Corrupt);
        }
        let mut rd = StateReader::new(storage, total);
        let mut magic = [0u8; 4];
        rd.read_exact(&mut magic)?;
        if magic != STATE_MAGIC {
            return Err(StorageError::Corrupt);
        }
        let mut tmp4 = [0u8; 4];
        rd.read_exact(&mut tmp4)?;
        let epoch = u32::from_be_bytes(tmp4);
        let mut device_key = [0u8; 32];
        rd.read_exact(&mut device_key)?;
        let mut tmp2 = [0u8; 2];
        rd.read_exact(&mut tmp2)?;
        let pin_set = match tmp2[0] {
            0 => false,
            1 => true,
            _ => return Err(StorageError::Corrupt),
        };
        let pin_retries = tmp2[1];
        if pin_retries > MAX_PIN_RETRIES {
            return Err(StorageError::Corrupt);
        }
        let mut tmp3 = [0u8; 1];
        rd.read_exact(&mut tmp3)?;
        let uv_mode = tmp3[0];
        if uv_mode > UV_MODE_INTERNAL_PIN {
            return Err(StorageError::Corrupt);
        }
        rd.read_exact(&mut tmp4)?;
        let next_seq = u32::from_be_bytes(tmp4);
        let mut tmp1 = [0u8; 1];
        rd.read_exact(&mut tmp1)?;
        let cred_count = tmp1[0] as usize;
        if cred_count > MAX_CREDENTIALS {
            return Err(StorageError::Corrupt);
        }
        let mut state = Self::fresh();
        state.epoch = epoch;
        state.device_key = device_key;
        state.pin_set = pin_set;
        state.pin_retries = pin_retries;
        state.uv_mode = uv_mode;
        state.next_seq = next_seq.max(1);
        rd.read_exact(&mut tmp3)?;
        state.min_pin_length = tmp3[0];
        if state.min_pin_length < INITIAL_MIN_PIN_LENGTH || state.min_pin_length > MAX_PIN_LENGTH {
            return Err(StorageError::Corrupt);
        }
        rd.read_exact(&mut tmp3)?;
        state.pin_len_codepoints = tmp3[0];
        if state.pin_len_codepoints > MAX_PIN_LENGTH {
            return Err(StorageError::Corrupt);
        }
        rd.read_exact(&mut tmp3)?;
        state.force_pin_change = tmp3[0] & 1 != 0;
        state.always_uv = tmp3[0] & 2 != 0;
        rd.read_exact(&mut tmp4)?;
        state.global_sign_count = u32::from_be_bytes(tmp4);
        rd.read_exact(&mut tmp1)?;
        state.min_pin_length_rp_count = tmp1[0];
        if state.min_pin_length_rp_count as usize > MAX_MIN_PIN_LENGTH_RP_IDS {
            return Err(StorageError::Corrupt);
        }
        for i in 0..state.min_pin_length_rp_count as usize {
            rd.read_exact(&mut state.min_pin_length_rp_hashes[i])?;
        }
        if pin_set {
            rd.read_exact(&mut state.pin_hash)?;
        }
        for i in 0..cred_count {
            let mut c = StoredCredential::default();
            rd.read_exact(&mut c.cred_id)?;
            rd.read_exact(&mut c.rp_id_hash)?;
            rd.read_exact(&mut c.private_key)?;
            rd.read_exact(&mut tmp4)?;
            c.sign_count = u32::from_be_bytes(tmp4);
            rd.read_exact(&mut tmp4)?;
            c.seq = u32::from_be_bytes(tmp4);
            rd.read_exact(&mut tmp1)?;
            c.flags = tmp1[0];
            rd.read_exact(&mut tmp1)?;
            c.user_id_len = tmp1[0];
            if c.user_id_len as usize > MAX_USER_ID_LEN {
                return Err(StorageError::Corrupt);
            }
            rd.read_exact(&mut c.user_id[..c.user_id_len as usize])?;
            rd.read_exact(&mut tmp1)?;
            c.user_name_len = tmp1[0];
            if c.user_name_len as usize > MAX_USER_NAME_LEN {
                return Err(StorageError::Corrupt);
            }
            rd.read_exact(&mut c.user_name[..c.user_name_len as usize])?;
            rd.read_exact(&mut tmp1)?;
            c.user_display_len = tmp1[0];
            if c.user_display_len as usize > MAX_USER_DISPLAY_NAME_LEN {
                return Err(StorageError::Corrupt);
            }
            rd.read_exact(&mut c.user_display[..c.user_display_len as usize])?;
            rd.read_exact(&mut tmp1)?;
            c.cred_blob_len = tmp1[0];
            if c.cred_blob_len as usize > MAX_CRED_BLOB_LEN {
                return Err(StorageError::Corrupt);
            }
            rd.read_exact(&mut c.cred_blob[..c.cred_blob_len as usize])?;
            state.creds[i] = c;
            state.cred_count = i + 1;
        }
        let mut tmp2 = [0u8; 2];
        rd.read_exact(&mut tmp2)?;
        state.large_blob_len = u16::from_be_bytes(tmp2);
        if (state.large_blob_len as usize) < LARGE_BLOB_MIN_LEN
            || state.large_blob_len as usize > LARGE_BLOB_MAX_LEN
        {
            return Err(StorageError::Corrupt);
        }
        rd.read_exact(&mut state.large_blob[..state.large_blob_len as usize])?;
        rd.finish()?;
        Ok(state)
    }
}

impl StoredCredential {
    pub const fn default_const() -> Self {
        Self {
            cred_id: [0; 32],
            rp_id_hash: [0; 32],
            private_key: [0; 32],
            sign_count: 0,
            seq: 0,
            flags: 0,
            user_id_len: 0,
            user_id: [0; MAX_USER_ID_LEN],
            user_name_len: 0,
            user_name: [0; MAX_USER_NAME_LEN],
            user_display_len: 0,
            user_display: [0; MAX_USER_DISPLAY_NAME_LEN],
            cred_blob_len: 0,
            cred_blob: [0; MAX_CRED_BLOB_LEN],
        }
    }
}

/// Receives serialized state bytes.
trait ByteSink {
    fn push(&mut self, data: &[u8]);
}

/// Counts serialized bytes without touching storage.
struct SizeSink(usize);

impl ByteSink for SizeSink {
    fn push(&mut self, data: &[u8]) {
        self.0 += data.len();
    }
}

/// Accumulates serialized state into `PAGE_SIZE` pages and hands them to `Storage`.
struct PageSink<'a, S: Storage> {
    storage: &'a mut S,
    page: [u8; PAGE_SIZE],
    fill: usize,
    index: usize,
    err: Option<StorageError>,
}

impl<'a, S: Storage> PageSink<'a, S> {
    fn new(storage: &'a mut S) -> Self {
        Self {
            storage,
            page: [0; PAGE_SIZE],
            fill: 0,
            index: 0,
            err: None,
        }
    }

    fn flush(&mut self) -> Result<(), StorageError> {
        if self.fill == 0 {
            return Ok(());
        }
        // Zero-pad the tail of the last page.
        for b in &mut self.page[self.fill..] {
            *b = 0;
        }
        self.storage.write_page(self.index, &self.page)?;
        self.index += 1;
        self.fill = 0;
        Ok(())
    }

    fn finish(mut self) -> Result<(), StorageError> {
        match self.err.take() {
            Some(e) => Err(e),
            None => self.flush(),
        }
    }
}

impl<S: Storage> ByteSink for PageSink<'_, S> {
    fn push(&mut self, mut data: &[u8]) {
        while !data.is_empty() && self.err.is_none() {
            let n = core::cmp::min(PAGE_SIZE - self.fill, data.len());
            self.page[self.fill..self.fill + n].copy_from_slice(&data[..n]);
            self.fill += n;
            data = &data[n..];
            if self.fill == PAGE_SIZE {
                if let Err(e) = self.flush() {
                    self.err = Some(e);
                }
            }
        }
    }
}

/// Streaming reader over a committed snapshot (keeps a small refill buffer).
struct StateReader<'a, S: Storage> {
    storage: &'a mut S,
    total: usize,
    // Range of the snapshot already fetched from storage is [0, fetched).
    fetched: usize,
    buf: [u8; 64],
    buf_start: usize,
    buf_len: usize,
}

impl<'a, S: Storage> StateReader<'a, S> {
    fn new(storage: &'a mut S, total: usize) -> Self {
        Self {
            storage,
            total,
            fetched: 0,
            buf: [0; 64],
            buf_start: 0,
            buf_len: 0,
        }
    }

    fn read_exact(&mut self, out: &mut [u8]) -> Result<(), StorageError> {
        let mut done = 0;
        while done < out.len() {
            if self.buf_start == self.buf_len {
                let want = core::cmp::min(self.buf.len(), self.total.saturating_sub(self.fetched));
                if want == 0 {
                    return Err(StorageError::Corrupt);
                }
                let n = self.storage.read_state(self.fetched, &mut self.buf[..want])?;
                if n == 0 {
                    return Err(StorageError::Corrupt);
                }
                self.fetched += n;
                self.buf_start = 0;
                self.buf_len = n;
            }
            let n = core::cmp::min(out.len() - done, self.buf_len - self.buf_start);
            out[done..done + n]
                .copy_from_slice(&self.buf[self.buf_start..self.buf_start + n]);
            self.buf_start += n;
            done += n;
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), StorageError> {
        let consumed = self.fetched - (self.buf_len - self.buf_start);
        if consumed == self.total {
            Ok(())
        } else {
            Err(StorageError::Corrupt)
        }
    }
}

#[cfg(all(test, feature = "memory-storage"))]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    /// Page-based storage for tests: also checks the core only writes aligned pages.
    struct TestStorage {
        committed: Vec<u8>,
        pending: Vec<u8>,
        in_progress: bool,
        capacity: usize,
    }

    impl Storage for TestStorage {
        fn capacity(&self) -> usize {
            self.capacity
        }
        fn state_len(&mut self) -> usize {
            self.committed.len()
        }
        fn begin_commit(&mut self, total_len: usize) -> Result<(), StorageError> {
            if total_len > self.capacity {
                return Err(StorageError::Full);
            }
            self.pending = vec![0xEE; total_len];
            self.in_progress = true;
            Ok(())
        }
        fn write_page(&mut self, index: usize, page: &[u8; PAGE_SIZE]) -> Result<(), StorageError> {
            let start = index * PAGE_SIZE;
            if !self.in_progress || start >= self.pending.len() {
                return Err(StorageError::Io);
            }
            let end = core::cmp::min(start + PAGE_SIZE, self.pending.len());
            self.pending[start..end].copy_from_slice(&page[..end - start]);
            Ok(())
        }
        fn finish_commit(&mut self) -> Result<(), StorageError> {
            self.committed = core::mem::take(&mut self.pending);
            self.in_progress = false;
            Ok(())
        }
        fn abort_commit(&mut self) {
            self.in_progress = false;
        }
        fn read_state(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, StorageError> {
            if offset >= self.committed.len() {
                return Ok(0);
            }
            let n = core::cmp::min(out.len(), self.committed.len() - offset);
            out[..n].copy_from_slice(&self.committed[offset..offset + n]);
            Ok(n)
        }
        fn wipe(&mut self) -> Result<(), StorageError> {
            self.committed.clear();
            Ok(())
        }
    }

    fn storage() -> TestStorage {
        TestStorage {
            committed: Vec::new(),
            pending: Vec::new(),
            in_progress: false,
            capacity: 8192,
        }
    }

    #[test]
    fn fresh_roundtrip_is_empty_state() {
        let mut s = storage();
        let loaded = State::load(&mut s).unwrap();
        assert!(!loaded.pin_set);
        assert_eq!(loaded.cred_count, 0);
        assert_eq!(loaded.pin_retries, MAX_PIN_RETRIES);
    }

    #[test]
    fn roundtrip_full_state() {
        let mut st = State::fresh();
        st.pin_set = true;
        st.pin_hash = [0xAB; PIN_HASH_LEN];
        st.pin_retries = 5;
        for i in 0..3u8 {
            let mut c = StoredCredential::default();
            c.cred_id = [i + 1; 32];
            c.rp_id_hash = [0x55; 32];
            c.private_key = [0x77; 32];
            c.sign_count = 0x01020304;
            c.seq = i as u32 + 7;
            c.flags = CRED_FLAG_RK | (3 << CRED_PROTECT_SHIFT);
            c.user_id_len = 8;
            c.user_id[..8].copy_from_slice(b"user1234");
            c.user_name_len = 5;
            c.user_name[..5].copy_from_slice(b"alice");
            c.user_display_len = 5;
            c.user_display[..5].copy_from_slice(b"Alice");
            c.cred_blob_len = 4;
            c.cred_blob[..4].copy_from_slice(b"blob");
            c.flags |= CRED_FLAG_CRED_BLOB;
            st.add_credential(c).unwrap();
        }
        st.next_seq = 10;
        st.min_pin_length = 6;
        st.pin_len_codepoints = 8;
        st.force_pin_change = true;
        st.always_uv = true;
        st.global_sign_count = 42;
        st.min_pin_length_rp_count = 2;
        st.min_pin_length_rp_hashes[0] = [0x11; 32];
        st.min_pin_length_rp_hashes[1] = [0x22; 32];
        st.large_blob_len = 20;
        st.large_blob[..20].copy_from_slice(&[0x80; 20]);

        let mut s = storage();
        st.commit(&mut s).unwrap();
        assert_eq!(s.committed.len(), st.serialized_len());

        let loaded = State::load(&mut s).unwrap();
        assert_eq!(loaded.serialized_len(), st.serialized_len());
        assert!(loaded.pin_set);
        assert_eq!(loaded.pin_hash, [0xAB; 16]);
        assert_eq!(loaded.pin_retries, 5);
        assert_eq!(loaded.next_seq, 10);
        assert_eq!(loaded.cred_count, 3);
        assert_eq!(loaded.min_pin_length, 6);
        assert_eq!(loaded.pin_len_codepoints, 8);
        assert!(loaded.force_pin_change);
        assert!(loaded.always_uv);
        assert_eq!(loaded.global_sign_count, 42);
        assert_eq!(loaded.min_pin_length_rp_count, 2);
        assert_eq!(loaded.min_pin_length_rp_hashes[0], [0x11; 32]);
        assert_eq!(loaded.min_pin_length_rp_hashes[1], [0x22; 32]);
        assert_eq!(loaded.large_blob(), &[0x80u8; 20][..]);
        for i in 0..3 {
            let a = &st.creds[i];
            let b = &loaded.creds[i];
            assert_eq!(a.cred_id, b.cred_id);
            assert_eq!(a.rp_id_hash, b.rp_id_hash);
            assert_eq!(a.private_key, b.private_key);
            assert_eq!(a.sign_count, b.sign_count);
            assert_eq!(a.seq, b.seq);
            assert_eq!(a.flags, b.flags);
            assert_eq!(a.user_id(), b.user_id());
            assert_eq!(a.user_name(), b.user_name());
            assert_eq!(a.user_display(), b.user_display());
            assert_eq!(a.cred_blob(), b.cred_blob());
            assert!(b.has_cred_blob());
            assert_eq!(b.cred_protect(), 3);
            assert!(b.is_resident());
        }
    }

    #[test]
    fn multi_page_snapshot_and_corruption_detection() {
        let mut st = State::fresh();
        for i in 0..MAX_CREDENTIALS as u8 {
            let mut c = StoredCredential::default();
            c.cred_id = [i; 32];
            c.rp_id_hash = [0xAA; 32];
            c.private_key = [0xBB; 32];
            c.user_id_len = 64;
            c.user_id = [i + 1; 64];
            c.user_name_len = 32;
            c.user_name = [b'x'; 32];
            c.user_display_len = 32;
            c.user_display = [b'y'; 32];
            st.add_credential(c).unwrap();
        }
        assert!(st.serialized_len() > 3 * PAGE_SIZE);
        assert!(st.serialized_len() <= MAX_STATE_LEN);

        let mut s = storage();
        st.commit(&mut s).unwrap();
        let loaded = State::load(&mut s).unwrap();
        assert_eq!(loaded.cred_count, MAX_CREDENTIALS);
        assert_eq!(loaded.creds[MAX_CREDENTIALS - 1].user_id[63], MAX_CREDENTIALS as u8);

        // Truncation is detected.
        s.committed.truncate(s.committed.len() - 1);
        assert_eq!(State::load(&mut s).err(), Some(StorageError::Corrupt));
    }

    #[test]
    fn hot_record_applies_only_to_matching_epoch() {
        let mut st = State::fresh();
        st.global_sign_count = 7;
        st.pin_retries = 3;
        st.epoch = 5;
        let mut hot = st.hot_bytes();
        // Same epoch applies both fields.
        let mut loaded = State::fresh();
        loaded.epoch = 5;
        assert!(loaded.apply_hot(&hot));
        assert_eq!(loaded.global_sign_count, 7);
        assert_eq!(loaded.pin_retries, 3);

        // Different epoch is rejected, leaving the snapshot baseline intact.
        let mut stale = State::fresh();
        stale.epoch = 4;
        assert!(!stale.apply_hot(&hot));
        assert_eq!(stale.global_sign_count, 0);
        assert_eq!(stale.pin_retries, MAX_PIN_RETRIES);

        // Out-of-range retry count is rejected even with a matching epoch.
        hot[HOT_OFF_PIN_RETRIES] = MAX_PIN_RETRIES + 1;
        let mut bad = State::fresh();
        bad.epoch = 5;
        assert!(!bad.apply_hot(&hot));
        assert_eq!(bad.pin_retries, MAX_PIN_RETRIES);
    }

    #[test]
    fn randomized_states_roundtrip_through_storage() {
        let mut rng = 0x1234_5678_9ABC_DEF0u64;
        let next = |rng: &mut u64| {
            *rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (*rng >> 33) as u32
        };
        for case in 0..48u32 {
            let mut st = State::fresh();
            st.epoch = next(&mut rng);
            st.device_key = [next(&mut rng) as u8; 32];
            st.pin_set = next(&mut rng) & 1 != 0;
            st.pin_hash = [(next(&mut rng) as u8) ^ case as u8; PIN_HASH_LEN];
            st.pin_retries = (next(&mut rng) % (MAX_PIN_RETRIES as u32 + 1)) as u8;
            st.uv_mode = (next(&mut rng) & 1) as u8;
            st.next_seq = next(&mut rng);
            st.min_pin_length = 4 + (next(&mut rng) % 10) as u8;
            st.pin_len_codepoints = (next(&mut rng) % 64) as u8;
            st.force_pin_change = next(&mut rng) & 1 != 0;
            st.always_uv = next(&mut rng) & 1 != 0;
            st.global_sign_count = next(&mut rng);
            let rp_count = (next(&mut rng) % (MAX_MIN_PIN_LENGTH_RP_IDS as u32 + 1)) as usize;
            st.min_pin_length_rp_count = rp_count as u8;
            for i in 0..rp_count {
                for b in st.min_pin_length_rp_hashes[i].iter_mut() {
                    *b = next(&mut rng) as u8;
                }
            }
            let blob_len = LARGE_BLOB_MIN_LEN
                + (next(&mut rng) % (LARGE_BLOB_MAX_LEN - LARGE_BLOB_MIN_LEN + 1) as u32) as usize;
            st.large_blob_len = blob_len as u16;
            for i in 0..blob_len {
                st.large_blob[i] = next(&mut rng) as u8;
            }
            let cred_count = (next(&mut rng) % (MAX_CREDENTIALS as u32 + 1)) as usize;
            st.cred_count = cred_count;
            for i in 0..cred_count {
                let c = &mut st.creds[i];
                for b in c.cred_id.iter_mut() { *b = next(&mut rng) as u8; }
                for b in c.rp_id_hash.iter_mut() { *b = next(&mut rng) as u8; }
                for b in c.private_key.iter_mut() { *b = next(&mut rng) as u8; }
                c.sign_count = next(&mut rng);
                c.seq = next(&mut rng);
                c.flags = (next(&mut rng) & 0x03) as u8;
                c.user_id_len = (next(&mut rng) % (MAX_USER_ID_LEN as u32 + 1)) as u8;
                for b in c.user_id.iter_mut() { *b = next(&mut rng) as u8; }
                c.user_name_len = (next(&mut rng) % (MAX_USER_NAME_LEN as u32 + 1)) as u8;
                for b in c.user_name.iter_mut() { *b = next(&mut rng) as u8; }
                c.user_display_len = (next(&mut rng) % (MAX_USER_DISPLAY_NAME_LEN as u32 + 1)) as u8;
                for b in c.user_display.iter_mut() { *b = next(&mut rng) as u8; }
                c.cred_blob_len = (next(&mut rng) % (MAX_CRED_BLOB_LEN as u32 + 1)) as u8;
                for b in c.cred_blob.iter_mut() { *b = next(&mut rng) as u8; }
            }

            let mut s = storage();
            st.commit(&mut s).unwrap();
            let bytes = s.committed.clone();
            assert_eq!(bytes.len(), st.serialized_len());
            assert!(bytes.len() <= MAX_STATE_LEN);
            let loaded = State::load(&mut s).unwrap();
            let mut s2 = storage();
            loaded.commit(&mut s2).unwrap();
            assert_eq!(s2.committed, bytes, "case {case} did not roundtrip");
            assert_eq!(loaded.hot_bytes(), st.hot_bytes(), "hot mismatch in case {case}");
        }
    }
}
