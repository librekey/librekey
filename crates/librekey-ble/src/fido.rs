//! FIDO CTAP2-over-BLE transport binding (wire frames + CTAPHID bridge).
//!
//! The CTAP2 BLE transport does **not** speak CTAPHID on the wire. It uses
//! the FIDO service (`0xFFFD`) with four characteristics and its own frame
//! format (CTAP 2.x §"Bluetooth Smart / LE"):
//!
//! * `fidoControlPoint` (`f1d0fff1-…`) — host writes request fragments;
//! * `fidoStatus` (`f1d0fff2-…`) — device notifies response fragments;
//! * `fidoControlPointLength` (`f1d0fff3-…`) — u16 LE max single write;
//! * `fidoServiceRevisionBitfield` (`f1d0fff4-…`) — `0x20` selects FIDO2.
//!
//! Frame layout: an *initialization fragment* starts with `CMD` (bit 7 set)
//! followed by the 16-bit big-endian payload length and up to `maxLen - 3`
//! bytes of data; *continuation fragments* start with `SEQ` (`0x00..=0x7F`,
//! bit 7 clear, wrapping) followed by up to `maxLen - 1` data bytes.
//! Request/response commands: `PING 0x81`, `KEEPALIVE 0x82`, `MSG 0x83`,
//! `CANCEL 0xBE`, `ERROR 0xBF`.
//!
//! Internally librekey keeps the CTAPHID link layer in `librekey-core`
//! (channels, CBOR dispatch, CANCEL, keepalive), so this module provides:
//!
//! * [`FidoFrameAssembler`] / [`FidoFrameSplitter`] — GATT write/notify chunks
//!   ↔ complete FIDO frames;
//! * [`CtapBleBridge`] — translates complete FIDO frames to/from the 64-byte
//!   CTAPHID reports that [`librekey_core::router::Router`] expects on
//!   `TransportId::Ble`. The bridge performs a synthetic CTAPHID `INIT`
//!   handshake with the router when a BLE link comes up and then maps
//!   `MSG` ↔ `CBOR`, `CANCEL` ↔ `CANCEL`, `KEEPALIVE`, `ERROR` and `PING`.
//!
//! The core stays transport-agnostic and the wire format matches the FIDO
//! specification, so real BLE hosts (browsers/OS FIDO stacks) interoperate.

use crate::{BleError, REPORT_SIZE};

// ---- FIDO BLE GATT service -------------------------------------------------

/// 16-bit FIDO service UUID (`0xFFFD`), advertised in the advertising data.
pub const SERVICE_UUID16: u16 = 0xFFFD;
/// `fidoControlPoint` — write (with or without response).
pub const CHAR_CONTROL_POINT_UUID: &str = "f1d0fff1-deaa-ecee-b42f-c9ba7ed623bb";
/// `fidoStatus` — notify.
pub const CHAR_STATUS_UUID: &str = "f1d0fff2-deaa-ecee-b42f-c9ba7ed623bb";
/// `fidoControlPointLength` — read, u16 LE.
pub const CHAR_CONTROL_POINT_LENGTH_UUID: &str = "f1d0fff3-deaa-ecee-b42f-c9ba7ed623bb";
/// `fidoServiceRevisionBitfield` — read/write, bit 5 of byte 0 = FIDO2.
pub const CHAR_SERVICE_REVISION_BITFIELD_UUID: &str = "f1d0fff4-deaa-ecee-b42f-c9ba7ed623bb";

/// Value of `fidoControlPointLength` (max single write, 20..=512).
pub const CONTROL_POINT_LENGTH: u16 = 512;
/// `fidoServiceRevisionBitfield` value: FIDO2 only (`0b0010_0000`).
pub const SERVICE_REVISION_FIDO2: u8 = 0x20;

// ---- FIDO frame commands ---------------------------------------------------

pub const CMD_PING: u8 = 0x81;
pub const CMD_KEEPALIVE: u8 = 0x82;
pub const CMD_MSG: u8 = 0x83;
pub const CMD_CANCEL: u8 = 0xBE;
pub const CMD_ERROR: u8 = 0xBF;

/// FIDO BLE KEEPALIVE payload statuses.
pub const KEEPALIVE_PROCESSING: u8 = 0x01;
pub const KEEPALIVE_UP_NEEDED: u8 = 0x02;

/// FIDO BLE ERROR payload codes (same numbering as the CTAPHID link errors).
pub const ERR_INVALID_CMD: u8 = 0x01;
pub const ERR_INVALID_PAR: u8 = 0x02;
pub const ERR_INVALID_LEN: u8 = 0x03;
pub const ERR_INVALID_SEQ: u8 = 0x04;
pub const ERR_MSG_TIMEOUT: u8 = 0x05;
pub const ERR_CHANNEL_BUSY: u8 = 0x06;
pub const ERR_INVALID_CHANNEL: u8 = 0x0B;

