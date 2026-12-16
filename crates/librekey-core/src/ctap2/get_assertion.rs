//! authenticatorGetAssertion (0x02) and authenticatorGetNextAssertion (0x08).

use super::make_credential::verify_pin_uv_auth;
use super::*;
use crate::authenticator::{
    AssertionSet, Authenticator, Operation, Origin, Outcome, Pending, PinStage, UP_TIMEOUT_MS,
    UvResume,
};
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{MAX_CREDENTIALS, State, StoredCredential};
use crate::storage::Storage;

const MAX_ALLOW_LIST: usize = 16;

#[derive(Clone)]
pub(crate) struct PendingGetAssertion {
    pub set: AssertionSet,
}

#[derive(Clone, Copy)]
struct AllowId {
    len: u8,
    bytes: [u8; 32],
}

pub(crate) fn start<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    origin: Origin,
    data: &[u8],
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<Outcome> {
    let mut it = MapIter::new(Reader::new(data))?;

    let mut rp_id_hash: Option<[u8; 32]> = None;
    let mut rp_id_len = 0u8;
    let mut rp_id_display = [0u8; 64];
    let mut client_data_hash: Option<[u8; 32]> = None;
    let mut allow: [AllowId; MAX_ALLOW_LIST] =
        [AllowId { len: 0, bytes: [0; 32] }; MAX_ALLOW_LIST];
    let mut allow_count = 0usize;
    let mut allow_overflow = false;
    let mut allow_list_present = false;
    let mut uv_req = false;
    let mut up_req = true;
    let mut pin_param: Option<&[u8]> = None;
    let mut pin_protocol: Option<u64> = None;

    while let Some(key) = it.next_key()? {
        match key {
            Key::Int(1) => {
                let s = it.r.read_text().cbor()?;
                if s.len() > 256 {
                    return Err(CtapError::InvalidParameter);
                }
                rp_id_len = copy_text_truncated(s, &mut rp_id_display) as u8;
                rp_id_hash = Some(crypto::sha256(s.as_bytes()));
            }
            Key::Int(2) => {
                let b = it.r.read_bytes().cbor()?;
                if b.len() != 32 {
                    return Err(CtapError::InvalidParameter);
                }
                let mut h = [0u8; 32];
                h.copy_from_slice(b);
                client_data_hash = Some(h);
            }
            Key::Int(3) => {
                allow_list_present = true;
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
                    let mut sub = MapIter::new(it.r)?;
                    let mut id: Option<&[u8]> = None;
                    while let Some(k) = sub.next_key()? {
                        match k {
                            Key::Text("id") => id = Some(sub.r.read_bytes().cbor()?),
                            _ => sub.skip_value()?,
                        }
                    }
                    it.r = sub.finish()?;
                    let id = id.ok_or(CtapError::MissingParameter)?;
                    if id.is_empty() || id.len() > 32 {
                        return Err(CtapError::InvalidParameter);
                    }
                    if allow_count < MAX_ALLOW_LIST {
                        let mut e = AllowId { len: id.len() as u8, bytes: [0; 32] };
                        e.bytes[..id.len()].copy_from_slice(id);
                        allow[allow_count] = e;
                        allow_count += 1;
                    } else {
                        allow_overflow = true;
                    }
                    n = n.saturating_sub(1);
                }
            }
            Key::Int(4) => {
                // extensions: none supported in M1; skip map contents.
                it.skip_value()?;
            }
            Key::Int(5) => {
                let mut sub = MapIter::new(it.r)?;
                while let Some(k) = sub.next_key()? {
                    match k {
                        Key::Text("uv") => uv_req = sub.r.read_bool().cbor()?,
                        Key::Text("up") => up_req = sub.r.read_bool().cbor()?,
                        _ => sub.skip_value()?,
                    }
                }
                it.r = sub.finish()?;
            }
            Key::Int(6) => pin_param = Some(it.r.read_bytes().cbor()?),
            Key::Int(7) => pin_protocol = Some(it.r.read_uint().cbor()?),
            _ => it.skip_value()?,
        }
    }
    let done = it.finish()?;
    done.finish().cbor()?;

    let rp_id_hash = rp_id_hash.ok_or(CtapError::MissingParameter)?;
    let client_data_hash = client_data_hash.ok_or(CtapError::MissingParameter)?;
    if allow_overflow {
        return Err(CtapError::LimitExceeded);
    }

    let mut local_uv = false;
    let uv = match pin_param {
        Some(param) => {
            let proto = pin_protocol.ok_or(CtapError::MissingParameter)?;
            if proto != 1 && proto != 2 {
                return Err(CtapError::InvalidParameter);
            }
            if !auth.state.pin_set {
                return Err(CtapError::PinNotSet);
            }
            let token = auth.pin_token.ok_or(CtapError::PinAuthInvalid)?;
            if !verify_pin_uv_auth(proto as u8, &token, &client_data_hash, param) {
                return Err(CtapError::PinAuthInvalid);
            }
            true
        }
        None if uv_req => {
            if auth.state.uv_internal() {
                if auth.state.pin_retries == 0 {
                    return Err(CtapError::PinBlocked);
                }
                local_uv = true;
                true
            } else {
                if !auth.state.pin_set {
                    return Err(CtapError::PinNotSet);
                }
                return Err(CtapError::PinRequired);
            }
        }
        None => false,
    };

    // Build the candidate list.
    let mut order = [0u8; MAX_CREDENTIALS];
    let mut count = 0usize;
    if allow_list_present {
        for e in &allow[..allow_count] {
            if let Some(idx) = auth.state.find_by_cred_id(&e.bytes[..e.len as usize]) {
                if auth.state.creds[idx].rp_id_hash == rp_id_hash
                    && !order[..count].contains(&(idx as u8))
                {
                    order[count] = idx as u8;
                    count += 1;
                }
            }
        }
    } else {
        // Discoverable credentials, newest first.
        for idx in 0..auth.state.cred_count {
            let c = &auth.state.creds[idx];
            if c.is_resident() && c.rp_id_hash == rp_id_hash {
                order[count] = idx as u8;
                count += 1;
            }
        }
        // insertion sort by seq descending
        for i in 1..count {
            let mut j = i;
            while j > 0
                && auth.state.creds[order[j - 1] as usize].seq
                    < auth.state.creds[order[j] as usize].seq
            {
                order.swap(j - 1, j);
                j -= 1;
            }
        }
    }

    // Enforce credProtect levels.
    let mut filtered = [0u8; MAX_CREDENTIALS];
    let mut fcount = 0usize;
    let mut blocked_by_uv = false;
    for &idx in &order[..count] {
        let c = &auth.state.creds[idx as usize];
        match c.cred_protect() {
            2 if !allow_list_present => continue,
            3 if !uv => {
                blocked_by_uv = true;
                continue;
            }
            _ => {}
        }
        filtered[fcount] = idx;
        fcount += 1;
    }
    if fcount == 0 {
        if blocked_by_uv {
            return Err(CtapError::PinRequired);
        }
        return Err(CtapError::NoCredentials);
    }

    let set = AssertionSet {
        rp_id_hash,
        rp_id_len,
        rp_id: rp_id_display,
        client_data_hash,
        uv,
        up: up_req,
        indices: filtered,
        count: fcount as u8,
        next: 0,
    };

    if local_uv {
        let stage = if auth.state.pin_set { PinStage::Verify } else { PinStage::SetFirst };
        auth.enter_uv(origin, now_ms, stage, UvResume::GetAssertion { set, up_req });
        Ok(Outcome::Pending)
    } else if up_req {
        let mut rp_buf = [0u8; 64];
        let rp_len = rp_id_len as usize;
        rp_buf[..rp_len].copy_from_slice(&rp_id_display[..rp_len]);
        let rp = core::str::from_utf8(&rp_buf[..rp_len]).ok();
        auth.enter_touch(
            Pending::GetAssertion {
                origin,
                deadline_ms: now_ms + UP_TIMEOUT_MS,
                last_keepalive_ms: now_ms,
                inner: PendingGetAssertion { set },
            },
            Operation::GetAssertion,
            rp,
            None,
            origin.transport,
        );
        Ok(Outcome::Pending)
    } else {
        // Silent assertion (up=false): answer immediately without UP.
        let mut set = set;
        let n = build_next(auth, &mut set, out)?;
        auth.last_assertion = Some(set);
        Ok(Outcome::Done(n))
    }
}

