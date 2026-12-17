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
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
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
        Self { kind, seq, len: 0, payload: [0; MAX_PAYLOAD] }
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
        Self { buf: [0; MAX_FRAME_LEN], len: 0 }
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
mod tests {
    use super::*;
    use crate::backend::{BleControl, PairingIo};
    use crate::packet::{BleReportAssembler, BleReportSplitter};
    use crate::policy::{BleSecurityPolicy, MAX_BONDS};

    #[test]
    fn gatt_split_and_reassemble_across_mtus() {
        let mut report = [0u8; REPORT_SIZE];
        for (i, b) in report.iter_mut().enumerate() {
            *b = (i as u8).wrapping_mul(7).wrapping_add(3);
        }
        for mtu in [23u16, 24, 30, 67, 185, 247, 517] {
            let mut splitter = BleReportSplitter::new(&report, mtu);
            let expected_chunks = (REPORT_SIZE + (mtu as usize - 3) - 1) / (mtu as usize - 3);
            assert_eq!(splitter.count(), expected_chunks);
            let mut asm = BleReportAssembler::new();
            let mut out = None;
            let mut chunks = 0;
            while let Some(c) = splitter.next_chunk() {
                assert!(c.len() <= mtu as usize - 3);
                chunks += 1;
                if let Some(r) = asm.push(c).unwrap() {
                    out = Some(r);
                }
            }
            assert_eq!(chunks, expected_chunks);
            assert_eq!(out, Some(report));
            assert!(!asm.is_partial());
        }
    }

    #[test]
    fn assembler_rejects_overflow_and_resets() {
        let mut asm = BleReportAssembler::new();
        assert_eq!(asm.push(&[1u8; 40]).unwrap(), None);
        assert!(asm.is_partial());
        assert_eq!(asm.push(&[2u8; 25]), Err(BleError::Frame));
        assert!(!asm.is_partial());
        // A fresh report can be assembled after the overflow.
        assert_eq!(asm.push(&[7u8; 64]).unwrap(), Some([7u8; 64]));
    }

    #[test]
    fn frame_roundtrip_all_classes() {
        let report = [0x5Au8; REPORT_SIZE];
        let frames = [
            Frame::data_to_ble(0x1234, &report),
            Frame::data_from_ble(0xFFFF, &report),
            Frame::ack(7),
            Frame::nak(8),
            Frame::heartbeat(0),
            Frame::discoverable(1, true),
            Frame::pairing_io(2, pairing_code::KEYBOARD_ONLY, 0),
            Frame::pairing_event(3, pairing_code::PASSKEY_INPUT, 2),
            Frame::security_state(4, true, true, true),
            Frame::unbind_all(5),
            Frame::unbind(6, 3),
        ];
        for f in frames {
            let mut buf = [0u8; MAX_FRAME_LEN];
            let n = f.encode(&mut buf);
            assert_eq!(n, 9 + f.len as usize);
            assert_eq!(buf[0..2], SOF);
            let mut dec = FrameDecoder::new();
            let mut got = None;
            for &b in &buf[..n] {
                match dec.push(b) {
                    DecodeStep::Frame(fr) => got = Some(fr),
                    DecodeStep::NeedMore => {}
                    DecodeStep::Error => panic!("unexpected decode error"),
                }
            }
            let got = got.expect("frame decoded");
            assert_eq!(got.kind, f.kind);
            assert_eq!(got.seq, f.seq);
            assert_eq!(got.payload(), f.payload());
        }
    }

    #[test]
    fn decoder_resyncs_after_garbage_and_bad_crc() {
        let mut good = [0u8; MAX_FRAME_LEN];
        let n = Frame::with_payload(kind::PAIRING_IO, 9, &[pairing_code::DISPLAY_YES_NO, 1, 2, 3, 4])
            .encode(&mut good);
        let mut dec = FrameDecoder::new();
        let mut frames = 0;
        // Garbage bytes before a valid frame are silently skipped.
        for &b in &[0x00, 0xFF, 0xA5, 0x00, 0x5A] {
            let _ = dec.push(b);
        }
        for &b in &good[..n] {
            if let DecodeStep::Frame(_) = dec.push(b) {
                frames += 1;
            }
        }
        assert_eq!(frames, 1);

        // Corrupted CRC: frame is rejected, decoder recovers for the next one.
        let mut bad = good;
        bad[n - 1] ^= 0xFF;
        let mut saw_error = false;
        let mut frames = 0;
        for &b in bad[..n].iter().chain(good[..n].iter()) {
            match dec.push(b) {
                DecodeStep::Frame(_) => frames += 1,
                DecodeStep::Error => saw_error = true,
                DecodeStep::NeedMore => {}
            }
        }
        assert!(saw_error);
        assert_eq!(frames, 1);
    }

