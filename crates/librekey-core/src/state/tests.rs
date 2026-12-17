use super::*;
use alloc::vec;
use alloc::vec::Vec;

/// Page-based storage for tests: also checks the core only writes aligned pages.
struct TestStorage {
    committed: Vec<u8>,
    pending: Vec<u8>,
    in_progress: bool,
    capacity: usize,
    split: bool,
    large_blob: Option<Vec<u8>>,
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
        self.large_blob = None;
        Ok(())
    }
    fn supports_large_blobs(&self) -> bool {
        self.split
    }
    fn commit_large_blob(&mut self, data: &[u8]) -> Result<(), StorageError> {
        if !self.split || data.is_empty() || data.len() > LARGE_BLOB_MAX_LEN {
            return Err(StorageError::Io);
        }
        self.large_blob = Some(data.to_vec());
        Ok(())
    }
    fn read_large_blob(&mut self, out: &mut [u8]) -> Result<usize, StorageError> {
        if !self.split {
            return Err(StorageError::Io);
        }
        let Some(blob) = self.large_blob.as_ref() else {
            return Ok(0);
        };
        let n = core::cmp::min(out.len(), blob.len());
        out[..n].copy_from_slice(&blob[..n]);
        Ok(n)
    }
}

fn storage() -> TestStorage {
    TestStorage {
        committed: Vec::new(),
        pending: Vec::new(),
        in_progress: false,
        capacity: 8192,
        split: false,
        large_blob: None,
    }
}

fn split_storage() -> TestStorage {
    TestStorage {
        split: true,
        ..storage()
    }
}

#[test]
fn fresh_roundtrip_is_empty_state() {
    let mut s = storage();
    let (loaded, blob) = State::load(&mut s).unwrap();
    assert!(blob.is_none());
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
        let mut c = StoredCredential {
            cred_id: [i + 1; 32],
            rp_id_hash: [0x55; 32],
            private_key: [0x77; 32],
            sign_count: 0x01020304,
            seq: i as u32 + 7,
            flags: CRED_FLAG_RK | (3 << CRED_PROTECT_SHIFT) | CRED_FLAG_CRED_BLOB,
            user_id_len: 8,
            user_name_len: 5,
            user_display_len: 5,
            cred_blob_len: 4,
            ..Default::default()
        };
        c.user_id[..8].copy_from_slice(b"user1234");
        c.user_name[..5].copy_from_slice(b"alice");
        c.user_display[..5].copy_from_slice(b"Alice");
        c.cred_blob[..4].copy_from_slice(b"blob");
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
    let mut blob = LargeBlob::fresh();
    blob.set(&[0x80; 20]).unwrap();

    let mut s = storage();
    st.commit(&mut s, &blob).unwrap();
    assert_eq!(s.committed.len(), st.embedded_serialized_len(&blob));

    let (loaded, loaded_blob) = State::load(&mut s).unwrap();
    let loaded_blob = loaded_blob.unwrap();
    assert_eq!(loaded_blob.as_bytes(), &[0x80u8; 20][..]);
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
        let c = StoredCredential {
            cred_id: [i; 32],
            rp_id_hash: [0xAA; 32],
            private_key: [0xBB; 32],
            user_id_len: 64,
            user_id: [i + 1; 64],
            user_name_len: 32,
            user_name: [b'x'; 32],
            user_display_len: 32,
            user_display: [b'y'; 32],
            ..Default::default()
        };
        st.add_credential(c).unwrap();
    }
    assert!(st.serialized_len() > 3 * PAGE_SIZE);
    assert!(st.serialized_len() <= MAX_STATE_LEN);

    let blob = LargeBlob::fresh();
    let mut s = storage();
    st.commit(&mut s, &blob).unwrap();
    let (loaded, _) = State::load(&mut s).unwrap();
    assert_eq!(loaded.cred_count, MAX_CREDENTIALS);
    assert_eq!(
        loaded.creds[MAX_CREDENTIALS - 1].user_id[63],
        MAX_CREDENTIALS as u8
    );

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
        *rng = rng
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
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
        for arr in st.min_pin_length_rp_hashes.iter_mut().take(rp_count) {
            for b in arr.iter_mut() {
                *b = next(&mut rng) as u8;
            }
        }
        let blob_len = LARGE_BLOB_MIN_LEN
            + (next(&mut rng) % (LARGE_BLOB_MAX_LEN - LARGE_BLOB_MIN_LEN + 1) as u32) as usize;
        let mut blob_data = vec![0u8; blob_len];
        for b in blob_data.iter_mut() {
            *b = next(&mut rng) as u8;
        }
        let mut blob = LargeBlob::fresh();
        blob.set(&blob_data).unwrap();
        let cred_count = (next(&mut rng) % (MAX_CREDENTIALS as u32 + 1)) as usize;
        st.cred_count = cred_count;
        for c in st.creds[..cred_count].iter_mut() {
            for b in c.cred_id.iter_mut() {
                *b = next(&mut rng) as u8;
            }
            for b in c.rp_id_hash.iter_mut() {
                *b = next(&mut rng) as u8;
            }
            for b in c.private_key.iter_mut() {
                *b = next(&mut rng) as u8;
            }
            c.sign_count = next(&mut rng);
            c.seq = next(&mut rng);
            c.flags = (next(&mut rng) & 0x03) as u8;
            c.user_id_len = (next(&mut rng) % (MAX_USER_ID_LEN as u32 + 1)) as u8;
            for b in c.user_id.iter_mut() {
                *b = next(&mut rng) as u8;
            }
            c.user_name_len = (next(&mut rng) % (MAX_USER_NAME_LEN as u32 + 1)) as u8;
            for b in c.user_name.iter_mut() {
                *b = next(&mut rng) as u8;
            }
            c.user_display_len = (next(&mut rng) % (MAX_USER_DISPLAY_NAME_LEN as u32 + 1)) as u8;
            for b in c.user_display.iter_mut() {
                *b = next(&mut rng) as u8;
            }
            c.cred_blob_len = (next(&mut rng) % (MAX_CRED_BLOB_LEN as u32 + 1)) as u8;
            for b in c.cred_blob.iter_mut() {
                *b = next(&mut rng) as u8;
            }
        }

        let mut s = if case % 2 == 0 {
            storage()
        } else {
            split_storage()
        };
        st.commit(&mut s, &blob).unwrap();
        let bytes = s.committed.clone();
        if case % 2 == 0 {
            assert_eq!(bytes.len(), st.embedded_serialized_len(&blob));
            assert!(bytes.len() <= MAX_STATE_LEN);
        } else {
            assert_eq!(bytes.len(), st.serialized_len());
            assert!(bytes.len() <= MAX_STATE_SNAPSHOT_LEN);
            assert_eq!(s.large_blob.as_deref(), Some(blob.as_bytes()));
        }
        let (loaded, loaded_blob) = State::load(&mut s).unwrap();
        let loaded_blob = match loaded_blob {
            Some(b) => b,
            None => {
                let mut raw = [0u8; LARGE_BLOB_MAX_LEN];
                let n = s.read_large_blob(&mut raw).unwrap();
                let mut b = LargeBlob::fresh();
                b.set(&raw[..n]).unwrap();
                b
            }
        };
        assert_eq!(loaded_blob.as_bytes(), blob.as_bytes());
        let mut s2 = if case % 2 == 0 {
            storage()
        } else {
            split_storage()
        };
        loaded.commit(&mut s2, &loaded_blob).unwrap();
        assert_eq!(s2.committed, bytes, "case {case} did not roundtrip");
        assert_eq!(
            loaded.hot_bytes(),
            st.hot_bytes(),
            "hot mismatch in case {case}"
        );
    }
}