/// Maximum FIDO frame payload carried over BLE (`maxMsgSize`).
pub const MAX_FRAME_LEN: usize = 1024;

// ---- GATT chunk <-> frame --------------------------------------------------

/// Reassembles complete FIDO frames from GATT writes (or notifications).
pub struct FidoFrameAssembler {
    buf: [u8; MAX_FRAME_LEN],
    len: usize,
    total: usize,
    cmd: u8,
    active: bool,
    next_seq: u8,
}

impl FidoFrameAssembler {
    pub const fn new() -> Self {
        Self {
            buf: [0; MAX_FRAME_LEN],
            len: 0,
            total: 0,
            cmd: 0,
            active: false,
            next_seq: 0,
        }
    }

    /// Drop any partially received frame.
    pub fn reset(&mut self) {
        self.active = false;
        self.len = 0;
        self.total = 0;
    }

    pub fn is_partial(&self) -> bool {
        self.active
    }

    /// Feed one GATT chunk. Returns the complete `(cmd, payload)` when the
    /// frame is done. Malformed fragments (short init, oversized length,
    /// wrong sequence, overflow) reset the assembler and return
    /// `Err(BleError::Frame)`.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<(u8, &[u8])>, BleError> {
        let Some(&first) = chunk.first() else {
            return Ok(None);
        };
        if first & 0x80 != 0 {
            // Initialization fragment: CMD | HLEN | LLEN | data
            if chunk.len() < 3 || self.active {
                // An init fragment while another frame is partial aborts it.
                self.reset();
                return Err(BleError::Frame);
            }
            let total = u16::from_be_bytes([chunk[1], chunk[2]]) as usize;
            let data = &chunk[3..];
            if total > MAX_FRAME_LEN || data.len() > total {
                self.reset();
                return Err(BleError::Frame);
            }
            self.cmd = first;
            self.total = total;
            self.len = data.len();
            self.buf[..data.len()].copy_from_slice(data);
            self.next_seq = 0;
            if self.len == total {
                self.active = false;
                return Ok(Some((self.cmd, &self.buf[..self.total])));
            }
            self.active = true;
            Ok(None)
        } else {
            // Continuation fragment: SEQ | data
            if !self.active || first != self.next_seq || chunk.len() <= 1 {
                self.reset();
                return Err(BleError::Frame);
            }
            let data = &chunk[1..];
            let need = self.total - self.len;
            if data.len() > need {
                self.reset();
                return Err(BleError::Frame);
            }
            self.buf[self.len..self.len + data.len()].copy_from_slice(data);
            self.len += data.len();
            self.next_seq = (self.next_seq + 1) & 0x7F;
            if self.len == self.total {
                self.active = false;
                return Ok(Some((self.cmd, &self.buf[..self.total])));
            }
            Ok(None)
        }
    }
}

impl Default for FidoFrameAssembler {
    fn default() -> Self {
        Self::new()
    }
}

/// Splits one FIDO frame into GATT-sized fragments (init + continuations).
pub struct FidoFrameSplitter<'a> {
    cmd: u8,
    data: &'a [u8],
    max_len: usize,
    offset: usize,
    seq: u8,
    started: bool,
    done: bool,
}

impl<'a> FidoFrameSplitter<'a> {
    /// `max_len` is the maximum bytes per GATT write/notification
    /// (`min(ATT_MTU - 3, controlPointLength)`); it is clamped to at least 4
    /// so an init header plus one data byte always fits.
    pub fn new(cmd: u8, data: &'a [u8], max_len: usize) -> Self {
        Self {
            cmd,
            data,
            max_len: if max_len < 4 { 4 } else { max_len },
            offset: 0,
            seq: 0,
            started: false,
            done: false,
        }
    }

