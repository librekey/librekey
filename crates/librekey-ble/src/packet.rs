//! GATT byte chunk <-> 64-byte CTAPHID report conversion.
//!
//! The FIDO BLE transport carries the same 64-byte CTAPHID packets as USB
//! HID, but GATT writes/notifications are limited to `ATT_MTU - 3` bytes
//! (20 bytes on the default MTU 23, 64+ on larger MTUs). These helpers are
//! independent of which backend provides the GATT stream.

use crate::{BleError, REPORT_SIZE};

/// Default ATT MTU (BLE 4.0 minimum).
pub const ATT_MTU_MIN: u16 = 23;
/// Usable payload per GATT write/notification: `MTU - 3` (opcode + handle).
pub const fn chunk_len_for_mtu(mtu: u16) -> usize {
    let mtu = if mtu < ATT_MTU_MIN { ATT_MTU_MIN } else { mtu };
    (mtu - 3) as usize
}

/// Iterator splitting one 64-byte CTAPHID report into GATT-sized chunks.
pub struct BleReportSplitter<'a> {
    report: &'a [u8; REPORT_SIZE],
    chunk: usize,
    offset: usize,
}

impl<'a> BleReportSplitter<'a> {
    pub fn new(report: &'a [u8; REPORT_SIZE], mtu: u16) -> Self {
        Self {
            report,
            chunk: chunk_len_for_mtu(mtu),
            offset: 0,
        }
    }

    /// Number of GATT writes needed for this report at the given MTU.
    pub fn count(&self) -> usize {
        let n = REPORT_SIZE - self.offset;
        (n + self.chunk - 1) / self.chunk
    }

    /// Next chunk, or `None` when the whole report has been emitted.
    pub fn next_chunk(&mut self) -> Option<&'a [u8]> {
        if self.offset >= REPORT_SIZE {
            return None;
        }
        let end = core::cmp::min(self.offset + self.chunk, REPORT_SIZE);
        let out = &self.report[self.offset..end];
        self.offset = end;
        Some(out)
    }
}

/// Reassembles 64-byte CTAPHID reports from GATT writes/notifications.
pub struct BleReportAssembler {
    buf: [u8; REPORT_SIZE],
    len: usize,
}

impl BleReportAssembler {
    pub const fn new() -> Self {
        Self {
            buf: [0; REPORT_SIZE],
            len: 0,
        }
    }

    /// Drop any partial report (e.g. after a disconnect or timeout).
    pub fn reset(&mut self) {
        self.len = 0;
    }

    /// True while a report is partially received.
    pub fn is_partial(&self) -> bool {
        self.len != 0
    }

    /// Feed one GATT chunk. Returns `Ok(Some(report))` when 64 bytes are
    /// complete, `Ok(None)` when more chunks are needed, and `Err(Frame)`
    /// when the chunk would overflow a report (the partial report is
    /// discarded).
    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<[u8; REPORT_SIZE]>, BleError> {
        if chunk.is_empty() {
            return Ok(None);
        }
        if self.len + chunk.len() > REPORT_SIZE {
            self.reset();
            return Err(BleError::Frame);
        }
        self.buf[self.len..self.len + chunk.len()].copy_from_slice(chunk);
        self.len += chunk.len();
        if self.len == REPORT_SIZE {
            let out = self.buf;
            self.len = 0;
            Ok(Some(out))
        } else {
            Ok(None)
        }
    }
}

impl Default for BleReportAssembler {
    fn default() -> Self {
        Self::new()
    }
}
