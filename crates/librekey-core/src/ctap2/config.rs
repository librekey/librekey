//! authenticatorConfig (0x0D) — CTAP 2.1 §6.11.
//!
//! Subcommands:
//! * 0x01 enableEnterpriseAttestation — not supported (no enterprise attestation)
//! * 0x02 toggleAlwaysUv
//! * 0x03 setMinPINLength
//!
//! Request keys: 1 subCommand(uint), 2 subCommandParams(map), 3 pinUvAuthProtocol,
//! 4 pinUvAuthParam.

use super::*;
use crate::authenticator::{Authenticator, perm};
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{MAX_MIN_PIN_LENGTH_RP_IDS, MAX_PIN_LENGTH, INITIAL_MIN_PIN_LENGTH};
use crate::storage::Storage;

const SUB_ENABLE_ENTERPRISE_ATTESTATION: u64 = 0x01;
const SUB_TOGGLE_ALWAYS_UV: u64 = 0x02;
const SUB_SET_MIN_PIN_LENGTH: u64 = 0x03;

pub(crate) fn handle<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    data: &[u8],
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<usize> {
    let mut it = MapIter::new(Reader::new(data))?;
    let mut sub: Option<u64> = None;
    let mut params_raw: Option<&[u8]> = None;
    let mut pin_param: Option<&[u8]> = None;
    let mut pin_protocol: Option<u64> = None;

    while let Some(key) = it.next_key()? {
        match key {
            Key::Int(1) => sub = Some(it.r.read_uint().cbor()?),
            Key::Int(2) => {
                // Keep the exact CBOR bytes: they are part of the signed message.
                let start = it.r.offset();
                it.r.skip().cbor()?;
                let end = it.r.offset();
                params_raw = Some(&data[start..end]);
            }
            Key::Int(3) => pin_protocol = Some(it.r.read_uint().cbor()?),
            Key::Int(4) => pin_param = Some(it.r.read_bytes().cbor()?),
            _ => it.skip_value()?,
        }
    }
    let done = it.finish()?;
    done.finish().cbor()?;

    let sub = sub.ok_or(CtapError::MissingParameter)?;
    if sub > 0xff {
        return Err(CtapError::InvalidParameter);
    }

    // Every authenticatorConfig subcommand requires an `acfg`-permission
    // pinUvAuthToken. Without a configured PIN no such token can exist, so
    // refuse instead of letting an unauthenticated caller flip alwaysUv or
    // rewrite the minPINLength policy.
    if !auth.state.pin_set {
        return Err(CtapError::PinNotSet);
    }
    let protocol = pin_protocol.ok_or(CtapError::MissingParameter)?;
    if protocol != 1 && protocol != 2 {
        return Err(CtapError::InvalidParameter);
    }
    let param = pin_param.ok_or(CtapError::PinRequired)?;
    let mut prefix = [0u8; 34];
    for b in &mut prefix[..32] {
        *b = 0xff;
    }
    prefix[32] = CMD_CONFIG;
    prefix[33] = sub as u8;
    let params = params_raw.unwrap_or(&[]);
    auth.verify_pin_uv_auth_parts(
        protocol as u8,
        &[&prefix, params],
        param,
        perm::ACFG,
        None,
        now_ms,
    )?;

    match sub {
        SUB_TOGGLE_ALWAYS_UV => {
            let old = auth.state.always_uv;
            auth.state.always_uv = !old;
            if let Err(e) = auth.state.commit(&mut auth.storage) {
                auth.state.always_uv = old;
                return Err(e.as_ctap());
            }
            // Turning alwaysUv on invalidates tokens that lack UV? The token
            // stays valid for its remaining permissions/time (spec keeps it).
        }
        SUB_SET_MIN_PIN_LENGTH => {
            set_min_pin_length(auth, params_raw.unwrap_or(&[]))?;
        }
        SUB_ENABLE_ENTERPRISE_ATTESTATION => {
            // Enterprise attestation is not offered (ep option absent).
            return Err(CtapError::InvalidParameter);
        }
        _ => return Err(CtapError::InvalidSubcommand),
    }

    let mut w = cbor::Writer::new(out);
    w.map(0).cbor()?;
    Ok(w.len())
}

fn set_min_pin_length<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    params_raw: &[u8],
) -> CtapResult<()> {
    let mut new_min: Option<u64> = None;
    let mut force_change = false;
    let mut rp_ids_present = false;
    let mut rp_hashes = [[0u8; 32]; MAX_MIN_PIN_LENGTH_RP_IDS];
    let mut rp_count = 0usize;

    if !params_raw.is_empty() {
        let mut it = MapIter::new(Reader::new(params_raw))?;
        while let Some(k) = it.next_key()? {
            match k {
                Key::Int(1) => new_min = Some(it.r.read_uint().cbor()?),
                Key::Int(2) => {
                    rp_ids_present = true;
                    let len = it.r.read_array_len().cbor()?;
                    let mut n = match len {
                        Len::Def(n) => n,
                        Len::Indef => usize::MAX,
                    };
                    loop {
                        if n == 0 {
                            break;
                        }
                        if len == Len::Indef && it.r.is_break() {
                            it.r.read_break().cbor()?;
                            break;
                        }
                        let s = it.r.read_text().cbor()?;
                        if rp_count >= MAX_MIN_PIN_LENGTH_RP_IDS {
                            return Err(CtapError::KeyStoreFull);
                        }
                        rp_hashes[rp_count] = crypto::sha256(s.as_bytes());
                        rp_count += 1;
                        n = n.saturating_sub(1);
                    }
                }
                Key::Int(3) => force_change = it.r.read_bool().cbor()?,
                _ => it.skip_value()?,
            }
        }
        it.finish()?.finish().cbor()?;
    }

    let cur = auth.state.min_pin_length;
    let new_min = new_min.unwrap_or(cur as u64);
    if new_min < INITIAL_MIN_PIN_LENGTH as u64 || new_min > MAX_PIN_LENGTH as u64 {
        return Err(CtapError::PinPolicyViolation);
    }
    if new_min < cur as u64 {
        return Err(CtapError::PinPolicyViolation);
    }
    if force_change && !auth.state.pin_set {
        return Err(CtapError::PinNotSet);
    }

    let mut new_force = auth.state.force_pin_change || force_change;
    if new_min > cur as u64 && auth.state.pin_set && new_min > auth.state.pin_len_codepoints as u64
    {
        new_force = true;
    }

    let old_min = auth.state.min_pin_length;
    let old_force = auth.state.force_pin_change;
    let old_rp_count = auth.state.min_pin_length_rp_count;
    let old_rp_hashes = auth.state.min_pin_length_rp_hashes;
    auth.state.min_pin_length = new_min as u8;
    auth.state.force_pin_change = new_force;
    // rpIds is optional: when omitted the existing whitelist must be kept.
    if rp_ids_present {
        auth.state.min_pin_length_rp_count = rp_count as u8;
        auth.state.min_pin_length_rp_hashes = rp_hashes;
    }
    if let Err(e) = auth.state.commit(&mut auth.storage) {
        auth.state.min_pin_length = old_min;
        auth.state.force_pin_change = old_force;
        auth.state.min_pin_length_rp_count = old_rp_count;
        auth.state.min_pin_length_rp_hashes = old_rp_hashes;
        return Err(e.as_ctap());
    }
    Ok(())
}