    /// Next fragment written into `out` (which must be at least `max_len`
    /// bytes for full-size chunks; a smaller buffer just yields smaller
    /// chunks). Returns `None` when the frame is fully emitted.
    pub fn next_chunk<'b>(&mut self, out: &'b mut [u8]) -> Option<&'b [u8]> {
        if self.done {
            return None;
        }
        let cap = core::cmp::min(self.max_len, out.len());
        if !self.started {
            self.started = true;
            let n = core::cmp::min(self.data.len(), cap.saturating_sub(3));
            out[0] = self.cmd;
            out[1] = (self.data.len() >> 8) as u8;
            out[2] = (self.data.len() & 0xFF) as u8;
            out[3..3 + n].copy_from_slice(&self.data[..n]);
            self.offset = n;
            if self.offset >= self.data.len() {
                self.done = true;
            }
            Some(&out[..3 + n])
        } else {
            let n = core::cmp::min(self.data.len() - self.offset, cap.saturating_sub(1));
            out[0] = self.seq;
            out[1..1 + n].copy_from_slice(&self.data[self.offset..self.offset + n]);
            self.offset += n;
            self.seq = (self.seq + 1) & 0x7F;
            if self.offset >= self.data.len() {
                self.done = true;
            }
            Some(&out[..1 + n])
        }
    }
}

// ---- CTAPHID <-> FIDO bridge ----------------------------------------------

/// CTAPHID report size for the router (internal, 64 bytes like USB HID).
pub const HID_REPORT_SIZE: usize = REPORT_SIZE;

/// Maximum 64-byte CTAPHID reports a 1024-byte CBOR message expands to
/// (init carries 57 bytes, each continuation 59: 57 + 17 * 59 >= 1024).
pub const MAX_MSG_REPORTS: usize = 18;

// CTAPHID command codes (per spec: initial packet = command | 0x80,
// continuation packet = 7-bit sequence number).
const HID_CMD_PING: u8 = 0x01;
const HID_CMD_INIT: u8 = 0x06;
const HID_CMD_CBOR: u8 = 0x10;
const HID_CMD_CANCEL: u8 = 0x11;
const HID_CMD_KEEPALIVE: u8 = 0x3B;
const HID_CMD_ERROR: u8 = 0x3F;
const HID_ERR_INVALID_CMD: u8 = 0x01;
const HID_ERR_MSG_CANCELED: u8 = 0x2D;
const CTAPHID_BROADCAST_CID: u32 = 0xFFFF_FFFF;

/// Result of feeding one host request frame to the bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostOutcome {
    /// Nothing to send or forward (e.g. unknown/duplicate event).
    Ignore,
    /// `n` CTAPHID reports were written to the caller's output array; feed
    /// each report to `Router::on_report(TransportId::Ble, ..)` in order.
    Reports(usize),
    /// Reply to the host immediately with `cmd` and the payload available
    /// from [`CtapBleBridge::frame`].
    Reply { cmd: u8 },
}

/// Bridges the FIDO BLE frame wire format and the router's CTAPHID reports.
pub struct CtapBleBridge {
    /// CTAPHID channel allocated by the router during the synthetic INIT.
    cid: Option<u32>,
    init_nonce: [u8; 8],
    // Host MSG -> CTAPHID CBOR reports.
    // (no state needed beyond the message being forwarded)
    // Router CTAPHID reports -> FIDO response frame.
    tx_active: bool,
    tx_cid: u32,
    tx_cmd: u8,
    tx_total: usize,
    tx_got: usize,
    tx_seq: u8,
    /// Payload of the last outgoing frame (also used for local replies).
    frame_buf: [u8; MAX_FRAME_LEN],
    frame_cmd: u8,
    frame_len: usize,
}

impl CtapBleBridge {
    pub const fn new() -> Self {
        Self {
            cid: None,
            init_nonce: [0x4C, 0x4B, 0x42, 0x4C, 0x45, 0x31, 0x30, 0x31],
            tx_active: false,
            tx_cid: 0,
            tx_cmd: 0,
            tx_total: 0,
            tx_got: 0,
            tx_seq: 0,
            frame_buf: [0; MAX_FRAME_LEN],
            frame_cmd: 0,
            frame_len: 0,
        }
    }

    pub fn is_link_ready(&self) -> bool {
        self.cid.is_some()
    }

    /// Channel currently bound by the synthetic INIT, if any.
    pub fn cid(&self) -> Option<u32> {
        self.cid
    }

    /// Forget all per-connection state (call on disconnect).
    pub fn reset(&mut self) {
        self.cid = None;
        self.tx_active = false;
        self.tx_got = 0;
        self.tx_total = 0;
        self.frame_len = 0;
    }