/// Finalize a pending getAssertion after UP: emits the first assertion and
/// remembers the rest for authenticatorGetNextAssertion.
pub(crate) fn finish_first<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    mut pg: PendingGetAssertion,
    out: &mut [u8],
) -> CtapResult<usize> {
    let n = build_next(auth, &mut pg.set, out)?;
    auth.last_assertion = Some(pg.set);
    Ok(n)
}

/// authenticatorGetNextAssertion (0x08)
pub(crate) fn next_assertion<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    data: &[u8],
    out: &mut [u8],
) -> CtapResult<usize> {
    if !data.is_empty() {
        let it = MapIter::new(Reader::new(data))?;
        it.finish()?;
    }
    let mut set = auth.last_assertion.take().ok_or(CtapError::NotAllowed)?;
    if set.next >= set.count {
        // Nothing left; getNextAssertion is no longer valid.
        return Err(CtapError::NotAllowed);
    }
    let r = build_next(auth, &mut set, out);
    auth.last_assertion = Some(set);
    r
}

fn build_next<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    set: &mut AssertionSet,
    out: &mut [u8],
) -> CtapResult<usize> {
    if set.next >= set.count {
        return Err(CtapError::NotAllowed);
    }
    let idx = set.indices[set.next as usize] as usize;
    if idx >= auth.state.cred_count {
        return Err(CtapError::Processing);
    }
    let fresh = set.next == 0;
    let cred: StoredCredential = auth.state.creds[idx];

    // Increment and persist the signature counter (0 would mean "not supported").
    let old_count = auth.state.creds[idx].sign_count;
    let new_count = match old_count.wrapping_add(1) {
        0 => 1,
        v => v,
    };
    auth.state.creds[idx].sign_count = new_count;
    if let Err(e) = auth.state.commit(&mut auth.storage) {
        auth.state.creds[idx].sign_count = old_count;
        return Err(e.as_ctap());
    }

    let mut auth_data = [0u8; 37];
    auth_data[..32].copy_from_slice(&set.rp_id_hash);
    let mut flags = 0u8;
    if set.up {
        flags |= 0x01; // UP
    }
    if set.uv {
        flags |= 0x04; // UV
    }
    auth_data[32] = flags;
    auth_data[33..37].copy_from_slice(&new_count.to_be_bytes());

    let mut msg = [0u8; 69];
    msg[..37].copy_from_slice(&auth_data);
    msg[37..].copy_from_slice(&set.client_data_hash);

    let mut sig = [0u8; crypto::DER_SIG_MAX_LEN];
    let sig_len = crypto::sign_der(&cred.private_key, &msg, &mut sig).map_err(|_| CtapError::Processing)?;

    let include_user = cred.is_resident();
    let include_num = fresh && set.count > 1;
    let user_entries = 1
        + usize::from(cred.user_name_len > 0)
        + usize::from(cred.user_display_len > 0);
    let mut entries = 3;
    if include_user {
        entries += 1;
    }
    if include_num {
        entries += 1;
    }

    let mut w = crate::cbor::Writer::new(out);
    w.map(entries).cbor()?;

    // 1: credential descriptor (canonical key order: "id", "type")
    w.uint(1).cbor()?;
    w.map(2).cbor()?;
    w.text("id").cbor()?;
    w.bytes(&cred.cred_id).cbor()?;
    w.text("type").cbor()?;
    w.text("public-key").cbor()?;

    // 2: authenticator data
    w.uint(2).cbor()?;
    w.bytes(&auth_data).cbor()?;

    // 3: signature (ASN.1 DER)
    w.uint(3).cbor()?;
    w.bytes(&sig[..sig_len]).cbor()?;

    // 4: user handle (discoverable credentials only)
    if include_user {
        let _ = user_entries;
        let u_entries = 1
            + usize::from(cred.user_name_len > 0)
            + usize::from(cred.user_display_len > 0);
        w.uint(4).cbor()?;
        w.map(u_entries).cbor()?;
        w.text("id").cbor()?;
        w.bytes(cred.user_id()).cbor()?;
        if cred.user_name_len > 0 {
            w.text("name").cbor()?;
            w.text(core::str::from_utf8(cred.user_name()).map_err(|_| CtapError::Processing)?)
                .cbor()?;
        }
        if cred.user_display_len > 0 {
            w.text("displayName").cbor()?;
            w.text(
                core::str::from_utf8(cred.user_display()).map_err(|_| CtapError::Processing)?,
            )
            .cbor()?;
        }
    }

    // 5: numberOfCredentials (only on the first response when several match)
    if include_num {
        w.uint(5).cbor()?;
        w.uint(set.count as u64).cbor()?;
    }

    set.next += 1;
    Ok(w.len())
}

/// Used by tests: count discoverable credentials for an RP hash.
#[allow(dead_code)]
pub(crate) fn count_for_rp(state: &State, rp_id_hash: &[u8; 32]) -> usize {
    state.creds[..state.cred_count]
        .iter()
        .filter(|c| c.is_resident() && &c.rp_id_hash == rp_id_hash)
        .count()
}