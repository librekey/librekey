//! Persistent state storage seam.
//!
//! The core stores a single serialized snapshot of its state (PIN + resident
//! credentials + counters). The platform's [`Storage`] implementation must
//! make `begin_commit`/`write_page`/`finish_commit` atomic with respect to
//! power loss: after a reset the most recent *completed* snapshot must be
//! what `read_state` returns. Partial writes must never corrupt the previous
//! snapshot.

use crate::error::StorageError;

/// Fixed page granularity used by snapshot commits. Matches the 256-byte fast
/// program/erase page of the WCH CH32V20x flash, but any storage can use it.
pub const PAGE_SIZE: usize = 256;

/// Payload capacity of one page (page minus the per-page header used by
/// flash-like implementations). The core never assumes more than this.
pub const PAGE_PAYLOAD: usize = 240;

/// Size of the frequently-updated "hot" metadata record kept apart from the
/// main snapshot.
///
/// Layout (little-endian): `global_sign_count u32 | pin_retries u8 |
/// reserved [u8; 3] | epoch u32`. Keeping these two fields out of the snapshot
/// lets a login persist in a tiny append instead of rewriting the whole
/// credential table (and, on flash, erasing a bank on almost every assertion).
///
/// `epoch` mirrors [`crate::state::State`]'s snapshot epoch: a hot record is
/// only applied when its epoch matches the snapshot, so records left over
/// from an older snapshot can never shadow newer values folded into a full
/// commit.
pub const HOT_DATA_LEN: usize = 12;
/// Byte offset of `global_sign_count` inside a hot record.
pub const HOT_OFF_SIGN_COUNT: usize = 0;
/// Byte offset of `pin_retries` inside a hot record.
pub const HOT_OFF_PIN_RETRIES: usize = 4;
/// Byte offset of the snapshot epoch inside a hot record.
pub const HOT_OFF_EPOCH: usize = 8;

pub trait Storage {
    /// Largest snapshot (in bytes) that can be committed.
    fn capacity(&self) -> usize;

    /// Length of the currently committed snapshot, or 0 if nothing is stored.
    fn state_len(&mut self) -> usize;

    /// Start a new snapshot of `total_len` bytes. The new snapshot replaces the
    /// previous one only when [`Storage::finish_commit`] succeeds.
    fn begin_commit(&mut self, total_len: usize) -> Result<(), StorageError>;

    /// Write page `index` (0-based) of the snapshot being committed.
    /// `page` holds `PAGE_SIZE` bytes; the last page is zero padded.
    fn write_page(&mut self, index: usize, page: &[u8; PAGE_SIZE]) -> Result<(), StorageError>;

    /// Finish and atomically publish the snapshot.
    fn finish_commit(&mut self) -> Result<(), StorageError>;

    /// Discard an in-progress commit (caller aborted, no power loss).
    fn abort_commit(&mut self);

