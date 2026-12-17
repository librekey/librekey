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
    let label: &[u8] = if uv {
        b"librekey hmac-secret uv"
    } else {
        b"librekey hmac-secret"
    };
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
    if !data.len().is_multiple_of(16) {
        return Err(CryptoError::BadLength);
    }
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev = *iv;
    for block in data.as_chunks_mut::<16>().0 {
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
    if !data.len().is_multiple_of(16) {
        return Err(CryptoError::BadLength);
    }
    let cipher = Aes256::new(GenericArray::from_slice(key));
    let mut prev = *iv;
    for block in data.as_chunks_mut::<16>().0 {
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
pub fn ecdh(
    scalar: &[u8; 32],
    peer_x: &[u8; 32],
    peer_y: &[u8; 32],
) -> Result<[u8; 32], CryptoError> {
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
/// Used by the host simulator and tests; firmware does not call it, so it is
/// compiled out unless the `verify` feature (or a test build) is enabled.
#[cfg(any(test, feature = "verify"))]
pub fn verify_der(x: &[u8; 32], y: &[u8; 32], msg: &[u8], der: &[u8]) -> bool {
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

/// Fold an arbitrary prefix (chip/board identifiers and tags) and boot-time
/// jitter into a 32-byte DRBG seed.
///
/// The prefix and the leading jitter bytes share a 96-byte initial hash;
/// remaining jitter is folded in 32-byte chunks so no boot entropy is
/// silently truncated.
pub fn fold_drbg_seed(prefix: &[&[u8]], jitter: &[u8]) -> [u8; 32] {
    let mut buf = [0u8; 96];
    let mut len = 0;
    for part in prefix {
        let take = core::cmp::min(part.len(), buf.len() - len);
        buf[len..len + take].copy_from_slice(&part[..take]);
        len += take;
    }
    let take = core::cmp::min(jitter.len(), buf.len() - len);
    buf[len..len + take].copy_from_slice(&jitter[..take]);
    len += take;
    let mut folded = sha256(&buf[..len]);
    let mut off = take;
    while off < jitter.len() {
        let chunk = core::cmp::min(32, jitter.len() - off);
        let mut h_in = [0u8; 64];
        h_in[..32].copy_from_slice(&folded);
        h_in[32..32 + chunk].copy_from_slice(&jitter[off..off + chunk]);
        folded = sha256(&h_in[..32 + chunk]);
        off += chunk;
    }
    folded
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
mod tests;
