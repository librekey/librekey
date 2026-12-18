//! Storage resilience: hot-region persistence, compaction, corrupt-state
//! lockout and multi-transport output filtering.

use librekey_core::authenticator::{Authenticator, hid_cmd};
use librekey_core::error::{CtapError, StorageError};
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_core::state::MAX_PIN_RETRIES;
use librekey_core::storage::{HOT_DATA_LEN, MemoryStorage, Storage};
use librekey_host::{HostError, HostPlatform, VirtualAuthenticator, encode};

fn mc_payload(rp: &str, user: &[u8], rk: bool) -> Vec<u8> {
    let body = encode(|w| {
        w.map(5)?;
        w.uint(1)?;
        w.bytes(&[0x11; 32])?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp)?;
        w.uint(3)?;
        w.map(1)?;
        w.text("id")?;
        w.bytes(user)?;
        w.uint(4)?;
        w.array(1)?;
        w.map(2)?;
        w.text("type")?;
        w.text("public-key")?;
        w.text("alg")?;
        w.int(-7)?;
        w.uint(7)?;
        w.map(2)?;
        w.text("rk")?;
        w.bool(rk)?;
        w.text("uv")?;
        w.bool(false)?;
        Ok(())
    });
    let mut p = vec![0x01];
    p.extend_from_slice(&body);
    p
}

fn ga_resident_payload(rp: &str) -> Vec<u8> {
    let body = encode(|w| {
        w.map(3)?;
        w.uint(1)?;
        w.text(rp)?;
        w.uint(2)?;
        w.bytes(&[0x22; 32])?;
        w.uint(5)?;
        w.map(2)?;
        w.text("up")?;
        w.bool(true)?;
        w.text("uv")?;
        w.bool(false)?;
        Ok(())
    });
    let mut p = vec![0x02];
    p.extend_from_slice(&body);
    p
}

fn expect_processing<T: std::fmt::Debug>(r: Result<T, HostError>) {
    match r {
        Err(HostError::Device(code)) => assert_eq!(code, CtapError::Processing.code()),
        other => panic!("expected PROCESSING, got {other:?}"),
    }
}

#[test]
fn resident_login_persists_through_hot_region_across_reboot() {
    let mut va = VirtualAuthenticator::new(b"hot-seed", 4096);
    let cid = va.init().unwrap();
    va.ctap2(0x01, &mc_payload("hot.example", b"user-1", true)[1..])
        .unwrap();
    let epoch_after_register = va.inner().state().epoch;
    let cold_before = va.storage_snapshot().committed_bytes().to_vec();

    let resp = va
        .transact(cid, hid_cmd::CBOR, &ga_resident_payload("hot.example"))
        .unwrap();
    assert_eq!(resp[0], 0x00);
    assert_eq!(va.inner().state().global_sign_count, 1);
    // The full snapshot was not rewritten: only the hot record changed.
    assert_eq!(va.storage_snapshot().committed_bytes(), &cold_before[..]);
    let mut snapshot = va.storage_snapshot();
    let mut hot = [0u8; HOT_DATA_LEN];
    assert!(snapshot.read_hot(&mut hot));
    assert_eq!(&hot[8..12], &epoch_after_register.to_le_bytes());

    // Reboot from the same flash contents: the hot record restores the counter.
    let mut va2 = VirtualAuthenticator::with_parts(snapshot, HostPlatform::new(b"hot-seed"));
    let cid2 = va2.init().unwrap();
    assert_eq!(va2.inner().state().global_sign_count, 1);
    va2.transact(cid2, hid_cmd::CBOR, &ga_resident_payload("hot.example"))
        .unwrap();
    assert_eq!(va2.inner().state().global_sign_count, 2);
}

#[test]
fn corrupt_snapshot_locks_down_until_reset() {
    let mut va = VirtualAuthenticator::new(b"corrupt-seed", 4096);
    let _cid = va.init().unwrap();
    va.ctap2(0x01, &mc_payload("corrupt.example", b"user-1", false)[1..])
        .unwrap();

    let mut storage = va.storage_snapshot();
    storage.corrupt_committed_byte(0);
    let mut va2 = VirtualAuthenticator::with_parts(storage, HostPlatform::new(b"corrupt-seed"));
    va2.init().unwrap();
    assert!(va2.inner().is_state_corrupt());

    // getInfo stays available, all state-changing commands are refused.
    va2.get_info().unwrap();
    expect_processing(va2.ctap2(0x01, &mc_payload("corrupt.example", b"user-2", false)[1..]));
    expect_processing(va2.ctap2(0x02, &ga_resident_payload("corrupt.example")));

    // A factory reset is the only way out and clears the lock. The virtual
    // board has no display, so the request must stay inside the power-up
    // window.
    assert!(va2.now_ms < librekey_core::authenticator::RESET_WINDOW_MS);
    va2.ctap2(0x07, &[0xa0]).unwrap();
    assert!(!va2.inner().is_state_corrupt());
    va2.ctap2(0x01, &mc_payload("corrupt.example", b"user-2", false)[1..])
        .unwrap();
}