    /// Start a fresh link: resets state and fills `out` with the synthetic
    /// CTAPHID `INIT` report (broadcast CID) that must be passed to
    /// `Router::on_report(TransportId::Ble, ..)`. The router's INIT response
    /// is later swallowed by [`Self::device_report`], which records the
    /// allocated channel id.
    pub fn link_up<'a>(&mut self, out: &'a mut [u8; HID_REPORT_SIZE]) -> &'a [u8; HID_REPORT_SIZE] {
        self.reset();
        self.init_nonce[7] = self.init_nonce[7].wrapping_add(1);
        out.fill(0);
        out[0..4].copy_from_slice(&CTAPHID_BROADCAST_CID.to_be_bytes());
        out[4] = 0x80 | HID_CMD_INIT;
        out[5..7].copy_from_slice(&8u16.to_be_bytes());
        out[7..15].copy_from_slice(&self.init_nonce);
        out
    }

    /// Payload of the last frame produced by [`Self::device_report`] or
    /// returned as [`HostOutcome::Reply`].
    pub fn frame(&self) -> (u8, &[u8]) {
        (self.frame_cmd, &self.frame_buf[..self.frame_len])
    }

    fn set_reply(&mut self, cmd: u8, data: &[u8]) -> HostOutcome {
        self.frame_cmd = cmd;
        let n = core::cmp::min(data.len(), self.frame_buf.len());
        self.frame_buf[..n].copy_from_slice(&data[..n]);
        self.frame_len = n;
        HostOutcome::Reply { cmd }
    }

    fn set_error(&mut self, code: u8) -> HostOutcome {
        self.frame_cmd = CMD_ERROR;
        self.frame_buf[0] = code;
        self.frame_len = 1;
        HostOutcome::Reply { cmd: CMD_ERROR }
    }

    /// Feed one complete FIDO request frame received from the host.
    pub fn host_frame(
        &mut self,
        cmd: u8,
        data: &[u8],
        out: &mut [[u8; HID_REPORT_SIZE]; MAX_MSG_REPORTS],
    ) -> HostOutcome {
        match cmd {
            CMD_PING => {
                if data.len() > MAX_FRAME_LEN {
                    self.set_error(ERR_INVALID_LEN)
                } else {
                    self.set_reply(CMD_PING, data)
                }
            }
            CMD_MSG => {
                if data.is_empty() || data.len() > MAX_FRAME_LEN {
                    self.set_error(ERR_INVALID_LEN)
                } else if let Some(cid) = self.cid {
                    let n = pack_hid_message(cid, HID_CMD_CBOR, data, out);
                    HostOutcome::Reports(n)
                } else {
                    self.set_error(ERR_CHANNEL_BUSY)
                }
            }
            CMD_CANCEL => {
                // CANCEL never gets a frame of its own; the router answers
                // the pending request with CTAPHID ERROR(ERR_MSG_CANCELED),
                // which the bridge maps to a MSG response carrying
                // CTAP2_ERR_KEEPALIVE_CANCEL.
                if let Some(cid) = self.cid {
                    out[0].fill(0);
                    out[0][0..4].copy_from_slice(&cid.to_be_bytes());
                    out[0][4] = 0x80 | HID_CMD_CANCEL;
                    let len = 0u16.to_be_bytes();
                    out[0][5..7].copy_from_slice(&len);
                    HostOutcome::Reports(1)
                } else {
                    HostOutcome::Ignore
                }
            }
            _ => self.set_error(ERR_INVALID_CMD),
        }
    }

    /// Feed one 64-byte CTAPHID report produced by the router for BLE.
    /// Returns `Some((cmd, payload))` (also available via [`Self::frame`])
    /// when a complete FIDO response frame is ready to notify to the host.
    pub fn device_report(&mut self, report: &[u8; HID_REPORT_SIZE]) -> Option<(u8, &[u8])> {
        let cid = u32::from_be_bytes([report[0], report[1], report[2], report[3]]);
        let b4 = report[4];
        let mut complete: Option<(u32, u8, usize)> = None;
        if b4 & 0x80 != 0 {
            // Initial packet: CID | CMD (bit 7 set) | BCNT | DATA (57 bytes)
            let cmd = b4 & 0x7F;
            let bcnt = u16::from_be_bytes([report[5], report[6]]) as usize;
            if bcnt > MAX_FRAME_LEN {
                self.tx_active = false;
                return None;
            }
            let n = core::cmp::min(57, bcnt);
            self.frame_buf[..n].copy_from_slice(&report[7..7 + n]);
            if n == bcnt {
                complete = Some((cid, cmd, bcnt));
            } else {
                self.tx_active = true;
                self.tx_cid = cid;
                self.tx_cmd = cmd;
                self.tx_total = bcnt;
                self.tx_got = n;
                self.tx_seq = 0;
            }
        } else {
            // Continuation packet: CID | SEQ (bit 7 clear) | DATA (59 bytes)
            let seq = b4 & 0x7F;
            if !self.tx_active || self.tx_cid != cid || seq != self.tx_seq {
                self.tx_active = false;
                return None;
            }
            let need = self.tx_total - self.tx_got;
            let n = core::cmp::min(need, 59);
            self.frame_buf[self.tx_got..self.tx_got + n].copy_from_slice(&report[5..5 + n]);
            self.tx_got += n;
            self.tx_seq = (self.tx_seq + 1) & 0x7F;
            if self.tx_got >= self.tx_total {
                self.tx_active = false;
                complete = Some((self.tx_cid, self.tx_cmd, self.tx_total));
            }
        }

        let (cid, cmd, len) = complete?;
        // The synthetic INIT handshake response only binds the channel id.
        if cmd == HID_CMD_INIT {
            if len >= 17 {
                let assigned = u32::from_be_bytes([
                    self.frame_buf[8],
                    self.frame_buf[9],
                    self.frame_buf[10],
                    self.frame_buf[11],
                ]);
                if assigned != CTAPHID_BROADCAST_CID {
                    self.cid = Some(assigned);
                }
            }
            self.frame_len = 0;
            return None;
        }
        // Drop stale reports (e.g. a response racing with disconnect/reset).
        if self.cid != Some(cid) {
            self.frame_len = 0;
            return None;
        }
        match cmd {
            HID_CMD_CBOR | HID_CMD_PING => {
                // CBOR → MSG response; PING → PING response.
                self.frame_cmd = if cmd == HID_CMD_CBOR {
                    CMD_MSG
                } else {
                    CMD_PING
                };
                self.frame_len = len;
                Some((self.frame_cmd, &self.frame_buf[..self.frame_len]))
            }
            HID_CMD_KEEPALIVE => {
                let status = self.frame_buf[0];
                let mapped = if status == 2 {
                    KEEPALIVE_UP_NEEDED
                } else {
                    KEEPALIVE_PROCESSING
                };
                self.frame_buf[0] = mapped;
                self.frame_cmd = CMD_KEEPALIVE;
                self.frame_len = 1;
                Some((CMD_KEEPALIVE, &self.frame_buf[..1]))
            }
            HID_CMD_ERROR => {
                let code = self.frame_buf[0];
                if code == HID_ERR_MSG_CANCELED {
                    // A cancelled CTAP2 request is a normal MSG response with
                    // status CTAP2_ERR_KEEPALIVE_CANCEL (0x2D).
                    self.frame_buf[0] = code;
                    self.frame_cmd = CMD_MSG;
                    self.frame_len = 1;
                    Some((CMD_MSG, &self.frame_buf[..1]))
                } else {
                    self.frame_buf[0] = map_hid_error(code);
                    self.frame_cmd = CMD_ERROR;
                    self.frame_len = 1;
                    Some((CMD_ERROR, &self.frame_buf[..1]))
                }
            }
            // WINK and anything else has no FIDO BLE equivalent.
            _ => {
                self.frame_len = 0;
                None
            }
        }
    }
}

