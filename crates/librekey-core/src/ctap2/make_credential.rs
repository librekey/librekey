//! authenticatorMakeCredential (0x01).

use super::*;
use crate::authenticator::{
    Authenticator, Operation, Origin, Outcome, Pending, PinStage, UP_TIMEOUT_MS, UvResume, perm,
};
use crate::cred_id;
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{
    CRED_FLAG_CRED_BLOB, CRED_FLAG_RK, CRED_PROTECT_SHIFT, MAX_CRED_BLOB_LEN, MAX_CRED_ID_LEN,
    MAX_CREDENTIALS, MAX_USER_DISPLAY_NAME_LEN, MAX_USER_ID_LEN, MAX_USER_NAME_LEN,
    StoredCredential,
};
use crate::storage::Storage;

const MAX_EXCLUDE_ENTRIES: usize = super::MAX_CREDENTIAL_COUNT_IN_LIST as usize;

/// State captured while waiting for the user to touch the device.
#[derive(Clone)]
pub(crate) struct PendingMakeCredential {
    pub rp_id_hash: [u8; 32],
    pub rp_id_len: u8,
    pub rp_id: [u8; 64],
    pub cred_id: [u8; 32],
    pub private_key: [u8; 32],
    pub client_data_hash: [u8; 32],
    pub rk: bool,
    pub cred_protect: u8,
    pub uv: bool,
    /// A pinUvAuthToken authenticated this request (permissions shrink after UP).
    pub token_used: bool,
    pub hmac_secret: bool,
    pub cred_blob_requested: bool,
    pub cred_blob_ok: bool,
    pub cred_blob_len: u8,
    pub cred_blob: [u8; MAX_CRED_BLOB_LEN],
    pub large_blob_key: bool,
    pub min_pin_length: bool,
    pub user_id_len: u8,
    pub user_id: [u8; MAX_USER_ID_LEN],
    pub user_name_len: u8,
    pub user_name: [u8; MAX_USER_NAME_LEN],
    pub user_display_len: u8,
    pub user_display: [u8; MAX_USER_DISPLAY_NAME_LEN],
}

impl PendingMakeCredential {
    pub(crate) fn user_name(&self) -> &[u8] {
        &self.user_name[..self.user_name_len as usize]
    }
}

impl Drop for PendingMakeCredential {
    fn drop(&mut self) {
        // Whatever path drops a pending registration (touch-cancel, deny,
        // timeout, PIN cancel, ...), the freshly generated key material must
        // not stay in RAM.
        crypto::zeroize(&mut self.private_key);
        crypto::zeroize(&mut self.cred_id);
        crypto::zeroize(&mut self.cred_blob);
    }
}

/// Location of a credential ID inside the request payload (avoids copying
/// up to MAX_CRED_ID_LEN bytes per allow/exclude entry on the stack).
#[derive(Clone, Copy)]
struct ExcludeId {
    offset: u16,
    len: u16,
}