    /// Copy committed snapshot bytes starting at `offset` into `out`.
    /// Returns the number of bytes copied (may be less than `out.len()` at EOF,
    /// 0 when `offset >= state_len`).
    fn read_state(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, StorageError>;

    /// Erase all committed state (factory reset).
    fn wipe(&mut self) -> Result<(), StorageError>;

    /// Whether the medium holds snapshot data that cannot be read back (no
    /// complete record and at least one damaged page). The core then locks
    /// itself as after a load error instead of starting empty.
    fn snapshot_corrupt(&self) -> bool {
        false
    }

    /// Whether this storage provides a dedicated hot metadata region.
    ///
    /// Returning `false` (the default) makes the core fall back to rewriting
    /// the full snapshot for every change.
    fn supports_hot(&self) -> bool {
        false
    }

    /// Append a new hot metadata record (only called when
    /// [`Storage::supports_hot`] is true). Implementations must keep the
    /// previous record intact until the new one is completely written so a
    /// power loss never yields a torn or regressed value.
    ///
    /// Returns [`StorageError::Full`] when the hot region has no free slot.
    /// The core reacts by folding the hot values into a full snapshot commit
    /// and then calling [`Storage::clear_hot`]; implementations must therefore
    /// never erase the region themselves on write.
    fn write_hot(&mut self, _data: &[u8; HOT_DATA_LEN]) -> Result<(), StorageError> {
        Err(StorageError::Io)
    }

    /// Read the most recent hot metadata record into `out`. Returns `false`
    /// when the storage has no valid hot record (fresh device, or a record
    /// was never written).
    fn read_hot(&mut self, _out: &mut [u8; HOT_DATA_LEN]) -> bool {
        false
    }

    /// Drop all hot records. Only called after a full snapshot commit has
    /// folded the current hot values into the snapshot, so losing the region
    /// at any point falls back to an up-to-date baseline.
    fn clear_hot(&mut self) -> Result<(), StorageError> {
        Ok(())
    }

    /// Whether the storage exposes a dedicated region for the large-blob
    /// array (CTAP 2.1 §6.10).
    ///
    /// Returning `true` lets the core keep large-blob updates out of the
    /// credential snapshot: the snapshot omits the blob (format version 7)
    /// and the blob is committed through [`Storage::commit_large_blob`].
    /// Returning `false` (default, used by flash geometries without a spare
    /// erase unit) keeps the blob embedded in the legacy v6 snapshot.
    fn supports_large_blobs(&self) -> bool {
        false
    }

    /// Atomically replace the dedicated large-blob array. Implementations
    /// must keep the previous array intact until the new one is complete so
    /// a power loss cannot lose both.
    fn commit_large_blob(&mut self, _data: &[u8]) -> Result<(), StorageError> {
        Err(StorageError::Io)
    }

    /// Copy the committed large-blob array into `out`, returning its length
    /// (0 when no array has been stored).
    fn read_large_blob(&mut self, _out: &mut [u8]) -> Result<usize, StorageError> {
        Err(StorageError::Io)
    }
}

/// In-RAM reference implementation, used by host tests and simulation.
/// Requires the `memory-storage` feature (host builds only).
#[cfg(feature = "memory-storage")]
#[derive(Clone, Default)]
pub struct MemoryStorage {
    committed: alloc::vec::Vec<u8>,
    pending: alloc::vec::Vec<u8>,
    in_progress: bool,
    capacity: usize,
    hot: Option<[u8; HOT_DATA_LEN]>,
    large_blob: Option<alloc::vec::Vec<u8>>,
}

#[cfg(feature = "memory-storage")]
impl MemoryStorage {
    pub fn new(capacity: usize) -> Self {
        Self {
            committed: alloc::vec::Vec::new(),
            pending: alloc::vec::Vec::new(),
            in_progress: false,
            capacity,
            hot: None,
            large_blob: None,
        }
    }
}

#[cfg(feature = "memory-storage")]
impl Storage for MemoryStorage {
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
        self.pending.clear();
        self.pending.resize(total_len, 0);
        self.in_progress = true;
        Ok(())
    }

    fn write_page(&mut self, index: usize, page: &[u8; PAGE_SIZE]) -> Result<(), StorageError> {
        if !self.in_progress {
            return Err(StorageError::Io);
        }
        let start = index * PAGE_SIZE;
        if start >= self.pending.len() {
            return Err(StorageError::Io);
        }
        let end = core::cmp::min(start + PAGE_SIZE, self.pending.len());
        self.pending[start..end].copy_from_slice(&page[..end - start]);
        Ok(())
    }

    fn finish_commit(&mut self) -> Result<(), StorageError> {
        if !self.in_progress {
            return Err(StorageError::Io);
        }
        core::mem::swap(&mut self.committed, &mut self.pending);
        self.in_progress = false;
        Ok(())
    }

    fn abort_commit(&mut self) {
        self.in_progress = false;
        self.pending.clear();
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
        self.pending.clear();
        self.in_progress = false;
        self.hot = None;
        self.large_blob = None;
        Ok(())
    }

    fn supports_large_blobs(&self) -> bool {
        true
    }

    fn commit_large_blob(&mut self, data: &[u8]) -> Result<(), StorageError> {
        if data.is_empty() || data.len() > crate::state::LARGE_BLOB_MAX_LEN {
            return Err(StorageError::Full);
        }
        self.large_blob = Some(data.to_vec());
        Ok(())
    }

    fn read_large_blob(&mut self, out: &mut [u8]) -> Result<usize, StorageError> {
        let Some(blob) = self.large_blob.as_ref() else {
            return Ok(0);
        };
        let n = core::cmp::min(out.len(), blob.len());
        out[..n].copy_from_slice(&blob[..n]);
        Ok(n)
    }

    fn supports_hot(&self) -> bool {
        true
    }

    fn write_hot(&mut self, data: &[u8; HOT_DATA_LEN]) -> Result<(), StorageError> {
        self.hot = Some(*data);
        Ok(())
    }

    fn read_hot(&mut self, out: &mut [u8; HOT_DATA_LEN]) -> bool {
        match self.hot {
            Some(h) => {
                *out = h;
                true
            }
            None => false,
        }
    }

    fn clear_hot(&mut self) -> Result<(), StorageError> {
        self.hot = None;
        Ok(())
    }
}

#[cfg(feature = "memory-storage")]
impl MemoryStorage {
    /// Test helper: bytes of the committed cold snapshot.
    #[doc(hidden)]
    pub fn committed_bytes(&self) -> &[u8] {
        &self.committed
    }

    /// Test helper: flip every bit of byte `offset` in the committed snapshot
    /// to simulate bit rot / a corrupted snapshot.
    #[doc(hidden)]
    pub fn corrupt_committed_byte(&mut self, offset: usize) {
        if let Some(b) = self.committed.get_mut(offset) {
            *b ^= 0xFF;
        }
    }
}