impl Default for CtapBleBridge {
    fn default() -> Self {
        Self::new()
    }
}

fn map_hid_error(code: u8) -> u8 {
    match code {
        HID_ERR_INVALID_CMD => ERR_INVALID_CMD,
        HID_ERR_MSG_CANCELED => ERR_MSG_TIMEOUT,
        0x02 => ERR_INVALID_PAR,
        0x03 => ERR_INVALID_LEN,
        0x04 => ERR_INVALID_SEQ,
        0x05 => ERR_MSG_TIMEOUT,
        0x06 => ERR_CHANNEL_BUSY,
        0x0B => ERR_INVALID_CHANNEL,
        _ => ERR_INVALID_CMD,
    }
}

/// Pack a CTAPHID message into 64-byte reports (spec framing: initial packet
/// command byte has bit 7 set, continuation packets carry the sequence number).
fn pack_hid_message(
    cid: u32,
    cmd: u8,
    data: &[u8],
    out: &mut [[u8; HID_REPORT_SIZE]; MAX_MSG_REPORTS],
) -> usize {
    let mut count = 0;
    out[0].fill(0);
    out[0][0..4].copy_from_slice(&cid.to_be_bytes());
    out[0][4] = 0x80 | (cmd & 0x7F);
    out[0][5..7].copy_from_slice(&(data.len() as u16).to_be_bytes());
    let n = core::cmp::min(57, data.len());
    out[0][7..7 + n].copy_from_slice(&data[..n]);
    count += 1;
    let mut off = n;
    let mut seq: u8 = 0;
    while off < data.len() {
        let pkt = &mut out[count];
        pkt.fill(0);
        pkt[0..4].copy_from_slice(&cid.to_be_bytes());
        pkt[4] = seq & 0x7F;
        let n = core::cmp::min(59, data.len() - off);
        pkt[5..5 + n].copy_from_slice(&data[off..off + n]);
        off += n;
        seq = (seq + 1) & 0x7F;
        count += 1;
    }
    count
}

