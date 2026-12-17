//! authenticatorLargeBlobs (0x0C) — CTAP 2.1 §6.10.
//!
//! The serialized large-blob array lives in [`crate::state::State`]; a multi
//! fragment `set` is staged in a volatile buffer and committed (state
//! snapshot) once the trailing 16-byte SHA-256 prefix verifies.
//!
//! Request keys: 1 get(offset) | 2 set(fragment), 3 offset, 4 length,
//! 5 pinUvAuthParam, 6 pinUvAuthProtocol.

use super::*;
use crate::authenticator::{
    ASSERTION_SEQUENCE_TIMEOUT_MS, Authenticator, MAX_FRAGMENT_LENGTH, Origin, perm,
};
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{LARGE_BLOB_MAX_LEN, LARGE_BLOB_MIN_LEN};
use crate::storage::Storage;

/// Prefix for the pinUvAuthParam message: 32 × 0xff || cmd || 0x00.
fn auth_prefix(cmd: u8, out: &mut [u8; 34]) {
    for b in &mut out[..32] {
        *b = 0xff;
    }
    out[32] = cmd;
    out[33] = 0x00;
}

#[inline(never)]
pub(crate) fn handle<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    origin: Origin,
    data: &[u8],
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<usize> {
    let mut it = MapIter::new(Reader::new(data))?;
    let mut get: Option<u64> = None;
    let mut set: Option<&[u8]> = None;
    let mut offset: Option<u64> = None;
    let mut length: Option<u64> = None;
    let mut pin_param: Option<&[u8]> = None;
    let mut pin_protocol: Option<u64> = None;

    while let Some(key) = it.next_key()? {
        match key {
            Key::Int(1) => get = Some(it.r.read_uint().cbor()?),
            Key::Int(2) => set = Some(it.r.read_bytes().cbor()?),
            Key::Int(3) => offset = Some(it.r.read_uint().cbor()?),
            Key::Int(4) => length = Some(it.r.read_uint().cbor()?),
            Key::Int(5) => pin_param = Some(it.r.read_bytes().cbor()?),
            Key::Int(6) => pin_protocol = Some(it.r.read_uint().cbor()?),
            _ => it.skip_value()?,
        }
    }
    let done = it.finish()?;
    done.finish().cbor()?;

    if get.is_some() == set.is_some() {
        return Err(CtapError::InvalidParameter);
    }
    let uv_protected = auth.state.pin_set || auth.state.always_uv;

    if let Some(offset) = get {
        let length = length.ok_or(CtapError::MissingParameter)?;
        if length == 0 || length > MAX_FRAGMENT_LENGTH as u64 {
            return Err(CtapError::InvalidParameter);
        }
        if uv_protected {
            let proto = pin_protocol.ok_or(CtapError::MissingParameter)?;
            let param = pin_param.ok_or(CtapError::PinRequired)?;
            if proto != 1 && proto != 2 {
                return Err(CtapError::InvalidParameter);
            }
            let mut prefix = [0u8; 34];
            auth_prefix(CMD_LARGE_BLOBS, &mut prefix);
            let mut msg = [0u8; 42];
            msg[..34].copy_from_slice(&prefix);
            msg[34..38].copy_from_slice(&(offset as u32).to_le_bytes());
            msg[38..42].copy_from_slice(&(length as u32).to_le_bytes());
            auth.verify_pin_uv_auth(proto as u8, &msg, param, perm::LBW, None, now_ms)?;
        }
        let start = offset as usize;
        let blob_len = auth.large_blob.len();
        if start >= blob_len {
            return Err(CtapError::InvalidParameter);
        }
        let end = core::cmp::min(blob_len, start + length as usize);
        let mut w = cbor::Writer::new(out);
        w.map(1).cbor()?;
        w.uint(1).cbor()?;
        w.bytes(&auth.large_blob.as_bytes()[start..end]).cbor()?;
        return Ok(w.len());
    }

    // set
    let set = set.ok_or(CtapError::InvalidParameter)?;
    let offset = offset.ok_or(CtapError::MissingParameter)?;
    let length = length.ok_or(CtapError::MissingParameter)?;
    if set.is_empty() || set.len() > MAX_FRAGMENT_LENGTH {
        return Err(CtapError::InvalidParameter);
    }
    if length < LARGE_BLOB_MIN_LEN as u64 || length > LARGE_BLOB_MAX_LEN as u64 {
        return Err(if length > LARGE_BLOB_MAX_LEN as u64 {
            CtapError::LargeBlobStorageFull
        } else {
            CtapError::InvalidParameter
        });
    }
    if offset > length || offset + set.len() as u64 > length {
        return Err(CtapError::InvalidParameter);
    }
    if uv_protected {
        let proto = pin_protocol.ok_or(CtapError::MissingParameter)?;
        let param = pin_param.ok_or(CtapError::PinRequired)?;
        if proto != 1 && proto != 2 {
            return Err(CtapError::InvalidParameter);
        }
        let mut prefix = [0u8; 34];
        auth_prefix(CMD_LARGE_BLOBS, &mut prefix);
        let digest = crypto::sha256(set);
        let mut msg = [0u8; 42];
        msg[..34].copy_from_slice(&prefix);
        msg[34..38].copy_from_slice(&(offset as u32).to_le_bytes());
        msg[38..42].copy_from_slice(&(length as u32).to_le_bytes());
        auth.verify_pin_uv_auth_parts(
            proto as u8,
            &[&msg, &digest],
            param,
            perm::LBW,
            None,
            now_ms,
        )?;
    }

    if offset == 0 {
        auth.large_blob_next_offset = 0;
        auth.large_blob_expected_len = length as u16;
        auth.large_blob_origin = origin;
        auth.large_blob_deadline_ms = now_ms + ASSERTION_SEQUENCE_TIMEOUT_MS;
    } else {
        if auth.large_blob_expected_len == 0 {
            return Err(CtapError::InvalidParameter);
        }
        // A staged set belongs to the transport/channel that started it and
        // expires if the host goes away mid-transfer.
        if auth.large_blob_origin != origin || now_ms >= auth.large_blob_deadline_ms {
            return Err(CtapError::InvalidParameter);
        }
        if offset != auth.large_blob_next_offset as u64 {
            return Err(CtapError::InvalidSeq);
        }
        if length != auth.large_blob_expected_len as u64 {
            return Err(CtapError::InvalidParameter);
        }
        auth.large_blob_deadline_ms = now_ms + ASSERTION_SEQUENCE_TIMEOUT_MS;
    }
    let start = offset as usize;
    let end = start + set.len();
    auth.large_blob_pending[start..end].copy_from_slice(set);
    auth.large_blob_next_offset = end as u16;

    if end == length as usize {
        let total = length as usize;
        let body = total - 16;
        let computed = crypto::sha256(&auth.large_blob_pending[..body]);
        let ok = crypto::ct_eq(&computed[..16], &auth.large_blob_pending[body..total]);
        auth.large_blob_next_offset = 0;
        auth.large_blob_expected_len = 0;
        auth.large_blob_origin = Origin::Local;
        auth.large_blob_deadline_ms = 0;
        if !ok {
            return Err(CtapError::IntegrityFailure);
        }
        auth.large_blob
            .set(&auth.large_blob_pending[..total])
            .map_err(|_| CtapError::IntegrityFailure)?;
        auth.large_blob_dirty = true;
        // On failure commit_state_changes reloads the committed snapshot and
        // large-blob array, restoring the previous array.
        auth.commit_state_changes(&mut |_| {})?;
    }
    let mut w = cbor::Writer::new(out);
    w.map(0).cbor()?;
    Ok(w.len())
}