#[test]
fn legacy_lks5_snapshot_loads_and_rewrites_as_current_version() {
    let mut st = State::fresh();
    st.pin_set = true;
    st.pin_hash = [0x5A; PIN_HASH_LEN];
    st.global_sign_count = 9;
    st.add_credential(StoredCredential {
        cred_id: [0x33; 32],
        rp_id_hash: [0x44; 32],
        private_key: [0x66; 32],
        flags: CRED_FLAG_RK,
        ..Default::default()
    })
    .unwrap();

    let blob = LargeBlob::fresh();
    let mut s = storage();
    st.commit(&mut s, &blob).unwrap();
    assert_eq!(&s.committed[..4], &LEGACY_MAGIC_LKS6);
    // Rewrite the header to the legacy magic, as an old firmware wrote it.
    s.committed[..4].copy_from_slice(&LEGACY_MAGIC_LKS5);

    let (loaded, legacy_blob) = State::load(&mut s).unwrap();
    assert_eq!(legacy_blob.unwrap().as_bytes(), blob.as_bytes());
    assert!(loaded.pin_set);
    assert_eq!(loaded.global_sign_count, 9);
    assert_eq!(loaded.cred_count, 1);
    assert_eq!(loaded.creds[0].private_key, [0x66; 32]);

    // Embedded storage keeps rewriting the v6 layout; split storage migrates
    // to v7 plus the dedicated large-blob region.
    loaded.commit(&mut s, &blob).unwrap();
    assert_eq!(&s.committed[..4], &LEGACY_MAGIC_LKS6);
    let mut split = split_storage();
    loaded.commit(&mut split, &blob).unwrap();
    assert_eq!(&split.committed[..4], &STATE_MAGIC);
    assert_eq!(&split.committed[..3], b"LKS");
    assert_eq!(split.committed[3], STATE_FORMAT_VERSION);
    assert_eq!(split.large_blob.as_deref(), Some(blob.as_bytes()));
    let (again, _) = State::load(&mut split).unwrap();
    assert_eq!(again.creds[0].cred_id, [0x33; 32]);
}

#[test]
fn unknown_snapshot_version_is_corrupt() {
    let st = State::fresh();
    let blob = LargeBlob::fresh();
    let mut s = storage();
    st.commit(&mut s, &blob).unwrap();
    s.committed[3] = STATE_FORMAT_VERSION.wrapping_add(1);
    assert_eq!(State::load(&mut s).err(), Some(StorageError::Corrupt));
    s.committed[3] = b'X';
    assert_eq!(State::load(&mut s).err(), Some(StorageError::Corrupt));
}
