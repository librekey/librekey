//! authenticatorClientPIN (0x06) — PIN/UV Auth Protocols 1 and 2.
//!
//! Supported subcommands:
//! * 0x01 getPINRetries
//! * 0x02 getKeyAgreement
//! * 0x03 setPIN
//! * 0x04 changePIN
//! * 0x05 getPINToken (legacy, grants mc|ga)
//! * 0x09 getPinUvAuthTokenUsingPinWithPermissions (CTAP 2.1 permissions)
//!
//! 0x06 (getPinUvAuthTokenUsingUvWithPermissions) and 0x07 (getUVRetries)
//! need a built-in UV authenticator, which this core does not provide while
//! clientPIN mode is active; in internal-PIN mode clientPIN is rejected as a
//! whole ([`CtapError::UnsupportedOption`]).

use super::*;
use crate::authenticator::{Authenticator, PIN_AUTH_BLOCK_STREAK, perm};
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{MAX_PIN_LENGTH, MAX_PIN_RETRIES, PIN_HASH_LEN};
use crate::storage::Storage;

const SUB_GET_RETRIES: u64 = 0x01;
const SUB_GET_KEY_AGREEMENT: u64 = 0x02;
const SUB_SET_PIN: u64 = 0x03;
const SUB_CHANGE_PIN: u64 = 0x04;
const SUB_GET_PIN_TOKEN: u64 = 0x05;
const SUB_GET_PIN_TOKEN_USING_UV: u64 = 0x06;
const SUB_GET_UV_RETRIES: u64 = 0x07;
const SUB_GET_PIN_TOKEN_WITH_PERMISSIONS: u64 = 0x09;

const PIN_PADDED_LEN: usize = 64;
const PIN_HASH_ENC_LEN: usize = 16;

#[inline(never)]
pub(crate) fn handle<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    data: &[u8],
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<usize> {
    if auth.state.uv_internal() {
        // Internal-PIN mode: the host cannot manage the PIN over clientPIN.
        return Err(CtapError::UnsupportedOption);
    }
    let mut it = MapIter::new(Reader::new(data))?;
    let mut protocol: Option<u64> = None;
    let mut sub: Option<u64> = None;
    let mut key_agreement: Option<([u8; 32], [u8; 32])> = None;
    let mut pin_param: Option<&[u8]> = None;
    let mut new_pin_enc: Option<&[u8]> = None;
    let mut pin_hash_enc: Option<&[u8]> = None;
    let mut permissions: Option<u64> = None;
    let mut rp_id: Option<&str> = None;

    while let Some(key) = it.next_key()? {
        match key {
            Key::Int(1) => protocol = Some(it.r.read_uint().cbor()?),
            Key::Int(2) => sub = Some(it.r.read_uint().cbor()?),
            Key::Int(3) => key_agreement = Some(parse_cose_p256_public(&mut it.r)?),
            Key::Int(4) => pin_param = Some(it.r.read_bytes().cbor()?),
            Key::Int(5) => new_pin_enc = Some(it.r.read_bytes().cbor()?),
            Key::Int(6) => pin_hash_enc = Some(it.r.read_bytes().cbor()?),
            Key::Int(9) => permissions = Some(it.r.read_uint().cbor()?),
            Key::Int(10) => rp_id = Some(it.r.read_text().cbor()?),
            _ => it.skip_value()?,
        }
    }
    let done = it.finish()?;
    done.finish().cbor()?;

    let sub = sub.ok_or(CtapError::MissingParameter)?;
    match sub {
        SUB_GET_RETRIES => get_pin_retries(auth, out),
        SUB_GET_KEY_AGREEMENT => get_key_agreement(auth, out),
        SUB_SET_PIN => set_pin(
            auth,
            protocol,
            key_agreement,
            pin_param,
            new_pin_enc,
            pin_hash_enc,
            out,
        ),
        SUB_CHANGE_PIN => change_pin(
            auth,
            protocol,
            key_agreement,
            pin_param,
            new_pin_enc,
            pin_hash_enc,
            out,
        ),
        SUB_GET_PIN_TOKEN => {
            if permissions.is_some() || rp_id.is_some() {
                return Err(CtapError::InvalidParameter);
            }
            get_pin_token(
                auth,
                protocol,
                key_agreement,
                pin_param,
                pin_hash_enc,
                out,
                now_ms,
            )
        }
        SUB_GET_PIN_TOKEN_USING_UV | SUB_GET_UV_RETRIES => Err(CtapError::UnsupportedOption),
        SUB_GET_PIN_TOKEN_WITH_PERMISSIONS => get_pin_token_with_permissions(
            auth,
            protocol,
            key_agreement,
            pin_param,
            pin_hash_enc,
            permissions,
            rp_id,
            out,
            now_ms,
        ),
        _ => Err(CtapError::InvalidSubcommand),
    }
}