#[inline(never)]
pub(crate) fn start<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    origin: Origin,
    data: &[u8],
    _out: &mut [u8],
    now_ms: u64,
) -> CtapResult<Outcome> {
    let mut it = MapIter::new(Reader::new(data))?;

    let mut client_data_hash: Option<[u8; 32]> = None;
    let mut rp_id_hash: Option<[u8; 32]> = None;
    let mut rp_id_len = 0u8;
    let mut rp_id_display = [0u8; 64];
    let mut user_id_len = 0u8;
    let mut user_id = [0u8; MAX_USER_ID_LEN];
    let mut user_name_len = 0u8;
    let mut user_name = [0u8; MAX_USER_NAME_LEN];
    let mut user_display_len = 0u8;
    let mut user_display = [0u8; MAX_USER_DISPLAY_NAME_LEN];
    let mut user_seen = false;
    let mut pub_params_seen = false;
    let mut alg_es256 = false;
    let mut exclude: [ExcludeId; MAX_EXCLUDE_ENTRIES] =
        [ExcludeId { offset: 0, len: 0 }; MAX_EXCLUDE_ENTRIES];
    let mut exclude_count = 0usize;
    let mut exclude_overflow = false;
    let mut cred_protect: u8 = 1;
    let mut rk = false;
    let mut uv_req = false;
    let mut pin_param: Option<&[u8]> = None;
    let mut pin_protocol: Option<u64> = None;
    let mut hmac_secret = false;
    let mut cred_blob_requested = false;
    let mut cred_blob_ok = false;
    let mut cred_blob_len = 0u8;
    let mut cred_blob = [0u8; MAX_CRED_BLOB_LEN];
    let mut large_blob_key = false;
    let mut min_pin_length = false;

    while let Some(key) = it.next_key()? {
        match key {
            Key::Int(1) => {
                let b = it.r.read_bytes().cbor()?;
                if b.len() != 32 {
                    return Err(CtapError::InvalidParameter);
                }
                let mut h = [0u8; 32];
                h.copy_from_slice(b);
                client_data_hash = Some(h);
            }
            Key::Int(2) => {
                // rp: { id: text, name?, icon? }
                let mut sub = MapIter::new(it.r)?;
                let mut id: Option<&[u8]> = None;
                while let Some(k) = sub.next_key()? {
                    match k {
                        Key::Text("id") => {
                            let s = sub.r.read_text().cbor()?;
                            if s.len() > 256 {
                                return Err(CtapError::InvalidParameter);
                            }
                            rp_id_len = copy_text_truncated(s, &mut rp_id_display) as u8;
                            id = Some(s.as_bytes());
                        }
                        Key::Text("name") | Key::Text("icon") => sub.skip_value()?,
                        _ => sub.skip_value()?,
                    }
                }
                it.r = sub.finish()?;
                let id = id.ok_or(CtapError::MissingParameter)?;
                rp_id_hash = Some(crypto::sha256(id));
            }
            Key::Int(3) => {
                // user: { id: bstr, name?, displayName?, icon? }
                let mut sub = MapIter::new(it.r)?;
                let mut id_len: Option<usize> = None;
                while let Some(k) = sub.next_key()? {
                    match k {
                        Key::Text("id") => {
                            let b = sub.r.read_bytes().cbor()?;
                            if b.is_empty() || b.len() > MAX_USER_ID_LEN {
                                return Err(CtapError::InvalidParameter);
                            }
                            id_len = Some(b.len());
                            user_id_len = b.len() as u8;
                            user_id[..b.len()].copy_from_slice(b);
                        }
                        Key::Text("name") => {
                            let s = sub.r.read_text().cbor()?;
                            user_name_len = copy_text_truncated(s, &mut user_name) as u8;
                        }
                        Key::Text("displayName") => {
                            let s = sub.r.read_text().cbor()?;
                            user_display_len = copy_text_truncated(s, &mut user_display) as u8;
                        }
                        _ => sub.skip_value()?,
                    }
                }
                it.r = sub.finish()?;
                if id_len.is_none() {
                    return Err(CtapError::MissingParameter);
                }
                user_seen = true;
            }
            Key::Int(4) => {
                pub_params_seen = true;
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
                    let mut ty_ok = false;
                    let mut alg: Option<i64> = None;
                    while let Some(k) = sub.next_key()? {
                        match k {
                            Key::Text("type") => {
                                let s = sub.r.read_text().cbor()?;
                                ty_ok = s == "public-key";
                            }
                            Key::Text("alg") => alg = Some(sub.r.read_int().cbor()?),
                            _ => sub.skip_value()?,
                        }
                    }
                    it.r = sub.finish()?;
                    if ty_ok && alg == Some(-7) {
                        alg_es256 = true;
                    }
                    n = n.saturating_sub(1);
                }
            }
            Key::Int(5) => {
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
                    if let Some(id) = id {
                        if exclude_count < MAX_EXCLUDE_ENTRIES {
                            if id.len() <= MAX_CRED_ID_LEN {
                                let offset = id.as_ptr() as usize - data.as_ptr() as usize;
                                exclude[exclude_count] = ExcludeId {
                                    offset: offset as u16,
                                    len: id.len() as u16,
                                };
                            }
                            exclude_count += 1;
                        } else {
                            exclude_overflow = true;
                        }
                    }
                    n = n.saturating_sub(1);
                }
            }
            Key::Int(6) => {
                // extensions
                let mut sub = MapIter::new(it.r)?;
                while let Some(k) = sub.next_key()? {
                    match k {
                        Key::Text("credProtect") => {
                            let v = sub.r.read_uint().cbor()?;
                            if !(1..=3).contains(&v) {
                                return Err(CtapError::InvalidOption);
                            }
                            cred_protect = v as u8;
                        }
                        Key::Text("hmac-secret") => {
                            hmac_secret = sub.r.peek_type().map(|t| t.is_simple()).unwrap_or(false)
                                && sub.r.read_bool().cbor()?;
                        }
                        Key::Text("credBlob") => {
                            cred_blob_requested = true;
                            if sub.r.peek_type().map(|t| t.is_bytes()).unwrap_or(false) {
                                let b = sub.r.read_bytes().cbor()?;
                                if b.len() <= MAX_CRED_BLOB_LEN {
                                    cred_blob_ok = true;
                                    cred_blob_len = b.len() as u8;
                                    cred_blob[..b.len()].copy_from_slice(b);
                                }
                            } else {
                                sub.skip_value()?;
                            }
                        }
                        Key::Text("largeBlobKey") => {
                            large_blob_key =
                                sub.r.peek_type().map(|t| t.is_simple()).unwrap_or(false)
                                    && sub.r.read_bool().cbor()?;
                        }
                        Key::Text("minPinLength") => {
                            min_pin_length =
                                sub.r.peek_type().map(|t| t.is_simple()).unwrap_or(false)
                                    && sub.r.read_bool().cbor()?;
                        }
                        _ => sub.skip_value()?,
                    }
                }
                it.r = sub.finish()?;
            }
            Key::Int(7) => {
                // options
                let mut sub = MapIter::new(it.r)?;
                while let Some(k) = sub.next_key()? {
                    match k {
                        Key::Text("rk") => rk = sub.r.read_bool().cbor()?,
                        Key::Text("uv") => uv_req = sub.r.read_bool().cbor()?,
                        _ => sub.skip_value()?,
                    }
                }
                it.r = sub.finish()?;
            }
            Key::Int(8) => pin_param = Some(it.r.read_bytes().cbor()?),
            Key::Int(9) => pin_protocol = Some(it.r.read_uint().cbor()?),
            _ => it.skip_value()?,
        }
    }
    let done = it.finish()?;
    done.finish().cbor()?;

    let client_data_hash = client_data_hash.ok_or(CtapError::MissingParameter)?;
    let rp_id_hash = rp_id_hash.ok_or(CtapError::MissingParameter)?;
    if !user_seen {
        return Err(CtapError::MissingParameter);
    }
    if !pub_params_seen {
        return Err(CtapError::MissingParameter);
    }
    if !alg_es256 {
        return Err(CtapError::UnsupportedAlgorithm);
    }
    if exclude_overflow {
        return Err(CtapError::LimitExceeded);
    }
    if large_blob_key && !rk {
        return Err(CtapError::InvalidOption);
    }

    // excludeList: an existing credential for this RP means "already registered".
    for e in &exclude[..exclude_count] {
        if e.len == 0 {
            continue;
        }
        let id = &data[e.offset as usize..e.offset as usize + e.len as usize];
        if let Some(idx) = auth.state.find_by_cred_id(id) {
            if auth.state.creds[idx].rp_id_hash == rp_id_hash {
                return Err(CtapError::CredentialExcluded);
            }
        } else if let Some(mut wc) = cred_id::unwrap(&auth.state.device_key, id) {
            let same_rp = wc.rp_id_hash == rp_id_hash;
            wc.wipe();
            if same_rp {
                return Err(CtapError::CredentialExcluded);
            }
        }
    }

    // User verification: a valid pinUvAuthParam authenticates the request;
    // in internal-PIN mode a `uv: true` request is verified on the device.
    // With alwaysUv enabled, every request behaves as if uv were true.
    let uv_req = uv_req || auth.state.always_uv;
    let mut local_uv = false;
    let mut token_used = false;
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
                perm::MC,
                Some(&rp_id_hash),
                now_ms,
            )?;
            token_used = true;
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

    // Only discoverable credentials occupy a slot in the resident credential
    // table. Non-discoverable credentials are wrapped into their credential ID
    // and impose no capacity limit. Check before prompting for presence.
    if rk && auth.state.cred_count >= MAX_CREDENTIALS {
        return Err(CtapError::KeyStoreFull);
    }

    let mut cred_id = [0u8; 32];
    auth.platform.fill_random(&mut cred_id);
    let private_key = crypto::generate_keypair(&mut |out| auth.platform.fill_random(out))
        .map_err(|_| CtapError::Processing)?;

    let inner = PendingMakeCredential {
        rp_id_hash,
        rp_id_len,
        rp_id: rp_id_display,
        cred_id,
        private_key,
        client_data_hash,
        rk,
        cred_protect,
        uv,
        token_used,
        hmac_secret,
        cred_blob_requested,
        cred_blob_ok,
        cred_blob_len,
        cred_blob,
        large_blob_key,
        min_pin_length,
        user_id_len,
        user_id,
        user_name_len,
        user_name,
        user_display_len,
        user_display,
    };

    if local_uv {
        let stage = if auth.state.pin_set {
            PinStage::Verify
        } else {
            PinStage::SetFirst
        };
        auth.enter_uv(origin, now_ms, stage, UvResume::MakeCredential(inner));
    } else {
        let mut rp_buf = [0u8; 64];
        let rp_len = rp_id_len as usize;
        rp_buf[..rp_len].copy_from_slice(&rp_id_display[..rp_len]);
        let mut user_buf = [0u8; MAX_USER_NAME_LEN];
        let user_len = user_name_len as usize;
        user_buf[..user_len].copy_from_slice(&inner.user_name()[..user_len]);
        let rp = core::str::from_utf8(&rp_buf[..rp_len]).ok();
        let user = core::str::from_utf8(&user_buf[..user_len]).ok();
        auth.enter_touch(
            Pending::MakeCredential {
                origin,
                deadline_ms: now_ms + UP_TIMEOUT_MS,
                last_keepalive_ms: now_ms,
                inner,
            },
            Operation::MakeCredential,
            rp,
            user,
            origin.transport(),
        );
    }
    Ok(Outcome::Pending)
}

