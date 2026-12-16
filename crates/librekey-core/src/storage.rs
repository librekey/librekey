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
}

#[cfg(feature = "memory-storage")]
impl MemoryStorage {
    pub fn new(capacity: usize) -> Self {
        Self {
            committed: alloc::vec::Vec::new(),
            pending: alloc::vec::Vec::new(),
            in_progress: false,
            capacity,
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
        Ok(())
    }
}