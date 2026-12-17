//! authenticatorGetAssertion (0x02) and authenticatorGetNextAssertion (0x08).

use super::*;
use crate::authenticator::{
    ASSERTION_SEQUENCE_TIMEOUT_MS, AssertionSet, Authenticator, Operation, Origin, Outcome,
    Pending, PinStage, STATELESS_MARKER, UP_TIMEOUT_MS, UvResume, perm,
};
use crate::cred_id;
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{
    CRED_PROTECT_MASK, CRED_PROTECT_SHIFT, MAX_CRED_BLOB_LEN, MAX_CRED_ID_LEN, MAX_CREDENTIALS,
    StoredCredential,
};
use crate::storage::Storage;

const MAX_ALLOW_LIST: usize = super::MAX_CREDENTIAL_COUNT_IN_LIST as usize;

/// hmac-secret extension input (CTAP 2.1 §12.5).
#[derive(Clone, Copy)]
pub(crate) struct HmacSecretReq {
    pub peer: ([u8; 32], [u8; 32]),
    pub salt_enc: [u8; 64],
    pub salt_len: u8,
    pub salt_auth: [u8; 32],
    pub salt_auth_len: u8,
    pub protocol: u8,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct AssertionExtensions {
    pub hmac_secret: Option<HmacSecretReq>,
    pub cred_blob: bool,
    pub large_blob_key: bool,
    /// A pinUvAuthToken authenticated the assertion request.
    pub token_used: bool,
}

#[derive(Clone)]
pub(crate) struct PendingGetAssertion {
    pub set: AssertionSet,
}

/// Location of a credential ID inside the request payload.
#[derive(Clone, Copy)]
struct AllowId {
    offset: u16,
    len: u16,
}

/// Decoded non-discoverable credential from a wrapped credential ID.
#[derive(Clone, Copy)]
pub(crate) struct StatelessCredential {
    pub cred_id_len: u8,
    pub cred_id: [u8; MAX_CRED_ID_LEN],
    pub rp_id_hash: [u8; 32],
    pub private_key: [u8; 32],
    pub flags: u8,
    pub cred_blob_len: u8,
    pub cred_blob: [u8; MAX_CRED_BLOB_LEN],
}

fn cred_protect_from_flags(flags: u8) -> u8 {
    let v = (flags & CRED_PROTECT_MASK) >> CRED_PROTECT_SHIFT;
    if v == 0 { 1 } else { v }
}

#[inline(never)]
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
    let mut allow: [AllowId; MAX_ALLOW_LIST] = [AllowId { offset: 0, len: 0 }; MAX_ALLOW_LIST];
    let mut allow_count = 0usize;
    let mut allow_overflow = false;
    let mut allow_list_present = false;
    let mut uv_req = false;
    let mut up_req = true;
    let mut pin_param: Option<&[u8]> = None;
    let mut pin_protocol: Option<u64> = None;
    let mut ext = AssertionExtensions::default();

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
                    if id.is_empty() || id.len() > MAX_CRED_ID_LEN {
                        return Err(CtapError::InvalidParameter);
                    }
                    if allow_count < MAX_ALLOW_LIST {
                        let offset = id.as_ptr() as usize - data.as_ptr() as usize;
                        allow[allow_count] = AllowId {
                            offset: offset as u16,
                            len: id.len() as u16,
                        };
                        allow_count += 1;
                    } else {
                        allow_overflow = true;
                    }
                    n = n.saturating_sub(1);
                }
            }
            Key::Int(4) => {
                // extensions: hmac-secret, credBlob, largeBlobKey
                let mut sub = MapIter::new(it.r)?;
                while let Some(k) = sub.next_key()? {
                    match k {
                        Key::Text("hmac-secret") => {
                            let mut h = HmacSecretReq {
                                peer: ([0; 32], [0; 32]),
                                salt_enc: [0; 64],
                                salt_len: 0,
                                salt_auth: [0; 32],
                                salt_auth_len: 0,
                                protocol: 1,
                            };
                            let mut peer: Option<([u8; 32], [u8; 32])> = None;
                            let mut pair = MapIter::new(sub.r)?;
                            while let Some(pk) = pair.next_key()? {
                                match pk {
                                    Key::Int(1) => {
                                        peer = Some(parse_cose_p256_public(&mut pair.r)?)
                                    }
                                    Key::Int(2) => {
                                        let b = pair.r.read_bytes().cbor()?;
                                        if b.len() != 32 && b.len() != 64 {
                                            return Err(CtapError::InvalidParameter);
                                        }
                                        h.salt_len = b.len() as u8;
                                        h.salt_enc[..b.len()].copy_from_slice(b);
                                    }
                                    Key::Int(3) => {
                                        let b = pair.r.read_bytes().cbor()?;
                                        if b.len() != 16 && b.len() != 32 {
                                            return Err(CtapError::InvalidParameter);
                                        }
                                        h.salt_auth_len = b.len() as u8;
                                        h.salt_auth[..b.len()].copy_from_slice(b);
                                    }
                                    Key::Int(4) => {
                                        let p = pair.r.read_uint().cbor()?;
                                        if p != 1 && p != 2 {
                                            return Err(CtapError::InvalidParameter);
                                        }
                                        h.protocol = p as u8;
                                    }
                                    _ => pair.skip_value()?,
                                }
                            }
                            sub.r = pair.finish()?;
                            h.peer = peer.ok_or(CtapError::MissingParameter)?;
                            if h.salt_len == 0 || h.salt_auth_len == 0 {
                                return Err(CtapError::MissingParameter);
                            }
                            ext.hmac_secret = Some(h);
                        }
                        Key::Text("credBlob") => {
                            ext.cred_blob =
                                sub.r.peek_type().map(|t| t.is_simple()).unwrap_or(false)
                                    && sub.r.read_bool().cbor()?;
                        }
                        Key::Text("largeBlobKey") => {
                            ext.large_blob_key =
                                sub.r.peek_type().map(|t| t.is_simple()).unwrap_or(false)
                                    && sub.r.read_bool().cbor()?;
                        }
                        _ => sub.skip_value()?,
                    }
                }
                it.r = sub.finish()?;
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
    // Silent assertions (up=false) are only allowed with an allowList; without
    // one any host could obtain assertions for discoverable credentials with
    // no user presence or verification (CTAP 2.1 §6.2).
    if !up_req && !allow_list_present {
        return Err(CtapError::InvalidOption);
    }

    let uv_req = uv_req || auth.state.always_uv;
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
            auth.verify_pin_uv_auth(
                proto as u8,
                &client_data_hash,
                param,
                perm::GA,
                Some(&rp_id_hash),
                now_ms,
            )?;
            ext.token_used = true;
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
    let mut stateless: Option<StatelessCredential> = None;
    if allow_list_present {
        for e in &allow[..allow_count] {
            let id = &data[e.offset as usize..e.offset as usize + e.len as usize];
            if let Some(idx) = auth.state.find_by_cred_id(id) {
                if auth.state.creds[idx].rp_id_hash == rp_id_hash
                    && !order[..count].contains(&(idx as u8))
                {
                    order[count] = idx as u8;
                    count += 1;
                }
            } else if stateless.is_none() && count < MAX_CREDENTIALS {
                // Non-discoverable credentials carry their material in the
                // credential ID; verify the tag and RP hash.
                if let Some(mut wc) = cred_id::unwrap(&auth.state.device_key, id) {
                    let rp_match = wc.rp_id_hash == rp_id_hash;
                    if rp_match {
                        let mut sc = StatelessCredential {
                            cred_id_len: id.len() as u8,
                            cred_id: [0; MAX_CRED_ID_LEN],
                            rp_id_hash: wc.rp_id_hash,
                            private_key: wc.private_key,
                            flags: wc.flags & !crate::state::CRED_FLAG_RK,
                            cred_blob_len: wc.cred_blob_len,
                            cred_blob: [0; MAX_CRED_BLOB_LEN],
                        };
                        sc.cred_id[..id.len()].copy_from_slice(id);
                        sc.cred_blob[..wc.cred_blob_len as usize].copy_from_slice(wc.cred_blob());
                        stateless = Some(sc);
                        order[count] = STATELESS_MARKER;
                        count += 1;
                    }
                    wc.wipe();
                }
            }
        }
    } else {
        // Discoverable credentials, newest first.
        for (idx, c) in auth.state.creds[..auth.state.cred_count].iter().enumerate() {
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
        let protect = if idx == STATELESS_MARKER {
            cred_protect_from_flags(stateless.map(|s| s.flags).unwrap_or(0))
        } else {
            auth.state.creds[idx as usize].cred_protect()
        };
        match protect {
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
        stateless,
        count: fcount as u8,
        next: 0,
        ext,
        origin,
        deadline_ms: now_ms + ASSERTION_SEQUENCE_TIMEOUT_MS,
    };

    if local_uv {
        let stage = if auth.state.pin_set {
            PinStage::Verify
        } else {
            PinStage::SetFirst
        };
        auth.enter_uv(
            origin,
            now_ms,
            stage,
            UvResume::GetAssertion { set, up_req },
        );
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
            origin.transport(),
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
#[inline(never)]
pub(crate) fn finish_first<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    mut pg: PendingGetAssertion,
    out: &mut [u8],
    now_ms: u64,
) -> CtapResult<usize> {
    let n = build_next(auth, &mut pg.set, out)?;
    // A pending assertion may have waited up to UP_TIMEOUT_MS for the user;
    // start (or restart) the sequence clock once the first result is emitted.
    pg.set.deadline_ms = now_ms + ASSERTION_SEQUENCE_TIMEOUT_MS;
    auth.last_assertion = Some(pg.set);
    Ok(n)
}

/// authenticatorGetNextAssertion (0x08)
#[inline(never)]
pub(crate) fn next_assertion<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    origin: Origin,
    now_ms: u64,
    data: &[u8],
    out: &mut [u8],
) -> CtapResult<usize> {
    if !data.is_empty() {
        let it = MapIter::new(Reader::new(data))?;
        it.finish()?;
    }
    let mut set = auth.last_assertion.take().ok_or(CtapError::NotAllowed)?;
    // The assertion sequence belongs to the transport/channel that started
    // it, expires after an idle period, and ends once all results are sent.
    // Any failure drops `set` (its Drop wipes the stateless key material).
    let same_origin = match origin {
        Origin::Host { transport, cid } => set.origin.matches_host(transport, cid),
        Origin::Local => false,
    };
    if !same_origin {
        // Another transport/channel must not consume (or DoS) the sequence:
        // reject the request and keep the set for its real owner.
        auth.last_assertion = Some(set);
        return Err(CtapError::NotAllowed);
    }
    if now_ms >= set.deadline_ms || set.next >= set.count {
        // Expired or exhausted: drop it (Drop wipes stateless key material).
        return Err(CtapError::NotAllowed);
    }
    let r = build_next(auth, &mut set, out)?;
    set.deadline_ms = now_ms + ASSERTION_SEQUENCE_TIMEOUT_MS;
    auth.last_assertion = Some(set);
    Ok(r)
}

fn build_next<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    set: &mut AssertionSet,
    out: &mut [u8],
) -> CtapResult<usize> {
    if set.next >= set.count {
        return Err(CtapError::NotAllowed);
    }
    let slot = set.indices[set.next as usize];
    let is_stateless = slot == STATELESS_MARKER;
    let idx = if is_stateless { 0 } else { slot as usize };
    if !is_stateless && idx >= auth.state.cred_count {
        return Err(CtapError::Processing);
    }
    let fresh = set.next == 0;
    let stateless = if is_stateless {
        Some(set.stateless.ok_or(CtapError::Processing)?)
    } else {
        None
    };
    let mut cred: StoredCredential = if let Some(s) = stateless {
        StoredCredential {
            rp_id_hash: s.rp_id_hash,
            private_key: s.private_key,
            flags: s.flags,
            cred_blob_len: s.cred_blob_len,
            cred_blob: s.cred_blob,
            ..Default::default()
        }
    } else {
        auth.state.creds[idx]
    };
    let mut id_out = [0u8; MAX_CRED_ID_LEN];
    let id_len = if let Some(s) = stateless {
        let n = s.cred_id_len as usize;
        id_out[..n].copy_from_slice(&s.cred_id[..n]);
        n
    } else {
        id_out[..32].copy_from_slice(&cred.cred_id);
        32
    };

    // Extension outputs are only produced for the first assertion.
    let mut hmac_out = [0u8; 64];
    let mut hmac_out_len = 0usize;
    let mut cred_blob_out: Option<&[u8]> = None;
    let mut cred_blob_asked = false;
    if fresh {
        if let Some(req) = set.ext.hmac_secret {
            hmac_out_len = hmac_secret_response(
                auth.key_agreement,
                &cred.private_key,
                set.uv,
                &req,
                &mut hmac_out,
            )?;
        }
        if set.ext.cred_blob {
            cred_blob_asked = true;
            if cred.has_cred_blob() {
                cred_blob_out = Some(cred.cred_blob());
            }
        }
    }

    // Signature counters (CTAP 2.1 §6.2): discoverable and stateless
    // credentials both report the authenticator-global counter. There are no
    // stored non-resident credentials in this design (they are stateless), so
    // every assertion is a hot-field update persisted as a small append.
    let old_global = auth.state.global_sign_count;
    let new_count = match old_global.wrapping_add(1) {
        0 => 1,
        v => v,
    };
    auth.state.global_sign_count = new_count;
    if let Err(e) = auth.persist_hot() {
        auth.state.global_sign_count = old_global;
        return Err(e);
    }
    if fresh && set.ext.token_used && set.up {
        auth.pin_token_after_up();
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
    let sig_len =
        crypto::sign_der(&cred.private_key, &msg, &mut sig).map_err(|_| CtapError::Processing)?;

    let include_user = cred.is_resident();
    let include_num = fresh && set.count > 1;
    let include_lbk = fresh && set.ext.large_blob_key;
    let ext_entries = usize::from(hmac_out_len > 0) + usize::from(cred_blob_asked);
    let mut entries = 3;
    if include_user {
        entries += 1;
    }
    if include_num {
        entries += 1;
    }
    if include_lbk {
        entries += 1;
    }
    if ext_entries > 0 {
        entries += 1;
    }

    let mut w = crate::cbor::Writer::new(out);
    w.map(entries).cbor()?;

    // 1: credential descriptor (canonical key order: "id", "type")
    w.uint(1).cbor()?;
    w.map(2).cbor()?;
    w.text("id").cbor()?;
    w.bytes(&id_out[..id_len]).cbor()?;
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
        let u_entries =
            1 + usize::from(cred.user_name_len > 0) + usize::from(cred.user_display_len > 0);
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
            w.text(core::str::from_utf8(cred.user_display()).map_err(|_| CtapError::Processing)?)
                .cbor()?;
        }
    }

    // 5: numberOfCredentials (only on the first response when several match)
    if include_num {
        w.uint(5).cbor()?;
        w.uint(set.count as u64).cbor()?;
    }

    // 7: largeBlobKey
    if include_lbk {
        w.uint(7).cbor()?;
        w.bytes(&crypto::large_blob_key(&cred.private_key)).cbor()?;
    }

    // 8: unsignedExtensionOutputs
    if ext_entries > 0 {
        w.uint(8).cbor()?;
        w.map(ext_entries).cbor()?;
        if cred_blob_asked {
            w.text("credBlob").cbor()?;
            match cred_blob_out {
                Some(b) => {
                    w.bytes(b).cbor()?;
                }
                None => {
                    w.bool(false).cbor()?;
                }
            }
        }
        if hmac_out_len > 0 {
            w.text("hmac-secret").cbor()?;
            w.bytes(&hmac_out[..hmac_out_len]).cbor()?;
        }
    }

    crypto::zeroize(&mut cred.private_key);
    if let Some(mut s) = stateless {
        crypto::zeroize(&mut s.private_key);
        crypto::zeroize(&mut s.cred_blob);
        crypto::zeroize(&mut s.cred_id);
    }
    set.next += 1;
    Ok(w.len())
}

