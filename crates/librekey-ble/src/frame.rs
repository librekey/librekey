//! Companion-MCU frame protocol: `[SOF 0xA5 0x5A][type u8][len u16 LE]
//! [seq u16 LE][payload 0..64][crc16 LE]`.
//!
//! The CRC16/CCITT-FALSE (init 0xFFFF, poly 0x1021) covers `type`, `len`,
//! `seq` and the payload. Frames carry complete 64-byte CTAPHID reports
//! (`DATA_*`) or link control (`ACK`, `NAK`, `HEARTBEAT`, `DISCOVERABLE`,
//! `PAIRING_*`, `SECURITY_STATE`, `UNBIND*`). Reliability is stop-and-wait:
//! one unacknowledged frame at a time, retransmitted up to 3 times every
//! 300 ms ([`AckTracker`]); a 1 s heartbeat and a 3 s link timeout detect a
//! dead companion link.

use crate::{BleError, REPORT_SIZE};

pub const SOF: [u8; 2] = [0xA5, 0x5A];
pub const MAX_PAYLOAD: usize = REPORT_SIZE;
/// Header (2 SOF + type + len + seq = 7) + payload + CRC16 (2).
pub const MAX_FRAME_LEN: usize = 7 + MAX_PAYLOAD + 2;

pub mod kind {
    pub const DATA_TO_BLE: u8 = 0x01;
    pub const DATA_FROM_BLE: u8 = 0x02;
    pub const ACK: u8 = 0x03;
    pub const NAK: u8 = 0x04;
    pub const HEARTBEAT: u8 = 0x05;
    pub const DISCOVERABLE: u8 = 0x06;
    pub const PAIRING_IO: u8 = 0x07;
    pub const PAIRING_EVENT: u8 = 0x08;
    pub const SECURITY_STATE: u8 = 0x09;
    pub const UNBIND_ALL: u8 = 0x0A;
    pub const UNBIND: u8 = 0x0B;
}

/// Pairing IO codes carried by `PAIRING_IO` / `PAIRING_EVENT`.
pub mod pairing_code {
    pub const REJECT: u8 = 0;
    pub const DISPLAY_YES_NO: u8 = 1;
    pub const KEYBOARD_ONLY: u8 = 2;
    pub const PASSKEY_INPUT: u8 = 3;
    pub const NUMERIC_COMPARE: u8 = 4;
}

/// CRC16/CCITT-FALSE.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0xFFFFu16;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub kind: u8,
    pub seq: u16,
    pub len: u8,
    pub payload: [u8; MAX_PAYLOAD],
}

impl Frame {
    pub fn new(kind: u8, seq: u16) -> Self {
        Self {
            kind,
            seq,
            len: 0,
            payload: [0; MAX_PAYLOAD],
        }
    }

    pub fn with_payload(kind: u8, seq: u16, data: &[u8]) -> Self {
        let mut f = Self::new(kind, seq);
        let n = core::cmp::min(data.len(), MAX_PAYLOAD);
        f.payload[..n].copy_from_slice(&data[..n]);
        f.len = n as u8;
        f
    }

    pub fn data_to_ble(seq: u16, report: &[u8; REPORT_SIZE]) -> Self {
        Self::with_payload(kind::DATA_TO_BLE, seq, report)
    }

    pub fn data_from_ble(seq: u16, report: &[u8; REPORT_SIZE]) -> Self {
        Self::with_payload(kind::DATA_FROM_BLE, seq, report)
    }

    pub fn ack(seq: u16) -> Self {
        Self::new(kind::ACK, seq)
    }

    pub fn nak(seq: u16) -> Self {
        Self::new(kind::NAK, seq)
    }

    pub fn heartbeat(seq: u16) -> Self {
        Self::new(kind::HEARTBEAT, seq)
    }

    pub fn discoverable(seq: u16, on: bool) -> Self {
        Self::with_payload(kind::DISCOVERABLE, seq, &[u8::from(on)])
    }

    pub fn pairing_io(seq: u16, code: u8, value: u32) -> Self {
        let mut p = [0u8; 5];
        p[0] = code;
        p[1..5].copy_from_slice(&value.to_le_bytes());
        Self::with_payload(kind::PAIRING_IO, seq, &p)
    }

