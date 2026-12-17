use super::*;

#[test]
fn wrap_unwrap_roundtrip_and_tamper_rejected() {
    let key = [0x42u8; 32];
    let pk = [0x11u8; 32];
    let rp = [0x22u8; 32];
    let blob = b"cred-blob";
    let nonce = [0x33u8; WRAP_NONCE_LEN];
    let id = wrap(&key, &pk, &rp, 0x06, blob, &nonce).unwrap();
    // Ciphertext must not leak the plaintext key or RP hash.
    assert!(!id.windows(32).any(|w| w == pk || w == rp));
    let mut wc = unwrap(&key, &id).unwrap();
    assert_eq!(wc.private_key, pk);
    assert_eq!(wc.rp_id_hash, rp);
    assert_eq!(wc.flags, 0x06);
    assert_eq!(wc.cred_blob(), blob);
    wc.wipe();

    // Any single-bit change in ciphertext or tag is rejected.
    for i in [0usize, 5, 20, 60, WRAPPED_CRED_ID_LEN - 1] {
        let mut bad = id;
        bad[i] ^= 0x01;
        assert!(unwrap(&key, &bad).is_none(), "tamper at byte {i} accepted");
    }
    // A different device key cannot unwrap it.
    assert!(unwrap(&[0x43u8; 32], &id).is_none());
    // A different nonce produces a different ciphertext.
    let id2 = wrap(&key, &pk, &rp, 0x06, blob, &[0x34u8; WRAP_NONCE_LEN]).unwrap();
    assert_ne!(&id[17..129], &id2[17..129]);
    // All-zero device key is refused (device key not provisioned).
    assert!(wrap(&[0u8; 32], &pk, &rp, 0, &[], &nonce).is_none());
}