/// Process an hmac-secret extension input and return the encrypted outputs:
/// for one 32-byte salt HMAC-SHA-256(CredRandom, salt); for two salts the
/// concatenation of two independent HMACs (CTAP 2.1 §12.5).
fn hmac_secret_response(
    key_agreement: Option<[u8; 32]>,
    cred_key: &[u8; 32],
    uv: bool,
    req: &HmacSecretReq,
    out: &mut [u8; 64],
) -> CtapResult<usize> {
    let priv_key = key_agreement.ok_or(CtapError::InvalidParameter)?;
    let shared = crypto::ecdh(&priv_key, &req.peer.0, &req.peer.1)
        .map_err(|_| CtapError::InvalidParameter)?;
    let (enc_key, auth_key) = if req.protocol == 1 {
        (shared, shared)
    } else {
        (
            crypto::pin_protocol2_aes_key(&shared),
            crypto::pin_protocol2_shared_secret(&shared),
        )
    };
    let want_auth = if req.protocol == 1 { 16 } else { 32 };
    if req.salt_auth_len as usize != want_auth {
        return Err(CtapError::InvalidParameter);
    }
    let mac = crypto::hmac_sha256(&auth_key, &req.salt_enc[..req.salt_len as usize]);
    if !crypto::ct_eq(&mac[..want_auth], &req.salt_auth[..want_auth]) {
        return Err(CtapError::PinAuthInvalid);
    }
    let salt_len = req.salt_len as usize;
    let mut salts = [0u8; 64];
    salts[..salt_len].copy_from_slice(&req.salt_enc[..salt_len]);
    crypto::aes256_cbc_decrypt_zero_iv(&enc_key, &mut salts[..salt_len])
        .map_err(|_| CtapError::InvalidParameter)?;
    let random = crypto::hmac_secret_random(cred_key, uv);
    let out_len = if salt_len == 32 {
        out[..32].copy_from_slice(&crypto::hmac_sha256(&random, &salts[..32]));
        32
    } else {
        out[..32].copy_from_slice(&crypto::hmac_sha256(&random, &salts[..32]));
        out[32..64].copy_from_slice(&crypto::hmac_sha256(&random, &salts[32..64]));
        64
    };
    crypto::aes256_cbc_encrypt_zero_iv(&enc_key, &mut out[..out_len])
        .map_err(|_| CtapError::Processing)?;
    Ok(out_len)
}