    /// `code` is `pairing_code::PASSKEY_INPUT` (+ retries) or
    /// `pairing_code::NUMERIC_COMPARE` (+ code).
    pub fn pairing_event(seq: u16, code: u8, value: u32) -> Self {
        let mut p = [0u8; 5];
        p[0] = code;
        p[1..5].copy_from_slice(&value.to_le_bytes());
        Self::with_payload(kind::PAIRING_EVENT, seq, &p)
    }

    pub fn security_state(seq: u16, connected: bool, bonded: bool, encrypted: bool) -> Self {
        Self::with_payload(
            kind::SECURITY_STATE,
            seq,
            &[u8::from(connected), u8::from(bonded), u8::from(encrypted)],
        )
    }

    pub fn unbind_all(seq: u16) -> Self {
        Self::new(kind::UNBIND_ALL, seq)
    }

    pub fn unbind(seq: u16, slot: u8) -> Self {
        Self::with_payload(kind::UNBIND, seq, &[slot])
    }

    pub fn payload(&self) -> &[u8] {
        &self.payload[..self.len as usize]
    }

    /// Serialize the frame into `out`, returning the number of bytes written.
    pub fn encode(&self, out: &mut [u8; MAX_FRAME_LEN]) -> usize {
        let len = core::cmp::min(self.len as usize, MAX_PAYLOAD);
        out[0] = SOF[0];
        out[1] = SOF[1];
        out[2] = self.kind;
        out[3] = len as u8;
        out[4] = 0;
        out[5] = self.seq as u8;
        out[6] = (self.seq >> 8) as u8;
        out[7..7 + len].copy_from_slice(&self.payload[..len]);
        let crc = crc16(&out[2..7 + len]);
        out[7 + len] = crc as u8;
        out[8 + len] = (crc >> 8) as u8;
        9 + len
    }
}

/// One decoding step of [`FrameDecoder::push`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeStep {
    NeedMore,
    Frame(Frame),
    /// Malformed frame (bad length or CRC). The decoder resets and will
    /// resynchronize on the next SOF.
    Error,
}

/// Incremental byte-stream decoder for companion frames.
pub struct FrameDecoder {
    buf: [u8; MAX_FRAME_LEN],
    len: usize,
}

impl FrameDecoder {
    pub const fn new() -> Self {
        Self {
            buf: [0; MAX_FRAME_LEN],
            len: 0,
        }
    }

    pub fn reset(&mut self) {
        self.len = 0;
    }

    pub fn push(&mut self, byte: u8) -> DecodeStep {
        match self.len {
            0 => {
                if byte == SOF[0] {
                    self.buf[0] = byte;
                    self.len = 1;
                }
                DecodeStep::NeedMore
            }
            1 => {
                if byte == SOF[1] {
                    self.buf[1] = byte;
                    self.len = 2;
                } else if byte == SOF[0] {
                    self.len = 1;
                } else {
                    self.len = 0;
                }
                DecodeStep::NeedMore
            }
            _ => {
                self.buf[self.len] = byte;
                self.len += 1;
                if self.len == 5 {
                    let plen = u16::from_le_bytes([self.buf[3], self.buf[4]]) as usize;
                    if plen > MAX_PAYLOAD {
                        self.len = 0;
                        return DecodeStep::Error;
                    }
                }
                if self.len >= 7 {
                    let plen = u16::from_le_bytes([self.buf[3], self.buf[4]]) as usize;
                    let total = 7 + plen + 2;
                    if self.len == total {
                        let crc_rx = u16::from_le_bytes([self.buf[total - 2], self.buf[total - 1]]);
                        let crc_calc = crc16(&self.buf[2..7 + plen]);
                        self.len = 0;
                        if crc_rx != crc_calc {
                            return DecodeStep::Error;
                        }
                        let mut payload = [0u8; MAX_PAYLOAD];
                        payload[..plen].copy_from_slice(&self.buf[7..7 + plen]);
                        return DecodeStep::Frame(Frame {
                            kind: self.buf[2],
                            seq: u16::from_le_bytes([self.buf[5], self.buf[6]]),
                            len: plen as u8,
                            payload,
                        });
                    }
                }
                DecodeStep::NeedMore
            }
        }
    }
}