struct BoundedHot {
    inner: MemoryStorage,
    writes: usize,
    limit: usize,
    clears: usize,
    cold_commits: usize,
}

impl Storage for BoundedHot {
    fn capacity(&self) -> usize {
        self.inner.capacity()
    }
    fn state_len(&mut self) -> usize {
        self.inner.state_len()
    }
    fn begin_commit(&mut self, total_len: usize) -> Result<(), StorageError> {
        self.inner.begin_commit(total_len)
    }
    fn write_page(&mut self, index: usize, page: &[u8; 256]) -> Result<(), StorageError> {
        self.inner.write_page(index, page)
    }
    fn finish_commit(&mut self) -> Result<(), StorageError> {
        let r = self.inner.finish_commit();
        if r.is_ok() {
            self.cold_commits += 1;
        }
        r
    }
    fn abort_commit(&mut self) {
        self.inner.abort_commit()
    }
    fn read_state(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, StorageError> {
        self.inner.read_state(offset, out)
    }
    fn wipe(&mut self) -> Result<(), StorageError> {
        self.inner.wipe()
    }
    fn supports_large_blobs(&self) -> bool {
        self.inner.supports_large_blobs()
    }
    fn commit_large_blob(&mut self, data: &[u8]) -> Result<(), StorageError> {
        self.inner.commit_large_blob(data)
    }
    fn read_large_blob(&mut self, out: &mut [u8]) -> Result<usize, StorageError> {
        self.inner.read_large_blob(out)
    }
    fn supports_hot(&self) -> bool {
        true
    }
    fn write_hot(&mut self, data: &[u8; HOT_DATA_LEN]) -> Result<(), StorageError> {
        if self.writes >= self.limit {
            return Err(StorageError::Full);
        }
        self.writes += 1;
        self.inner.write_hot(data)
    }
    fn read_hot(&mut self, out: &mut [u8; HOT_DATA_LEN]) -> bool {
        self.inner.read_hot(out)
    }
    fn clear_hot(&mut self) -> Result<(), StorageError> {
        self.clears += 1;
        self.inner.clear_hot()
    }
}

fn send_cbor<S: Storage>(
    engine: &mut Authenticator<S, HostPlatform>,
    payload: &[u8],
    now: &mut u64,
) -> Vec<u8> {
    engine.handle_message(TransportId::Usb, 1, hid_cmd::CBOR, payload, *now);
    for _ in 0..64 {
        if let Some(msg) = engine.pop_out() {
            assert_eq!(msg.cmd, hid_cmd::CBOR);
            return msg.payload().to_vec();
        }
        *now += 10;
        engine.tick(*now);
    }
    panic!("no response");
}

#[test]
fn full_hot_region_compacts_into_snapshot_and_clears() {
    let storage = BoundedHot {
        inner: MemoryStorage::new(4096),
        writes: 0,
        limit: 1,
        clears: 0,
        cold_commits: 0,
    };
    let mut engine = Authenticator::new(storage, HostPlatform::new(b"compact-seed"));
    let mut now = 0u64;
    let r = send_cbor(
        &mut engine,
        &mc_payload("compact.example", b"user-1", true),
        &mut now,
    );
    assert_eq!(r[0], 0x00);
    let commits_after_register = engine.storage_mut().cold_commits;

    // First login uses the single hot slot.
    let r = send_cbor(
        &mut engine,
        &ga_resident_payload("compact.example"),
        &mut now,
    );
    assert_eq!(r[0], 0x00);
    assert_eq!(engine.state().global_sign_count, 1);
    assert_eq!(engine.storage_mut().cold_commits, commits_after_register);

    // Second login finds the hot region full: it folds into a full snapshot
    // commit (new epoch) and clears the hot region, keeping the counter.
    let r = send_cbor(
        &mut engine,
        &ga_resident_payload("compact.example"),
        &mut now,
    );
    assert_eq!(r[0], 0x00);
    assert_eq!(engine.state().global_sign_count, 2);
    assert_eq!(
        engine.storage_mut().cold_commits,
        commits_after_register + 1
    );
    assert_eq!(engine.storage_mut().clears, 1);
    assert_eq!(engine.storage_mut().writes, 1);
    assert_eq!(engine.state().epoch, 2);
}

#[test]
fn output_for_transport_without_link_is_dropped() {
    let mut router = Router::new(MemoryStorage::new(4096), HostPlatform::new(b"other-seed"));
    router.engine_mut().handle_message(
        TransportId::Other(9),
        0x1234,
        hid_cmd::CBOR,
        &[0x04, 0xa0],
        0,
    );
    router.tick(0);
    let mut pkt = [0u8; 64];
    assert!(!router.next_packet(TransportId::Usb, &mut pkt));
    assert!(!router.next_packet(TransportId::Ble, &mut pkt));
}

/// Storage whose hot-region writes can be made to fail, to exercise the
/// fail-closed PIN retry path.
struct FailingHot {
    inner: MemoryStorage,
    fail_hot: bool,
}

impl Storage for FailingHot {
    fn capacity(&self) -> usize {
        self.inner.capacity()
    }
    fn state_len(&mut self) -> usize {
        self.inner.state_len()
    }
    fn begin_commit(&mut self, total_len: usize) -> Result<(), StorageError> {
        self.inner.begin_commit(total_len)
    }
    fn write_page(&mut self, index: usize, page: &[u8; 256]) -> Result<(), StorageError> {
        self.inner.write_page(index, page)
    }
    fn finish_commit(&mut self) -> Result<(), StorageError> {
        self.inner.finish_commit()
    }
    fn abort_commit(&mut self) {
        self.inner.abort_commit()
    }
    fn read_state(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, StorageError> {
        self.inner.read_state(offset, out)
    }
    fn wipe(&mut self) -> Result<(), StorageError> {
        self.inner.wipe()
    }
    fn supports_large_blobs(&self) -> bool {
        self.inner.supports_large_blobs()
    }
    fn commit_large_blob(&mut self, data: &[u8]) -> Result<(), StorageError> {
        self.inner.commit_large_blob(data)
    }
    fn read_large_blob(&mut self, out: &mut [u8]) -> Result<usize, StorageError> {
        self.inner.read_large_blob(out)
    }
    fn supports_hot(&self) -> bool {
        true
    }
    fn write_hot(&mut self, data: &[u8; HOT_DATA_LEN]) -> Result<(), StorageError> {
        if self.fail_hot {
            return Err(StorageError::Io);
        }
        self.inner.write_hot(data)
    }
    fn read_hot(&mut self, out: &mut [u8; HOT_DATA_LEN]) -> bool {
        self.inner.read_hot(out)
    }
    fn clear_hot(&mut self) -> Result<(), StorageError> {
        self.inner.clear_hot()
    }
}

fn mc_uv_payload(rp: &str) -> Vec<u8> {
    let body = encode(|w| {
        w.map(5)?;
        w.uint(1)?;
        w.bytes(&[0x33; 32])?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp)?;
        w.uint(3)?;
        w.map(1)?;
        w.text("id")?;
        w.bytes(b"pin-user")?;
        w.uint(4)?;
        w.array(1)?;
        w.map(2)?;
        w.text("type")?;
        w.text("public-key")?;
        w.text("alg")?;
        w.int(-7)?;
        w.uint(7)?;
        w.map(2)?;
        w.text("rk")?;
        w.bool(false)?;
        w.text("uv")?;
        w.bool(true)?;
        Ok(())
    });
    let mut p = vec![0x01];
    p.extend_from_slice(&body);
    p
}

#[test]
fn pin_fail_closed_when_retry_decrement_cannot_be_persisted() {
    let storage = FailingHot {
        inner: MemoryStorage::new(4096),
        fail_hot: false,
    };
    let mut engine = Authenticator::new(storage, HostPlatform::new(b"pin-fault-seed"));
    engine.set_uv_mode(true).unwrap();
    let mut now = 0u64;

    // Onboard PIN enrollment: enter + confirm.
    engine.platform_mut().push_pin("1234");
    engine.platform_mut().push_pin("1234");
    let r = send_cbor(&mut engine, &mc_uv_payload("pin-fault.example"), &mut now);
    assert_eq!(r[0], 0x00);
    assert_eq!(engine.state().pin_retries, MAX_PIN_RETRIES);

    // Wrong PIN while the hot log rejects writes: report Processing and lock
    // the PIN in RAM instead of allowing unlimited guesses.
    engine.storage_mut().fail_hot = true;
    engine.platform_mut().push_pin("0000");
    let r = send_cbor(&mut engine, &mc_uv_payload("pin-fault.example"), &mut now);
    assert_eq!(r[0], CtapError::Processing.code());
    assert_eq!(engine.state().pin_retries, 0);

    // The next attempt is refused before any PIN prompt.
    engine.platform_mut().push_pin("1234");
    let r = send_cbor(&mut engine, &mc_uv_payload("pin-fault.example"), &mut now);
    assert_eq!(r[0], CtapError::PinBlocked.code());
}