fn get_pin_retries<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    out: &mut [u8],
) -> CtapResult<usize> {
    let mut w = cbor::Writer::new(out);
    w.map(1).cbor()?;
    w.uint(3).cbor()?;
    w.uint(auth.state.pin_retries as u64).cbor()?;
    Ok(w.len())
}

fn get_key_agreement<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    out: &mut [u8],
) -> CtapResult<usize> {
    let scalar = crypto::generate_keypair(&mut |buf| auth.platform.fill_random(buf))
        .map_err(|_| CtapError::Processing)?;
    let (x, y) = crypto::public_key_xy(&scalar).map_err(|_| CtapError::Processing)?;
    auth.set_key_agreement(scalar);

    let mut w = cbor::Writer::new(out);
    w.map(1).cbor()?;
    w.uint(1).cbor()?;
    write_cose_p256_key(&mut w, -25, &x, &y).cbor()?;
    Ok(w.len())
}

/// Derived keys for one clientPIN exchange.
struct SessionKeys {
    enc_key: [u8; 32],
    auth_key: [u8; 32],
}

impl Drop for SessionKeys {
    fn drop(&mut self) {
        crypto::zeroize(&mut self.enc_key);
        crypto::zeroize(&mut self.auth_key);
    }
}

fn session_keys<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    protocol: Option<u64>,
    peer: Option<([u8; 32], [u8; 32])>,
    key_agreement_required: bool,
) -> CtapResult<(u8, SessionKeys)> {
    let protocol = protocol.ok_or(CtapError::MissingParameter)?;
    if protocol != 1 && protocol != 2 {
        return Err(CtapError::InvalidParameter);
    }
    if !key_agreement_required {
        return Ok((
            protocol as u8,
            SessionKeys {
                enc_key: [0; 32],
                auth_key: [0; 32],
            },
        ));
    }
    let (px, py) = peer.ok_or(CtapError::MissingParameter)?;
    let priv_key = auth.key_agreement.ok_or(CtapError::InvalidParameter)?;
    let mut shared_x =
        crypto::ecdh(&priv_key, &px, &py).map_err(|_| CtapError::InvalidParameter)?;
    let keys = if protocol == 1 {
        SessionKeys {
            enc_key: shared_x,
            auth_key: shared_x,
        }
    } else {
        SessionKeys {
            enc_key: crypto::pin_protocol2_aes_key(&shared_x),
            auth_key: crypto::pin_protocol2_shared_secret(&shared_x),
        }
    };
    crypto::zeroize(&mut shared_x);
    Ok((protocol as u8, keys))
}

fn verify_param(protocol: u8, auth_key: &[u8; 32], parts: &[&[u8]], param: &[u8]) -> bool {
    let mut mac = crypto::HmacCtx::new(auth_key);
    for p in parts {
        mac.update(p);
    }
    let expected = mac.finalize();
    let want = if protocol == 1 { 16 } else { 32 };
    param.len() == want && crypto::ct_eq(&expected[..want], param)
}