impl Default for FrameDecoder {
    fn default() -> Self {
        Self::new()
    }
}

/// Stop-and-wait retransmission timings.
pub const RETRY_INTERVAL_MS: u64 = 300;
pub const MAX_RETRIES: u8 = 3;
pub const HEARTBEAT_INTERVAL_MS: u64 = 1_000;
pub const LINK_TIMEOUT_MS: u64 = 3_000;

/// Outcome of [`AckTracker::tick`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckEvent {
    /// Retransmit the outstanding frame with the same sequence number.
    Retransmit,
    /// Retries exhausted: the companion link is considered dead.
    Failed,
}

/// ACK / retransmit / heartbeat / link-liveness tracker for one endpoint of
/// the companion link (stop-and-wait, single outstanding frame).
pub struct AckTracker {
    outstanding: Option<(u16, u64, u8)>,
    last_rx_ms: u64,
    last_heartbeat_ms: u64,
    alive: bool,
}

impl AckTracker {
    pub fn new(now_ms: u64) -> Self {
        Self {
            outstanding: None,
            last_rx_ms: now_ms,
            last_heartbeat_ms: now_ms,
            alive: true,
        }
    }

    /// Register a newly transmitted frame; fails if one is still in flight.
    pub fn on_send(&mut self, seq: u16, now_ms: u64) -> Result<(), BleError> {
        if self.outstanding.is_some() {
            return Err(BleError::Busy);
        }
        self.outstanding = Some((seq, now_ms, 0));
        Ok(())
    }

    /// Receive an ACK for `seq`; returns true if it matched the outstanding
    /// frame. Any received frame also proves the link is alive.
    pub fn on_ack(&mut self, seq: u16, now_ms: u64) -> bool {
        self.note_rx(now_ms);
        match self.outstanding {
            Some((s, _, _)) if s == seq => {
                self.outstanding = None;
                true
            }
            _ => false,
        }
    }

    /// Receive a NAK for `seq`: schedule an immediate retransmit.
    pub fn on_nak(&mut self, seq: u16, now_ms: u64) {
        self.note_rx(now_ms);
        if let Some((s, sent_at, retries)) = self.outstanding.as_mut() {
            if *s == seq {
                *retries = retries.saturating_add(1);
                *sent_at = now_ms.saturating_sub(RETRY_INTERVAL_MS);
            }
        }
    }

    /// Any received byte/frame keeps the link alive.
    pub fn note_rx(&mut self, now_ms: u64) {
        self.last_rx_ms = now_ms;
        self.alive = true;
    }

    pub fn has_outstanding(&self) -> bool {
        self.outstanding.is_some()
    }

    /// Advance timers. Returns `Some(AckEvent)` when the caller must
    /// retransmit or give up; `None` otherwise.
    pub fn tick(&mut self, now_ms: u64) -> Option<AckEvent> {
        if now_ms.saturating_sub(self.last_rx_ms) >= LINK_TIMEOUT_MS {
            self.alive = false;
            self.outstanding = None;
        }
        if !self.alive {
            return None;
        }
        if let Some((_seq, sent_at, retries)) = self.outstanding.as_mut() {
            if now_ms.saturating_sub(*sent_at) >= RETRY_INTERVAL_MS {
                if *retries >= MAX_RETRIES {
                    self.outstanding = None;
                    self.alive = false;
                    return Some(AckEvent::Failed);
                }
                *retries += 1;
                *sent_at = now_ms;
                return Some(AckEvent::Retransmit);
            }
        }
        None
    }

    /// True when a heartbeat frame should be sent now (and resets timer).
    pub fn heartbeat_due(&mut self, now_ms: u64) -> bool {
        if self.alive && now_ms.saturating_sub(self.last_heartbeat_ms) >= HEARTBEAT_INTERVAL_MS {
            self.last_heartbeat_ms = now_ms;
            true
        } else {
            false
        }
    }

    pub fn is_alive(&self) -> bool {
        self.alive
    }

    /// Companion link seen as disconnected (e.g. last frame failed).
    pub fn force_dead(&mut self) {
        self.alive = false;
        self.outstanding = None;
    }
}

#[cfg(test)]
mod tests;
