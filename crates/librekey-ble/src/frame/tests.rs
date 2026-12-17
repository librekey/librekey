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
    let n = Frame::with_payload(
        kind::PAIRING_IO,
        9,
        &[pairing_code::DISPLAY_YES_NO, 1, 2, 3, 4],
    )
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
    p.on_control(
        BleControl::Connected {
            bonded: false,
            encrypted: false,
        },
        0,
    );
    assert!(!p.allows_ctaphid());
    p.on_control(
        BleControl::Connected {
            bonded: true,
            encrypted: false,
        },
        0,
    );
    assert!(!p.allows_ctaphid());
    p.on_control(
        BleControl::Connected {
            bonded: false,
            encrypted: true,
        },
        0,
    );
    assert!(!p.allows_ctaphid());
    p.on_control(
        BleControl::Connected {
            bonded: true,
            encrypted: true,
        },
        0,
    );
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
        p.on_control(BleControl::PairingPasskeyInput { retries: 2 }, 33_001)
            .pairing_io,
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