/// Verify `pin_hash_enc`: decrypt it with the session enc key and compare to
/// the stored PIN hash.
fn verify_pin_hash_enc(
    state_pin_hash: &[u8; PIN_HASH_LEN],
    enc_key: &[u8; 32],
    pin_hash_enc: &[u8],
) -> CtapResult<bool> {
    if pin_hash_enc.len() != PIN_HASH_ENC_LEN {
        return Err(CtapError::InvalidParameter);
    }
    let mut buf = [0u8; 16];
    buf.copy_from_slice(pin_hash_enc);
    crypto::aes256_cbc_decrypt_zero_iv(enc_key, &mut buf)
        .map_err(|_| CtapError::InvalidParameter)?;
    let ok = crypto::ct_eq(&buf, state_pin_hash);
    crypto::zeroize(&mut buf);
    Ok(ok)
}

/// Decrypt and validate a padded PIN. Returns the raw buffer, its byte
/// length and its length in Unicode code points.
fn decrypt_new_pin(
    enc_key: &[u8; 32],
    new_pin_enc: &[u8],
    min_codepoints: u8,
) -> CtapResult<([u8; PIN_PADDED_LEN], usize, u8)> {
    if new_pin_enc.len() != PIN_PADDED_LEN {
        return Err(CtapError::InvalidParameter);
    }
    let mut buf = [0u8; PIN_PADDED_LEN];
    buf.copy_from_slice(new_pin_enc);
    crypto::aes256_cbc_decrypt_zero_iv(enc_key, &mut buf)
        .map_err(|_| CtapError::InvalidParameter)?;
    let pin_len = buf
        .iter()
        .position(|&b| b == 0)
        .ok_or(CtapError::PinPolicyViolation)?;
    if !(MIN_PIN_LENGTH..=MAX_PIN_BYTES).contains(&pin_len) {
        return Err(CtapError::PinPolicyViolation);
    }
    let pin = core::str::from_utf8(&buf[..pin_len]).map_err(|_| CtapError::PinPolicyViolation)?;
    let codepoints = pin
        .as_bytes()
        .iter()
        .filter(|b| (*b & 0xC0) != 0x80)
        .count();
    if codepoints < min_codepoints as usize || codepoints > MAX_PIN_LENGTH as usize {
        return Err(CtapError::PinPolicyViolation);
    }
    Ok((buf, pin_len, codepoints as u8))
}

pub(crate) fn pin_hash(pin: &[u8]) -> [u8; PIN_HASH_LEN] {
    let full = crypto::sha256(pin);
    let mut h = [0u8; PIN_HASH_LEN];
    h.copy_from_slice(&full[..PIN_HASH_LEN]);
    h
}

/// Refuse a PIN proof before looking at any PIN material: a spent retry
/// budget, or too many consecutive mismatches since power-up.
fn pin_proof_gate<S: Storage, P: Platform>(auth: &Authenticator<S, P>) -> CtapResult<()> {
    if auth.state.pin_retries == 0 {
        return Err(CtapError::PinBlocked);
    }
    if auth.pin_fail_streak >= PIN_AUTH_BLOCK_STREAK {
        return Err(CtapError::PinAuthBlocked);
    }
    Ok(())
}

/// Record a failed PIN attempt in flash and return the CTAP error to report.
fn pin_failure<S: Storage, P: Platform>(auth: &mut Authenticator<S, P>) -> CtapError {
    auth.state.pin_retries = auth.state.pin_retries.saturating_sub(1);
    auth.pin_fail_streak = auth.pin_fail_streak.saturating_add(1);
    // If the attempt cannot be recorded durably, fail closed: lock the PIN
    // in RAM instead of allowing more guesses until the next boot restores
    // the previous retry budget.
    if auth.persist_hot().is_err() {
        auth.state.pin_retries = 0;
        return CtapError::Processing;
    }
    if auth.state.pin_retries == 0 {
        CtapError::PinBlocked
    } else if auth.pin_fail_streak >= PIN_AUTH_BLOCK_STREAK {
        CtapError::PinAuthBlocked
    } else {
        CtapError::PinInvalid
    }
}

fn pin_success<S: Storage, P: Platform>(auth: &mut Authenticator<S, P>) -> CtapResult<()> {
    auth.pin_fail_streak = 0;
    if auth.state.pin_retries != MAX_PIN_RETRIES {
        auth.state.pin_retries = MAX_PIN_RETRIES;
        auth.persist_hot()?;
    }
    Ok(())
}

