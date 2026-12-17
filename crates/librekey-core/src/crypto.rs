//! Software cryptography used by the authenticator.
//!
//! All primitives are pure Rust (`p256`, `sha2`, `hmac`, `aes`) so the same
//! code runs on every chip. A chip with a hardware accelerator can later
//! replace this module through the `Crypto` seam documented in
//! `docs/architecture.md`; for now the functions here are the only place that
//! touches keys.

use aes::cipher::{BlockDecrypt, BlockEncrypt, KeyInit, generic_array::GenericArray};
use hmac::{Hmac, Mac};
use p256::ecdsa::SigningKey;
use p256::ecdsa::signature::Signer;
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;
type Aes256 = aes::Aes256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CryptoError {
    /// Bytes did not form a valid P-256 scalar / point.
    InvalidKey,
    /// Signature output buffer too small.
    BufferFull,
    /// AES input length was not a multiple of 16.
    BadLength,
}

pub const P256_SCALAR_LEN: usize = 32;
pub const P256_POINT_LEN: usize = 32;
/// Maximum size of an ASN.1 DER ECDSA P-256 signature.
pub const DER_SIG_MAX_LEN: usize = 72;

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().into()
}

pub fn sha256_two(a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(a);
    h.update(b);
    h.finalize().into()
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

pub fn hmac_sha256_two(key: &[u8], a: &[u8], b: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(a);
    mac.update(b);
    mac.finalize().into_bytes().into()
}

/// Incremental HMAC-SHA-256 (for messages assembled from several slices).
pub struct HmacCtx {
    inner: HmacSha256,
}

impl HmacCtx {
    pub fn new(key: &[u8]) -> Self {
        Self {
            inner: <HmacSha256 as Mac>::new_from_slice(key).expect("HMAC accepts any key length"),
        }
    }

    pub fn update(&mut self, data: &[u8]) {
        self.inner.update(data);
    }

    pub fn finalize(self) -> [u8; 32] {
        self.inner.finalize().into_bytes().into()
    }
}

/// HKDF-Extract (RFC 5869).
pub fn hkdf_extract(salt: &[u8], ikm: &[u8]) -> [u8; 32] {
    hmac_sha256(salt, ikm)
}

/// HKDF-Expand (RFC 5869) for a single output block (L <= 32).
pub fn hkdf_expand_32(prk: &[u8; 32], info: &[u8]) -> [u8; 32] {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(prk).expect("HMAC accepts any key length");
    mac.update(info);
    mac.update(&[0x01]);
    mac.finalize().into_bytes().into()
}

/// CTAP2 `pinUvAuthProtocol` 2 shared secret derivation (CTAP 2.1 §6.5.7):
/// `HKDF-SHA-256(salt = 32 zero bytes, ikm = ECDH x-coordinate)`.
pub fn pin_protocol2_shared_secret(ecdh_x: &[u8; 32]) -> [u8; 32] {
    let salt = [0u8; 32];
    let prk = hkdf_extract(&salt, ecdh_x);
    hkdf_expand_32(&prk, b"CTAP2 HMAC key")
}

/// The second derived key of `pinUvAuthProtocol` 2 (AES-256-CBC key).
pub fn pin_protocol2_aes_key(ecdh_x: &[u8; 32]) -> [u8; 32] {
    let salt = [0u8; 32];
    let prk = hkdf_extract(&salt, ecdh_x);
    hkdf_expand_32(&prk, b"CTAP2 AES key")
}

/// Constant-time comparison for secrets / MACs.
/// Per-credential secret used by the hmac-secret extension. Derived from the
/// credential key with a domain label so it needs no extra state; the UV and
/// non-UV variants are independent (CTAP 2.1 §12.5).
pub fn hmac_secret_random(private_key: &[u8; 32], uv: bool) -> [u8; 32] {
    let label: &[u8] = if uv { b"librekey hmac-secret uv" } else { b"librekey hmac-secret" };
    hmac_sha256(private_key, label)
}

/// largeBlobKey of a credential (CTAP 2.1 §12.6), derived from the key so it
/// cannot be obtained through the hmac-secret extension with a fixed salt.
pub fn large_blob_key(private_key: &[u8; 32]) -> [u8; 32] {
    hmac_sha256(private_key, b"librekey largeBlobKey")
}

/// Best-effort secure wipe: volatile byte writes plus a compiler fence so the
/// store is not optimized away. Used for keys, PIN material and session state.
pub fn zeroize(data: &mut [u8]) {
    for b in data.iter_mut() {
        // SAFETY: plain volatile write to a valid, uniquely-borrowed byte.
        unsafe { core::ptr::write_volatile(b as *mut u8, 0) };
    }
    core::sync::atomic::compiler_fence(core::sync::atomic::Ordering::SeqCst);
}

pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// AES-256-CBC encrypt in place with a zero IV (as required by CTAP2 clientPIN).
/// `data.len()` must be a multiple of 16.
pub fn aes256_cbc_encrypt_zero_iv(key: &[u8; 32], data: &mut [u8]) -> Result<(), CryptoError> {
    aes256_cbc_encrypt_iv(key, &[0u8; 16], data)
}

/// AES-256-CBC encrypt in place with an explicit IV.
/// `data.len()` must be a multiple of 16.
pub fn aes256_cbc_encrypt_iv(
    key: &[u8; 32],
    iv: &[u8; 16],
    data: &mut [u8],
) -> Result<(), CryptoError> {
    if data.len() % 16 != 0 {
        return Err(CryptoError::BadLength);
    }
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev = *iv;
    for block in data.chunks_exact_mut(16) {
        for i in 0..16 {
            block[i] ^= prev[i];
        }
        cipher.encrypt_block(GenericArray::from_mut_slice(block));
        prev.copy_from_slice(block);
    }
    Ok(())
}

/// AES-256-CBC decrypt in place with a zero IV.
pub fn aes256_cbc_decrypt_zero_iv(key: &[u8; 32], data: &mut [u8]) -> Result<(), CryptoError> {
    aes256_cbc_decrypt_iv(key, &[0u8; 16], data)
}

/// AES-256-CBC decrypt in place with an explicit IV.
pub fn aes256_cbc_decrypt_iv(
    key: &[u8; 32],
    iv: &[u8; 16],
    data: &mut [u8],
) -> Result<(), CryptoError> {
    if data.len() % 16 != 0 {
        return Err(CryptoError::BadLength);
    }
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev = *iv;
    for block in data.chunks_exact_mut(16) {
        let mut ct = [0u8; 16];
        ct.copy_from_slice(block);
        cipher.decrypt_block(GenericArray::from_mut_slice(block));
        for i in 0..16 {
            block[i] ^= prev[i];
        }
        prev = ct;
    }
    Ok(())
}

/// Create a P-256 key pair from 32 bytes of platform randomness. Repeats until
/// the scalar is valid (probability of rejection is negligible).
pub fn generate_keypair(fill_random: &mut dyn FnMut(&mut [u8])) -> Result<[u8; 32], CryptoError> {
    let mut scalar = [0u8; 32];
    for _ in 0..8 {
        fill_random(&mut scalar);
        if SigningKey::from_slice(&scalar).is_ok() {
            return Ok(scalar);
        }
    }
    Err(CryptoError::InvalidKey)
}

/// Return the uncompressed affine coordinates (x, y) of the public key.
pub fn public_key_xy(scalar: &[u8; 32]) -> Result<([u8; 32], [u8; 32]), CryptoError> {
    let sk = SigningKey::from_slice(scalar).map_err(|_| CryptoError::InvalidKey)?;
    let point = sk.verifying_key().to_encoded_point(false);
    let bytes = point.as_bytes();
    if bytes.len() != 65 || bytes[0] != 0x04 {
        return Err(CryptoError::InvalidKey);
    }
    let mut x = [0u8; 32];
    let mut y = [0u8; 32];
    x.copy_from_slice(&bytes[1..33]);
    y.copy_from_slice(&bytes[33..65]);
    Ok((x, y))
}

/// Deterministic (RFC 6979) ECDSA P-256 / SHA-256 signature, ASN.1 DER encoded.
/// Returns the number of bytes written to `out`.
pub fn sign_der(scalar: &[u8; 32], msg: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let sk = SigningKey::from_slice(scalar).map_err(|_| CryptoError::InvalidKey)?;
    let sig: p256::ecdsa::Signature = sk.sign(msg);
    // Encode r || s as an ASN.1 DER SEQUENCE of two INTEGERs directly; this
    // keeps the DER codec crates out of the firmware image.
    let raw = sig.to_bytes();
    if out.len() < 72 {
        return Err(CryptoError::BufferFull);
    }
    out[0] = 0x30;
    let r = der_integer(&raw[..32], &mut out[2..])?;
    let s = der_integer(&raw[32..], &mut out[2 + r..])?;
    out[1] = (r + s) as u8; // at most 70, fits in the short form
    Ok(2 + r + s)
}

/// Write `v` (big-endian, may have leading zeros) as a DER INTEGER and return
/// the number of bytes written.
fn der_integer(v: &[u8], out: &mut [u8]) -> Result<usize, CryptoError> {
    let mut i = 0;
    while i + 1 < v.len() && v[i] == 0 {
        i += 1;
    }
    let v = &v[i..];
    let pad = usize::from(v[0] & 0x80 != 0);
    let n = 2 + pad + v.len();
    if out.len() < n {
        return Err(CryptoError::BufferFull);
    }
    out[0] = 0x02;
    out[1] = (pad + v.len()) as u8;
    if pad != 0 {
        out[2] = 0;
    }
    out[2 + pad..n].copy_from_slice(v);
    Ok(n)
}

/// ECDH over P-256: returns the 32-byte x-coordinate of the shared point.
pub fn ecdh(scalar: &[u8; 32], peer_x: &[u8; 32], peer_y: &[u8; 32]) -> Result<[u8; 32], CryptoError> {
    let sk = p256::SecretKey::from_slice(scalar).map_err(|_| CryptoError::InvalidKey)?;
    let mut sec1 = [0u8; 65];
    sec1[0] = 0x04;
    sec1[1..33].copy_from_slice(peer_x);
    sec1[33..65].copy_from_slice(peer_y);
    let pk = p256::PublicKey::from_sec1_bytes(&sec1).map_err(|_| CryptoError::InvalidKey)?;
    let shared = p256::ecdh::diffie_hellman(sk.to_nonzero_scalar(), pk.as_affine());
    let mut out = [0u8; 32];
    out.copy_from_slice(shared.raw_secret_bytes().as_slice());
    Ok(out)
}

/// Verify an ASN.1 DER encoded ECDSA P-256 / SHA-256 signature.
/// Used by the host simulator and tests; firmware does not call it.
pub fn verify_der(
    x: &[u8; 32],
    y: &[u8; 32],
    msg: &[u8],
    der: &[u8],
) -> bool {
    use p256::ecdsa::signature::Verifier;
    use p256::ecdsa::{Signature, VerifyingKey};

    let mut sec1 = [0u8; 65];
    sec1[0] = 0x04;
    sec1[1..33].copy_from_slice(x);
    sec1[33..65].copy_from_slice(y);
    let Ok(vk) = VerifyingKey::from_sec1_bytes(&sec1) else {
        return false;
    };
    let Ok(sig) = Signature::from_der(der) else {
        return false;
    };
    vk.verify(msg, &sig).is_ok()
}

/// SHA-256 based deterministic random bit generator (counter mode).
///
/// The platform seeds it with the best entropy it has (see CH32V203's
/// `entropy.rs`). Output blocks are `SHA-256(key || counter_le)`.
pub struct Drbg {
    key: [u8; 32],
    counter: u64,
    block: [u8; 32],
    pos: usize,
}

impl Drbg {
    pub fn from_seed(seed: &[u8]) -> Self {
        Self {
            key: sha256(seed),
            counter: 0,
            block: [0; 32],
            pos: 32,
        }
    }

    /// Mix additional entropy into the generator.
    pub fn reseed(&mut self, extra: &[u8]) {
        let mut h = Sha256::new();
        h.update(self.key);
        h.update(extra);
        h.update(self.counter.to_le_bytes());
        self.key = h.finalize().into();
        self.counter = 0;
        self.pos = 32;
    }

    pub fn fill(&mut self, out: &mut [u8]) {
        let mut written = 0;
        while written < out.len() {
            if self.pos >= 32 {
                let mut h = Sha256::new();
                h.update(self.key);
                h.update(self.counter.to_le_bytes());
                self.counter = self.counter.wrapping_add(1);
                self.block = h.finalize().into();
                self.pos = 0;
                // Ratchet: mix the emitted block into the key immediately so
                // a later state compromise cannot rewind to earlier outputs
                // (backtracking resistance). The stream stays deterministic.
                let mut rh = Sha256::new();
                rh.update(self.key);
                rh.update(self.block);
                rh.update(b"librekey-drbg-ratchet");
                self.key = rh.finalize().into();
            }
            let n = core::cmp::min(32 - self.pos, out.len() - written);
            out[written..written + n].copy_from_slice(&self.block[self.pos..self.pos + n]);
            self.pos += n;
            written += n;
        }
    }
}

impl Drop for Drbg {
    fn drop(&mut self) {
        zeroize(&mut self.key);
        zeroize(&mut self.block);
        self.counter = 0;
        self.pos = 32;
    }
}

#[cfg(test)]
mod tests {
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
        let salt = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c];
        let info = [0xf0, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9];
        let prk = hkdf_extract(&salt, &ikm);
        assert_eq!(
            prk,
            [
                0x07, 0x77, 0x09, 0x36, 0x2c, 0x2e, 0x32, 0xdf, 0x0d, 0xdc, 0x3f, 0x0d, 0xc4,
                0x7b, 0xba, 0x63, 0x90, 0xb6, 0xc7, 0x3b, 0xb5, 0x0f, 0x9c, 0x31, 0x22, 0xec,
                0x84, 0x4a, 0xd7, 0xc2, 0xb3, 0xe5
            ]
        );
        let okm = hkdf_expand_32(&prk, &info);
        assert_eq!(
            okm,
            [
                0x3c, 0xb2, 0x5f, 0x25, 0xfa, 0xac, 0xd5, 0x7a, 0x90, 0x43, 0x4f, 0x64, 0xd0,
                0x36, 0x2f, 0x2a, 0x2d, 0x2d, 0x0a, 0x90, 0xcf, 0x1a, 0x5a, 0x4c, 0x5d, 0xb0,
                0x2d, 0x56, 0xec, 0xc4, 0xc5, 0xbf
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
}