    #[test]
    fn decoder_rejects_oversized_length() {
        let mut dec = FrameDecoder::new();
        let mut last = DecodeStep::NeedMore;
        for &b in &[SOF[0], SOF[1], kind::DATA_TO_BLE, 65, 0] {
            last = dec.push(b);
        }
        assert_eq!(last, DecodeStep::Error);
    }

    #[test]
    fn ack_tracker_retransmits_and_fails() {
        let mut t = AckTracker::new(0);
        t.on_send(10, 0).unwrap();
        // Something goes in flight while waiting: busy.
        assert_eq!(t.on_send(11, 0), Err(BleError::Busy));
        assert_eq!(t.tick(299), None);
        assert_eq!(t.tick(300), Some(AckEvent::Retransmit));
        // Heartbeat keep not needed for 1 s.
        assert!(!t.heartbeat_due(500));
        t.note_rx(350);
        assert_eq!(t.tick(650), Some(AckEvent::Retransmit));
        t.note_rx(700);
        assert_eq!(t.tick(1000), Some(AckEvent::Retransmit));
        t.note_rx(1050);
        // Retries exhausted (3 retransmits already): next expiry fails.
        assert_eq!(t.tick(1350), Some(AckEvent::Failed));
        assert!(!t.is_alive());
    }

    #[test]
    fn ack_tracker_accepts_ack_and_detects_dead_link_and_heartbeat() {
        let mut t = AckTracker::new(0);
        t.on_send(42, 0).unwrap();
        assert!(!t.on_ack(41, 50));
        assert!(t.has_outstanding());
        assert!(t.on_ack(42, 60));
        assert!(!t.has_outstanding());
        assert!(t.heartbeat_due(1000));
        assert!(!t.heartbeat_due(1500));
        // No RX for 3 s -> dead.
        assert_eq!(t.tick(4060), None);
        assert!(!t.is_alive());
        // A single received frame revives the link.
        t.note_rx(4100);
        assert!(t.is_alive());
    }

    #[test]
    fn policy_discovery_window_opens_and_auto_closes() {
        let mut p = BleSecurityPolicy::new(PairingIo::KeyboardOnly);
        assert!(!p.is_discoverable(0));
        let a = p.open_discoverable(1_000);
        assert_eq!(a.set_discoverable, Some(true));
        assert!(p.is_discoverable(1_000));
        assert!(p.is_discoverable(60_999));
        assert_eq!(p.tick(60_999), Default::default());
        assert_eq!(p.tick(61_000).set_discoverable, Some(false));
        assert!(!p.is_discoverable(61_000));
    }

    #[test]
    fn policy_requires_bonded_and_encrypted_link_for_ctaphid() {
        let mut p = BleSecurityPolicy::new(PairingIo::DisplayYesNo);
        assert!(!p.allows_ctaphid());
        p.on_control(BleControl::Connected { bonded: false, encrypted: false }, 0);
        assert!(!p.allows_ctaphid());
        p.on_control(BleControl::Connected { bonded: true, encrypted: false }, 0);
        assert!(!p.allows_ctaphid());
        p.on_control(BleControl::Connected { bonded: false, encrypted: true }, 0);
        assert!(!p.allows_ctaphid());
        p.on_control(BleControl::Connected { bonded: true, encrypted: true }, 0);
        assert!(p.allows_ctaphid());

        // While pairing is active the CTAP channel is closed.
        p.open_discoverable(10);
        let a = p.on_control(BleControl::PairingNumericCompare { code: 123456 }, 10);
        assert_eq!(a.pairing_io, Some(PairingIo::DisplayYesNo));
        assert!(p.is_pairing());
        assert!(!p.allows_ctaphid());
        let a = p.on_control(BleControl::PairingComplete { slot: 0 }, 20);
        assert_eq!(a.set_discoverable, Some(false));
        assert!(p.allows_ctaphid());
        assert!(p.is_bonded_slot(0));

        p.on_control(BleControl::Disconnected, 30);
        assert!(!p.allows_ctaphid());
    }