fn empty_map(out: &mut [u8]) -> CtapResult<usize> {
    let mut w = cbor::Writer::new(out);
    w.map(0).cbor()?;
    Ok(w.len())
}

fn set_pin<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    protocol: Option<u64>,
    peer: Option<([u8; 32], [u8; 32])>,
    pin_param: Option<&[u8]>,
    new_pin_enc: Option<&[u8]>,
    pin_hash_enc: Option<&[u8]>,
    out: &mut [u8],
) -> CtapResult<usize> {
    if auth.state.pin_retries == 0 {
        return Err(CtapError::PinBlocked);
    }
    if auth.state.pin_set {
        return Err(CtapError::PinAuthInvalid);
    }
    let (protocol, keys) = session_keys(auth, protocol, peer, true)?;
    let new_pin_enc = new_pin_enc.ok_or(CtapError::MissingParameter)?;
    let param = pin_param.ok_or(CtapError::MissingParameter)?;
    if !verify_param(protocol, &keys.auth_key, &[new_pin_enc], param) {
        return Err(CtapError::PinAuthInvalid);
    }
    let (mut padded, pin_len, codepoints) =
        decrypt_new_pin(&keys.enc_key, new_pin_enc, auth.state.min_pin_length)?;
    let new_hash = pin_hash(&padded[..pin_len]);
    crypto::zeroize(&mut padded);

    // Protocol 1 additionally sends the encrypted PIN hash so the platform
    // proves it knows the plaintext PIN; protocol 2 authenticates newPinEnc
    // with the HKDF-derived HMAC key instead.
    if protocol == 1 {
        let phe = pin_hash_enc.ok_or(CtapError::MissingParameter)?;
        if !verify_pin_hash_enc(&new_hash, &keys.enc_key, phe)? {
            return Err(CtapError::PinAuthInvalid);
        }
    }

    auth.commit_state_changes(&mut |s| {
        s.pin_hash = new_hash;
        s.pin_set = true;
        s.pin_retries = MAX_PIN_RETRIES;
        s.pin_len_codepoints = codepoints;
    })?;
    auth.clear_pin_token();
    empty_map(out)
}

fn change_pin<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    protocol: Option<u64>,
    peer: Option<([u8; 32], [u8; 32])>,
    pin_param: Option<&[u8]>,
    new_pin_enc: Option<&[u8]>,
    pin_hash_enc: Option<&[u8]>,
    out: &mut [u8],
) -> CtapResult<usize> {
    if !auth.state.pin_set {
        return Err(CtapError::PinNotSet);
    }
    pin_proof_gate(auth)?;
    let (protocol, keys) = session_keys(auth, protocol, peer, true)?;
    let new_pin_enc = new_pin_enc.ok_or(CtapError::MissingParameter)?;
    let pin_hash_enc = pin_hash_enc.ok_or(CtapError::MissingParameter)?;
    let param = pin_param.ok_or(CtapError::MissingParameter)?;
    if !verify_param(
        protocol,
        &keys.auth_key,
        &[new_pin_enc, pin_hash_enc],
        param,
    ) {
        return Err(CtapError::PinAuthInvalid);
    }
    if !verify_pin_hash_enc(&auth.state.pin_hash, &keys.enc_key, pin_hash_enc)? {
        return Err(pin_failure(auth));
    }
    // Knowing the current PIN ends a streak of mismatches.
    auth.pin_fail_streak = 0;
    let (mut padded, pin_len, codepoints) =
        decrypt_new_pin(&keys.enc_key, new_pin_enc, auth.state.min_pin_length)?;
    let new_hash = pin_hash(&padded[..pin_len]);
    crypto::zeroize(&mut padded);

    auth.commit_state_changes(&mut |s| {
        s.pin_hash = new_hash;
        s.pin_retries = MAX_PIN_RETRIES;
        s.pin_len_codepoints = codepoints;
        s.force_pin_change = false;
    })?;
    // Changing the PIN invalidates existing PIN tokens.
    auth.clear_pin_token();
    empty_map(out)
}

