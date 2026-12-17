//! Stateless (non-discoverable) credential IDs.
//!
//! To lift the 8-entry resident credential table limit, non-discoverable
//! credentials are not stored in the state snapshot at all: their private key,
//! RP hash, credProtect level and credBlob are encrypted and authenticated
//! into the credential ID returned to the relying party.
//!
//! Layout of a wrapped credential ID (145 bytes):
//!
//! ```text
//! version u8 (1) | nonce 16 | ciphertext 112 | tag 16
//! ```
//!
//! * `enc_key = HMAC-SHA256(device_key, "librekey-cred-enc-v1")`
//! * `mac_key = HMAC-SHA256(device_key, "librekey-cred-mac-v1")`
//! * ciphertext = AES-256-CBC(enc_key, IV = nonce, plaintext)
//! * tag = HMAC-SHA256(mac_key, version || nonce || ciphertext)[..16]
//!
//! Plaintext (112 bytes): `private_key 32 | rp_id_hash 32 | flags u8 |
//! cred_blob_len u8 | cred_blob 32 | reserved 14`.
//!
//! Confidentiality of the wrapper relies on the device key not being readable
//! (flash read-out protection); tamper detection is enforced by the HMAC tag
//! even without it.

use crate::crypto;

pub const WRAP_VERSION: u8 = 1;
pub const WRAP_NONCE_LEN: usize = 16;
pub const WRAP_PLAINTEXT_LEN: usize = 112;
pub const WRAP_TAG_LEN: usize = 16;
pub const WRAPPED_CRED_ID_LEN: usize = 1 + WRAP_NONCE_LEN + WRAP_PLAINTEXT_LEN + WRAP_TAG_LEN;

const ENC_LABEL: &[u8] = b"librekey-cred-enc-v1";
const MAC_LABEL: &[u8] = b"librekey-cred-mac-v1";

#[derive(Clone, Copy)]
pub struct WrappedCredential {
    pub private_key: [u8; 32],
    pub rp_id_hash: [u8; 32],
    pub flags: u8,
    pub cred_blob_len: u8,
    pub cred_blob: [u8; 32],
}

impl WrappedCredential {
    pub fn cred_blob(&self) -> &[u8] {
        &self.cred_blob[..self.cred_blob_len as usize]
    }

    pub fn wipe(&mut self) {
        crypto::zeroize(&mut self.private_key);
        crypto::zeroize(&mut self.cred_blob);
    }
}

/// Encrypt and authenticate the credential material into a credential ID.
/// `nonce` must be fresh random bytes from the platform.
pub fn wrap(
    device_key: &[u8; 32],
    private_key: &[u8; 32],
    rp_id_hash: &[u8; 32],
    flags: u8,
    cred_blob: &[u8],
    nonce: &[u8; WRAP_NONCE_LEN],
) -> Option<[u8; WRAPPED_CRED_ID_LEN]> {
    if cred_blob.len() > 32 || !device_key.iter().any(|&b| b != 0) {
        return None;
    }
    let enc_key = crypto::hmac_sha256(device_key, ENC_LABEL);
    let mac_key = crypto::hmac_sha256(device_key, MAC_LABEL);
    let mut out = [0u8; WRAPPED_CRED_ID_LEN];
    out[0] = WRAP_VERSION;
    out[1..1 + WRAP_NONCE_LEN].copy_from_slice(nonce);
    let ct_start = 1 + WRAP_NONCE_LEN;
    let ct_end = ct_start + WRAP_PLAINTEXT_LEN;
    {
        let ct = &mut out[ct_start..ct_end];
        ct[..32].copy_from_slice(private_key);
        ct[32..64].copy_from_slice(rp_id_hash);
        ct[64] = flags;
        ct[65] = cred_blob.len() as u8;
        ct[66..66 + cred_blob.len()].copy_from_slice(cred_blob);
    }
    if crypto::aes256_cbc_encrypt_iv(&enc_key, nonce, &mut out[ct_start..ct_end]).is_err() {
        crypto::zeroize(&mut out);
        return None;
    }
    let mut mac = crypto::hmac_sha256(&mac_key, &out[..ct_end]);
    out[ct_end..].copy_from_slice(&mac[..WRAP_TAG_LEN]);
    crypto::zeroize(&mut mac);
    Some(out)
}

/// Verify and decrypt a credential ID. Returns `None` for anything that was
/// not produced by this device key (bad length, version, tag or fields).
pub fn unwrap(device_key: &[u8; 32], id: &[u8]) -> Option<WrappedCredential> {
    if id.len() != WRAPPED_CRED_ID_LEN || id[0] != WRAP_VERSION {
        return None;
    }
    if !device_key.iter().any(|&b| b != 0) {
        return None;
    }
    let mac_key = crypto::hmac_sha256(device_key, MAC_LABEL);
    let enc_key = crypto::hmac_sha256(device_key, ENC_LABEL);
    let ct_end = 1 + WRAP_NONCE_LEN + WRAP_PLAINTEXT_LEN;
    let mac = crypto::hmac_sha256(&mac_key, &id[..ct_end]);
    if !crypto::ct_eq(&mac[..WRAP_TAG_LEN], &id[ct_end..]) {
        return None;
    }
    let mut nonce = [0u8; WRAP_NONCE_LEN];
    nonce.copy_from_slice(&id[1..1 + WRAP_NONCE_LEN]);
    let mut plain = [0u8; WRAP_PLAINTEXT_LEN];
    plain.copy_from_slice(&id[1 + WRAP_NONCE_LEN..ct_end]);
    if crypto::aes256_cbc_decrypt_iv(&enc_key, &nonce, &mut plain).is_err() {
        crypto::zeroize(&mut plain);
        return None;
    }
    if plain[65] > 32 || plain[98..].iter().any(|&b| b != 0) {
        crypto::zeroize(&mut plain);
        return None;
    }
    let mut out = WrappedCredential {
        private_key: [0; 32],
        rp_id_hash: [0; 32],
        flags: plain[64],
        cred_blob_len: plain[65],
        cred_blob: [0; 32],
    };
    out.private_key.copy_from_slice(&plain[..32]);
    out.rp_id_hash.copy_from_slice(&plain[32..64]);
    let blen = out.cred_blob_len as usize;
    out.cred_blob[..blen].copy_from_slice(&plain[66..66 + blen]);
    crypto::zeroize(&mut plain);
    Some(out)
}

#[cfg(test)]
mod tests {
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
}
