use super::*;

fn fill_seq(mut ctr: u8) -> impl FnMut(&mut [u8]) {
    move |out: &mut [u8]| {
        for b in out.iter_mut() {
            ctr = ctr.wrapping_add(1);
            *b = ctr;
        }
    }
}

#[test]
fn sign_and_verify() {
    use p256::ecdsa::{Signature, VerifyingKey, signature::Verifier};

    let scalar = generate_keypair(&mut fill_seq(0)).unwrap();
    let (x, y) = public_key_xy(&scalar).unwrap();
    let msg = b"librekey test message";
    let mut der = [0u8; DER_SIG_MAX_LEN];
    let n = sign_der(&scalar, msg, &mut der).unwrap();

    let mut sec1 = [0u8; 65];
    sec1[0] = 0x04;
    sec1[1..33].copy_from_slice(&x);
    sec1[33..65].copy_from_slice(&y);
    let vk = VerifyingKey::from_sec1_bytes(&sec1).unwrap();
    let sig = Signature::from_der(&der[..n]).unwrap();
    vk.verify(msg, &sig).unwrap();

    // RFC 6979 determinism.
    let mut der2 = [0u8; DER_SIG_MAX_LEN];
    let n2 = sign_der(&scalar, msg, &mut der2).unwrap();
    assert_eq!(&der[..n], &der2[..n2]);
}

#[test]
fn ecdh_agrees_both_ways() {
    let a = generate_keypair(&mut fill_seq(1)).unwrap();
    let b = generate_keypair(&mut fill_seq(2)).unwrap();
    let (ax, ay) = public_key_xy(&a).unwrap();
    let (bx, by) = public_key_xy(&b).unwrap();
    assert_eq!(ecdh(&a, &bx, &by).unwrap(), ecdh(&b, &ax, &ay).unwrap());
}

#[test]
fn aes_cbc_roundtrip() {
    let key = [0x42u8; 32];
    let mut data = *b"0123456789abcdef0123456789abcdef";
    let plain = data;
    aes256_cbc_encrypt_zero_iv(&key, &mut data).unwrap();
    assert_ne!(data, plain);
    aes256_cbc_decrypt_zero_iv(&key, &mut data).unwrap();
    assert_eq!(data, plain);
}

#[test]
fn hkdf_matches_rfc5869_case1() {
    let ikm = [0x0bu8; 22];
    let salt = [
        0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
    ];
    let info = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
    let prk = hkdf_extract(&salt, &ikm);
    assert_eq!(
        prk,
        [
            0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4, 0x7b,
            0xba, 0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec, 0x84, 0x4a,
            0xd7, 0xc2, 0xb3, 0xe5
        ]
    );
    let okm = hkdf_expand_32(&prk, &info);
    assert_eq!(
        okm,
        [
            0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0, 0x36,
            0x2f, 0x2a, 0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0, 0x2d, 0x56,
            0xec, 0xc4, 0xc5, 0xbf
        ]
    );
}

#[test]
fn drbg_is_deterministic_and_streaming() {
    let mut a = Drbg::from_seed(b"seed");
    let mut b = Drbg::from_seed(b"seed");
    let mut out_a = [0u8; 48];
    let mut out_b = [0u8; 48];
    a.fill(&mut out_a);
    b.fill(&mut out_b[..16]);
    b.fill(&mut out_b[16..]);
    assert_eq!(out_a, out_b);
    assert_ne!(out_a[..32], out_a[32..]);
}