/// Called once the user confirmed presence: emit a packed self-attestation,
/// persist the credential and emit the makeCredential response.
#[inline(never)]
pub(crate) fn finish<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    pm: PendingMakeCredential,
    out: &mut [u8],
) -> CtapResult<usize> {
    let (x, y) = crypto::public_key_xy(&pm.private_key).map_err(|_| CtapError::Processing)?;

    // Discoverable credentials report the global signature counter; other
    // credentials start at 0 (CTAP 2.1 §6.1).
    let sign_count = if pm.rk {
        auth.state.global_sign_count
    } else {
        0
    };

    // Non-discoverable credentials are stateless: their material is wrapped
    // into the credential ID with the device key instead of consuming one of
    // the MAX_CREDENTIALS resident slots.
    let blob_ok = pm.cred_blob_requested && pm.cred_blob_ok;
    let cred_flags = if pm.rk { CRED_FLAG_RK } else { 0 }
        | ((pm.cred_protect & 0x03) << CRED_PROTECT_SHIFT)
        | (if blob_ok { CRED_FLAG_CRED_BLOB } else { 0 });
    let mut wrapped_id = [0u8; MAX_CRED_ID_LEN];
    let mut key_new = false;
    let cred_id_len: usize = if pm.rk {
        wrapped_id[..32].copy_from_slice(&pm.cred_id);
        32
    } else {
        key_new = auth.ensure_device_key();
        let mut nonce = [0u8; cred_id::WRAP_NONCE_LEN];
        auth.platform.fill_random(&mut nonce);
        let blob = if blob_ok {
            &pm.cred_blob[..pm.cred_blob_len as usize]
        } else {
            &[][..]
        };
        let w = cred_id::wrap(
            &auth.state.device_key,
            &pm.private_key,
            &pm.rp_id_hash,
            cred_flags,
            blob,
            &nonce,
        )
        .ok_or(CtapError::Processing)?;
        wrapped_id.copy_from_slice(&w);
        cred_id::WRAPPED_CRED_ID_LEN
    };
    let cred_id = &wrapped_id[..cred_id_len];

    // authData = rpIdHash || flags || signCount || attestedCredentialData
    let mut auth_data = [0u8; 320];
    let mut n = 0usize;
    auth_data[n..n + 32].copy_from_slice(&pm.rp_id_hash);
    n += 32;
    let mut flags = 0x01u8 | 0x40; // UP | AT
    if pm.uv {
        flags |= 0x04; // UV
    }
    auth_data[n] = flags;
    n += 1;
    auth_data[n..n + 4].copy_from_slice(&sign_count.to_be_bytes());
    n += 4;
    auth_data[n..n + 16].copy_from_slice(&AAGUID);
    n += 16;
    auth_data[n..n + 2].copy_from_slice(&(cred_id_len as u16).to_be_bytes());
    n += 2;
    auth_data[n..n + cred_id_len].copy_from_slice(cred_id);
    n += cred_id_len;
    {
        let mut w = crate::cbor::Writer::new(&mut auth_data[n..]);
        write_cose_p256_key(&mut w, -7, &x, &y).cbor()?;
        n += w.len();
    }
    let auth_data = &auth_data[..n];

    // Packed self-attestation: signature by the credential key over
    // authenticatorData || clientDataHash (no x5c).
    let mut att_msg = [0u8; 352];
    att_msg[..n].copy_from_slice(auth_data);
    att_msg[n..n + 32].copy_from_slice(&pm.client_data_hash);
    let mut att_sig = [0u8; crypto::DER_SIG_MAX_LEN];
    let att_sig_len = crypto::sign_der(&pm.private_key, &att_msg[..n + 32], &mut att_sig)
        .map_err(|_| CtapError::Processing)?;

    if pm.rk {
        // Persist the discoverable credential before telling the platform
        // about it.
        let mut cred = StoredCredential {
            cred_id: pm.cred_id,
            rp_id_hash: pm.rp_id_hash,
            private_key: pm.private_key,
            sign_count: 0,
            seq: auth.state.next_seq,
            flags: cred_flags,
            cred_blob_len: if blob_ok { pm.cred_blob_len } else { 0 },
            cred_blob: pm.cred_blob,
            user_id_len: pm.user_id_len,
            user_id: pm.user_id,
            user_name_len: pm.user_name_len,
            user_name: pm.user_name,
            user_display_len: pm.user_display_len,
            user_display: pm.user_display,
        };

        auth.state
            .add_credential(cred)
            .ok_or(CtapError::KeyStoreFull)?;
        crypto::zeroize(&mut cred.private_key);
        let next_seq = auth.state.next_seq.wrapping_add(1);
        auth.commit_state_changes(&mut |s| s.next_seq = next_seq)?;
    } else if key_new {
        // Only the freshly generated device key needs to be persisted.
        auth.commit_state_changes(&mut |_| {})?;
    }
    if pm.token_used {
        auth.pin_token_after_up();
    }

    let min_pin_out = pm.min_pin_length && auth.state.min_pin_length_allowed_for(&pm.rp_id_hash);
    let ext_entries = usize::from(pm.hmac_secret)
        + usize::from(pm.cred_blob_requested)
        + usize::from(min_pin_out);
    let entries = 3 + usize::from(pm.large_blob_key) + usize::from(ext_entries > 0);

    // Response: { 1: fmt "packed", 2: authData, 3: attStmt,
    //             5?: largeBlobKey, 6?: unsignedExtensionOutputs }
    let mut w = crate::cbor::Writer::new(out);
    w.map(entries).cbor()?;
    w.uint(1).cbor()?;
    w.text("packed").cbor()?;
    w.uint(2).cbor()?;
    w.bytes(auth_data).cbor()?;
    w.uint(3).cbor()?;
    w.map(2).cbor()?;
    w.text("alg").cbor()?;
    w.int(-7).cbor()?;
    w.text("sig").cbor()?;
    w.bytes(&att_sig[..att_sig_len]).cbor()?;
    if pm.large_blob_key {
        w.uint(5).cbor()?;
        w.bytes(&crypto::large_blob_key(&pm.private_key)).cbor()?;
    }
    if ext_entries > 0 {
        w.uint(6).cbor()?;
        w.map(ext_entries).cbor()?;
        if pm.cred_blob_requested {
            w.text("credBlob").cbor()?;
            w.bool(pm.cred_blob_ok).cbor()?;
        }
        if pm.hmac_secret {
            w.text("hmac-secret").cbor()?;
            w.bool(true).cbor()?;
        }
        if min_pin_out {
            w.text("minPinLength").cbor()?;
            w.uint(auth.state.min_pin_length as u64).cbor()?;
        }
    }
    Ok(w.len())
}