/// Build a complete CTAPHID init/continuation report for a message when
/// there is no router involved (used by tests and the WINK command).
pub fn build_hid_reports(
    cid: u32,
    cmd: u8,
    data: &[u8],
    out: &mut [[u8; HID_REPORT_SIZE]; MAX_MSG_REPORTS],
) -> usize {
    pack_hid_message(cid, cmd, data, out)
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec;
    use std::vec::Vec;

    fn split_all(cmd: u8, data: &[u8], max_len: usize) -> Vec<Vec<u8>> {
        let mut s = FidoFrameSplitter::new(cmd, data, max_len);
        let mut out = Vec::new();
        let mut buf = [0u8; 512];
        while let Some(c) = s.next_chunk(&mut buf) {
            out.push(c.to_vec());
        }
        for c in &out {
            assert!(
                c.len() <= max_len,
                "chunk {} > max_len {}",
                c.len(),
                max_len
            );
        }
        out
    }

    #[test]
    fn frame_roundtrip_across_mtus_and_sizes() {
        for &max_len in &[20usize, 64, 244, 512] {
            for &len in &[1usize, 3, 17, 18, 19, 60, 200, 511, 512, 1023, 1024] {
                let data: Vec<u8> = (0..len).map(|i| (i * 13 + 7) as u8).collect();
                let chunks = split_all(CMD_MSG, &data, max_len);
                assert!(chunks[0][0] & 0x80 != 0);
                if chunks.len() > 1 {
                    assert_eq!(chunks[1][0], 0);
                }
                let mut a = FidoFrameAssembler::new();
                let mut done = None;
                for c in &chunks {
                    done = a.push(c).unwrap();
                }
                let (cmd, payload) = done.expect("frame completes");
                assert_eq!(cmd, CMD_MSG);
                assert_eq!(payload, &data[..]);
            }
        }
    }

    #[test]
    fn empty_ping_roundtrip() {
        let chunks = split_all(CMD_PING, &[], 20);
        assert_eq!(chunks, vec![vec![CMD_PING, 0, 0]]);
        let mut a = FidoFrameAssembler::new();
        let (cmd, payload) = a.push(&chunks[0]).unwrap().unwrap();
        assert_eq!(cmd, CMD_PING);
        assert!(payload.is_empty());
    }

    #[test]
    fn assembler_rejects_malformed_fragments() {
        let mut a = FidoFrameAssembler::new();
        assert_eq!(a.push(&[CMD_MSG, 0]), Err(BleError::Frame));
        assert_eq!(a.push(&[CMD_MSG, 0xFF, 0xFF, 1]), Err(BleError::Frame));
        // Zero-length frames are structurally valid (e.g. an empty PING).
        assert_eq!(a.push(&[CMD_MSG, 0, 0]).unwrap(), Some((CMD_MSG, &[][..])));
        assert_eq!(a.push(&[0x00, 1, 2]), Err(BleError::Frame));

        assert_eq!(a.push(&[CMD_MSG, 0, 10, 1, 2]).unwrap(), None);
        assert_eq!(a.push(&[0x05, 3]), Err(BleError::Frame));
        assert!(!a.is_partial());

        assert_eq!(a.push(&[CMD_MSG, 0, 4, 1, 2]).unwrap(), None);
        assert_eq!(a.push(&[0x00, 3, 4, 5]), Err(BleError::Frame));

        assert_eq!(a.push(&[CMD_MSG, 0, 4, 1, 2]).unwrap(), None);
        assert_eq!(a.push(&[CMD_PING, 0, 1, 9]), Err(BleError::Frame));

        let (cmd, payload) = a.push(&[CMD_MSG, 0, 3, 7, 8, 9]).unwrap().unwrap();
        assert_eq!((cmd, payload), (CMD_MSG, &[7u8, 8, 9][..]));
    }

    #[test]
    fn sequence_number_wraps_at_0x7f() {
        // max_len 4 → init carries 1 byte, each continuation 3 bytes.
        // 1 + 129 * 3 = 388 bytes → 130 chunks: seq 0..=127 then wraps to 0.
        let data: Vec<u8> = (0..388u32).map(|i| i as u8).collect();
        let chunks = split_all(CMD_MSG, &data, 4);
        assert_eq!(chunks.len(), 130);
        assert_eq!(chunks[1][0], 0);
        assert_eq!(chunks[128][0], 0x7F);
        assert_eq!(chunks[129][0], 0x00);
        let mut a = FidoFrameAssembler::new();
        let mut done = None;
        for c in &chunks {
            done = a.push(c).unwrap();
        }
        let (cmd, payload) = done.unwrap();
        assert_eq!(cmd, CMD_MSG);
        assert_eq!(payload, &data[..]);
    }

    const TEST_CID: u32 = 0x1234_5678;

    fn init_bridge(bridge: &mut CtapBleBridge) {
        let mut rep = [0u8; 64];
        let r = bridge.link_up(&mut rep);
        assert_eq!(
            u32::from_be_bytes([r[0], r[1], r[2], r[3]]),
            CTAPHID_BROADCAST_CID
        );
        assert_eq!(r[4], 0x80 | HID_CMD_INIT);
        assert_eq!(u16::from_be_bytes([r[5], r[6]]), 8);
        // Router answers with an INIT response carrying the allocated channel.
        let mut resp = [0u8; 17];
        resp[..8].copy_from_slice(&r[7..15]);
        resp[8..12].copy_from_slice(&TEST_CID.to_be_bytes());
        resp[12] = 2;
        resp[16] = 0x04;
        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
        let n = build_hid_reports(CTAPHID_BROADCAST_CID, HID_CMD_INIT, &resp, &mut out);
        for pkt in &out[..n] {
            assert!(bridge.device_report(pkt).is_none());
        }
        assert!(bridge.is_link_ready());
        assert_eq!(bridge.cid(), Some(TEST_CID));
    }

    fn router_reports(cid: u32, cmd: u8, payload: &[u8]) -> Vec<[u8; 64]> {
        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
        let n = build_hid_reports(cid, cmd, payload, &mut out);
        out[..n].to_vec()
    }

    #[test]
    fn bridge_handshake_and_msg_roundtrip() {
        let mut bridge = CtapBleBridge::new();
        assert!(!bridge.is_link_ready());
        init_bridge(&mut bridge);

        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
        let req = [0x04u8, 0xA1, 0x01]; // e.g. getInfo header bytes
        assert_eq!(
            bridge.host_frame(CMD_MSG, &req, &mut out),
            HostOutcome::Reports(1)
        );
        assert_eq!(
            u32::from_be_bytes([out[0][0], out[0][1], out[0][2], out[0][3]]),
            TEST_CID
        );
        assert_eq!(out[0][4], 0x80 | HID_CMD_CBOR);
        assert_eq!(u16::from_be_bytes([out[0][5], out[0][6]]), 3);
        assert_eq!(&out[0][7..10], &req);

        // Router answers with a 3-byte CBOR response.
        let resp = [0x00u8, 0x11, 0x22];
        let mut got = None;
        for pkt in router_reports(TEST_CID, HID_CMD_CBOR, &resp) {
            got = bridge.device_report(&pkt);
        }
        let (cmd, payload) = got.expect("response frame ready");
        assert_eq!(cmd, CMD_MSG);
        assert_eq!(payload, &resp[..]);
    }

    #[test]
    fn bridge_fragments_large_msg_both_ways() {
        let mut bridge = CtapBleBridge::new();
        init_bridge(&mut bridge);
        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];

        let req: Vec<u8> = (0..MAX_FRAME_LEN).map(|i| (i * 5 + 1) as u8).collect();
        assert_eq!(
            bridge.host_frame(CMD_MSG, &req, &mut out),
            HostOutcome::Reports(MAX_MSG_REPORTS)
        );
        // Reassemble on a fake router side.
        let mut got_req = Vec::new();
        let mut total = 0usize;
        for (i, pkt) in out[..MAX_MSG_REPORTS].iter().enumerate() {
            assert_eq!(
                u32::from_be_bytes([pkt[0], pkt[1], pkt[2], pkt[3]]),
                TEST_CID
            );
            if i == 0 {
                assert_eq!(pkt[4], 0x80 | HID_CMD_CBOR);
                total = u16::from_be_bytes([pkt[5], pkt[6]]) as usize;
                got_req.extend_from_slice(&pkt[7..7 + 57.min(total)]);
            } else {
                assert_eq!(pkt[4], (i - 1) as u8);
                let need = total - got_req.len();
                let n = core::cmp::min(59, need);
                got_req.extend_from_slice(&pkt[5..5 + n]);
            }
        }
        assert_eq!(got_req, req);

        // And the response direction with a 500-byte CBOR response.
        let resp: Vec<u8> = (0..500u32).map(|i| (i * 3) as u8).collect();
        let pkts = router_reports(TEST_CID, HID_CMD_CBOR, &resp);
        assert!(pkts.len() > 3);
        let mut ready: Option<(u8, Vec<u8>)> = None;
        for (i, pkt) in pkts.iter().enumerate() {
            let r = bridge.device_report(pkt).map(|(c, p)| (c, p.to_vec()));
            if i + 1 < pkts.len() {
                assert!(r.is_none());
            } else {
                ready = r;
            }
        }
        let (cmd, payload) = ready.unwrap();
        assert_eq!(cmd, CMD_MSG);
        assert_eq!(payload, resp);
    }

    #[test]
    fn bridge_maps_keepalive_and_errors() {
        let mut bridge = CtapBleBridge::new();
        init_bridge(&mut bridge);

        for (hid_status, expected) in [(1u8, KEEPALIVE_PROCESSING), (2u8, KEEPALIVE_UP_NEEDED)] {
            let pkts = router_reports(TEST_CID, HID_CMD_KEEPALIVE, &[hid_status]);
            let (cmd, payload) = bridge.device_report(&pkts[0]).unwrap();
            assert_eq!(cmd, CMD_KEEPALIVE);
            assert_eq!(payload, &[expected]);
        }

        // Cancelled request → MSG frame with CTAP2_ERR_KEEPALIVE_CANCEL.
        let pkts = router_reports(TEST_CID, HID_CMD_ERROR, &[HID_ERR_MSG_CANCELED]);
        let (cmd, payload) = bridge.device_report(&pkts[0]).unwrap();
        assert_eq!(cmd, CMD_MSG);
        assert_eq!(payload, &[0x2D]);

        // Other CTAPHID errors → FIDO ERROR frame.
        let pkts = router_reports(TEST_CID, HID_CMD_ERROR, &[0x03]);
        let (cmd, payload) = bridge.device_report(&pkts[0]).unwrap();
        assert_eq!(cmd, CMD_ERROR);
        assert_eq!(payload, &[ERR_INVALID_LEN]);
    }

    #[test]
    fn bridge_local_ping_cancel_and_invalid_requests() {
        let mut bridge = CtapBleBridge::new();
        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];

        // Before link-up: MSG is refused, PING still echoes.
        assert_eq!(
            bridge.host_frame(CMD_MSG, &[0x04], &mut out),
            HostOutcome::Reply { cmd: CMD_ERROR }
        );
        assert_eq!(bridge.frame(), (CMD_ERROR, &[ERR_CHANNEL_BUSY][..]));
        assert_eq!(
            bridge.host_frame(CMD_PING, b"hello", &mut out),
            HostOutcome::Reply { cmd: CMD_PING }
        );
        assert_eq!(bridge.frame(), (CMD_PING, &b"hello"[..]));
        assert_eq!(
            bridge.host_frame(CMD_CANCEL, &[], &mut out),
            HostOutcome::Ignore
        );
        assert_eq!(
            bridge.host_frame(0x99, &[], &mut out),
            HostOutcome::Reply { cmd: CMD_ERROR }
        );
        assert_eq!(bridge.frame(), (CMD_ERROR, &[ERR_INVALID_CMD][..]));

        init_bridge(&mut bridge);
        assert_eq!(
            bridge.host_frame(CMD_MSG, &[], &mut out),
            HostOutcome::Reply { cmd: CMD_ERROR }
        );
        assert_eq!(bridge.frame(), (CMD_ERROR, &[ERR_INVALID_LEN][..]));

        // CANCEL produces one CTAPHID CANCEL report on the bound channel.
        assert_eq!(
            bridge.host_frame(CMD_CANCEL, &[], &mut out),
            HostOutcome::Reports(1)
        );
        assert_eq!(out[0][4], 0x80 | HID_CMD_CANCEL);
        assert_eq!(u16::from_be_bytes([out[0][5], out[0][6]]), 0);
    }

    #[test]
    fn bridge_reset_drops_channel_and_ignores_stray_reports() {
        let mut bridge = CtapBleBridge::new();
        init_bridge(&mut bridge);
        bridge.reset();
        assert!(!bridge.is_link_ready());
        let mut out = [[0u8; 64]; MAX_MSG_REPORTS];
        assert_eq!(
            bridge.host_frame(CMD_MSG, &[0x04], &mut out),
            HostOutcome::Reply { cmd: CMD_ERROR }
        );

        // A response arriving after reset is dropped.
        let pkts = router_reports(TEST_CID, HID_CMD_CBOR, &[0x00]);
        assert!(bridge.device_report(&pkts[0]).is_none());

        // Re-handshake works.
        init_bridge(&mut bridge);
        assert_eq!(
            bridge.host_frame(CMD_MSG, &[0x04], &mut out),
            HostOutcome::Reports(1)
        );
    }
}