/// Shared PIN proof for the two token subcommands: derives the session keys,
/// verifies `pinUvAuthParam` over `pinHashEnc` when the platform sent one,
/// checks the PIN hash and resets the retry counter on success.
fn verify_pin_for_token<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    protocol: Option<u64>,
    peer: Option<([u8; 32], [u8; 32])>,
    pin_param: Option<&[u8]>,
    pin_hash_enc: Option<&[u8]>,
) -> CtapResult<(u8, SessionKeys)> {
    if !auth.state.pin_set {
        return Err(CtapError::PinNotSet);
    }
    pin_proof_gate(auth)?;
    let (protocol, keys) = session_keys(auth, protocol, peer, true)?;
    let pin_hash_enc = pin_hash_enc.ok_or(CtapError::MissingParameter)?;
    // CTAP 2.1 sends no pinUvAuthParam with these subcommands; a parameter is
    // verified when present and costs no retry when it is wrong.
    if let Some(param) = pin_param
        && !verify_param(protocol, &keys.auth_key, &[pin_hash_enc], param)
    {
        return Err(CtapError::PinAuthInvalid);
    }
    if !verify_pin_hash_enc(&auth.state.pin_hash, &keys.enc_key, pin_hash_enc)? {
        return Err(pin_failure(auth));
    }
    pin_success(auth)?;
    if auth.state.force_pin_change {
        return Err(CtapError::PinPolicyViolation);
    }
    Ok((protocol, keys))
}

fn encrypt_token(keys: &SessionKeys, token: [u8; 32], out: &mut [u8]) -> CtapResult<usize> {
    let mut token_enc = token;
    crypto::aes256_cbc_encrypt_zero_iv(&keys.enc_key, &mut token_enc)
        .map_err(|_| CtapError::Processing)?;
    let mut w = cbor::Writer::new(out);
    w.map(1).cbor()?;
    w.uint(2).cbor()?;
    w.bytes(&token_enc).cbor()?;
    Ok(w.len())
}

fn get_pin_token<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    protocol: Option<u64>,
    peer: Option<([u8; 32], [u8; 32])>,
    pin_param: Option<&[u8]>,
    pin_hash_enc: Option<&[u8]>,
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<usize> {
    let (protocol, keys) = verify_pin_for_token(auth, protocol, peer, pin_param, pin_hash_enc)?;
    let token = auth.issue_pin_token(perm::LEGACY_DEFAULT, None, now_ms, protocol);
    encrypt_token(&keys, token, out)
}

/// 0x09 getPinUvAuthTokenUsingPinWithPermissions (CTAP 2.1 §6.5.5.7.2).
#[allow(clippy::too_many_arguments)]
fn get_pin_token_with_permissions<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    protocol: Option<u64>,
    peer: Option<([u8; 32], [u8; 32])>,
    pin_param: Option<&[u8]>,
    pin_hash_enc: Option<&[u8]>,
    permissions: Option<u64>,
    rp_id: Option<&str>,
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<usize> {
    let raw_permissions = permissions.ok_or(CtapError::MissingParameter)?;
    let permissions = (raw_permissions & u64::from(perm::DEFINED)) as u32;
    if permissions == 0 {
        return Err(CtapError::InvalidParameter);
    }
    // Reject any permission bit this authenticator does not implement
    // (including bio enrollment / credential management) instead of silently
    // dropping it from the issued token.
    if permissions & !perm::SUPPORTED != 0 {
        return Err(CtapError::UnauthorizedPermission);
    }
    let rp_id_hash = match rp_id {
        Some(id) => Some(crypto::sha256(id.as_bytes())),
        None if permissions & (perm::MC | perm::GA) != 0 => {
            return Err(CtapError::MissingParameter);
        }
        None => None,
    };
    let (protocol, keys) = verify_pin_for_token(auth, protocol, peer, pin_param, pin_hash_enc)?;
    let token = auth.issue_pin_token(permissions, rp_id_hash, now_ms, protocol);
    encrypt_token(&keys, token, out)
}