    #[test]
    fn policy_restores_persisted_bonds_and_reports_slot() {
        let mut p = BleSecurityPolicy::new(PairingIo::KeyboardOnly);
        p.on_control(BleControl::BondsLoaded { count: 3 }, 0);
        assert_eq!(p.bonded_count(), 3);
        assert!(p.is_bonded_slot(0) && p.is_bonded_slot(1) && p.is_bonded_slot(2));
        assert!(!p.is_bonded_slot(3));
        p.on_control(BleControl::PairingComplete { slot: 5 }, 10);
        assert_eq!(p.bonded_count(), 4);
        assert!(p.is_bonded_slot(5));
        // Out-of-range slot falls back to the first free slot.
        p.on_control(BleControl::PairingComplete { slot: 99 }, 20);
        assert_eq!(p.bonded_count(), 5);
        assert!(p.is_bonded_slot(3));
        p.on_control(BleControl::BondsLoaded { count: MAX_BONDS }, 30);
        assert_eq!(p.bonded_count(), MAX_BONDS);
    }

    #[test]
    fn policy_pairing_io_capability_and_lockout() {
        // Screenless keypad board refuses Numeric Comparison (no Just Works),
        // and accepts Passkey Entry.
        let mut p = BleSecurityPolicy::new(PairingIo::KeyboardOnly);
        let a = p.on_control(BleControl::PairingNumericCompare { code: 1 }, 0);
        assert_eq!(a.pairing_io, Some(PairingIo::Reject));
        assert!(!p.is_pairing());
        let a = p.on_control(BleControl::PairingPasskeyInput { retries: 2 }, 0);
        assert_eq!(a.pairing_io, Some(PairingIo::KeyboardOnly));
        assert!(p.is_pairing());

        // Rejecting three times triggers a 30 s lockout.
        p.on_control(BleControl::PairingFailed(0x04), 1_000);
        p.on_control(BleControl::PairingFailed(0x04), 2_000);
        assert!(!p.is_locked_out(2_500));
        let a = p.on_control(BleControl::PairingFailed(0x04), 3_000);
        assert_eq!(a.set_discoverable, Some(false));
        assert!(p.is_locked_out(3_000));
        assert!(p.is_locked_out(32_999));
        assert!(!p.is_locked_out(33_000));

        // During lockout every pairing request is rejected.
        p.open_discoverable(4_000);
        let a = p.on_control(BleControl::PairingPasskeyInput { retries: 2 }, 4_000);
        assert_eq!(a.pairing_io, Some(PairingIo::Reject));
        let _ = p.on_control(BleControl::PairingPasskeyInput { retries: 2 }, 33_000);
        assert_eq!(
            p.on_control(BleControl::PairingPasskeyInput { retries: 2 }, 33_001).pairing_io,
            Some(PairingIo::KeyboardOnly)
        );
    }

    #[test]
    fn policy_bond_slots_and_reset() {
        let mut p = BleSecurityPolicy::new(PairingIo::DisplayYesNo);
        for slot in 0..MAX_BONDS {
            assert_eq!(p.add_bond(), Some(slot));
        }
        assert_eq!(p.add_bond(), None);
        assert_eq!(p.bonded_count(), MAX_BONDS);
        assert!(p.remove_bond(3));
        assert!(!p.is_bonded_slot(3));
        assert_eq!(p.add_bond(), Some(3));
        assert!(!p.remove_bond(MAX_BONDS));

        let a = p.on_reset();
        assert!(a.unbind_all);
        assert_eq!(a.set_discoverable, Some(false));
        assert_eq!(p.bonded_count(), 0);
    }
}
