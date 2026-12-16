//! authenticatorMakeCredential (0x01).

use super::*;
use crate::authenticator::{
    Authenticator, Operation, Origin, Outcome, Pending, PinStage, UP_TIMEOUT_MS, UvResume,
};
use crate::crypto;
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::state::{
    CRED_FLAG_RK, CRED_PROTECT_SHIFT, MAX_CREDENTIALS, MAX_USER_DISPLAY_NAME_LEN, MAX_USER_ID_LEN,
    MAX_USER_NAME_LEN, StoredCredential,
};
use crate::storage::Storage;

const MAX_EXCLUDE_ENTRIES: usize = 16;

/// State captured while waiting for the user to touch the device.
#[derive(Clone)]
pub(crate) struct PendingMakeCredential {
    pub rp_id_hash: [u8; 32],
    pub rp_id_len: u8,
    pub rp_id: [u8; 64],
    pub cred_id: [u8; 32],
    pub private_key: [u8; 32],
    pub rk: bool,
    pub cred_protect: u8,
    pub uv: bool,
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

#[derive(Clone, Copy)]
struct ExcludeId {
    len: u8,
    bytes: [u8; 32],
}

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
    let mut exclude: [ExcludeId; MAX_EXCLUDE_ENTRIES] = [ExcludeId { len: 0, bytes: [0; 32] }; MAX_EXCLUDE_ENTRIES];
    let mut exclude_count = 0usize;
    let mut exclude_overflow = false;
    let mut cred_protect: u8 = 1;
    let mut rk = false;
    let mut uv_req = false;
    let mut pin_param: Option<&[u8]> = None;
    let mut pin_protocol: Option<u64> = None;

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
                            user_display_len =
                                copy_text_truncated(s, &mut user_display) as u8;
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
                            if id.len() <= 32 {
                                let mut e = ExcludeId { len: id.len() as u8, bytes: [0; 32] };
                                e.bytes[..id.len()].copy_from_slice(id);
                                exclude[exclude_count] = e;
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

    // excludeList: an existing credential for this RP means "already registered".
    for e in &exclude[..exclude_count] {
        if e.len > 0 {
            if let Some(idx) = auth.state.find_by_cred_id(&e.bytes[..e.len as usize]) {
                if auth.state.creds[idx].rp_id_hash == rp_id_hash {
                    return Err(CtapError::CredentialExcluded);
                }
            }
        }
    }

    // User verification: a valid pinUvAuthParam authenticates the request;
    // in internal-PIN mode a `uv: true` request is verified on the device.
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
                if pin_param.is_some() {
                    return Err(CtapError::PinAuthInvalid);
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

    if rk && auth.state.cred_count >= MAX_CREDENTIALS {
        return Err(CtapError::KeyStoreFull);
    }

    let mut cred_id = [0u8; 32];
    auth.platform.fill_random(&mut cred_id);
    let private_key =
        crypto::generate_keypair(&mut |out| auth.platform.fill_random(out)).map_err(|_| CtapError::Processing)?;

    let inner = PendingMakeCredential {
        rp_id_hash,
        rp_id_len,
        rp_id: rp_id_display,
        cred_id,
        private_key,
        rk,
        cred_protect,
        uv,
        user_id_len,
        user_id,
        user_name_len,
        user_name,
        user_display_len,
        user_display,
    };

    if local_uv {
        let stage = if auth.state.pin_set { PinStage::Verify } else { PinStage::SetFirst };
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
            origin.transport,
        );
    }
    Ok(Outcome::Pending)
}

/// Called once the user confirmed presence: sign nothing (attestation "none"),
/// persist the credential and emit the makeCredential response.
pub(crate) fn finish<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    pm: PendingMakeCredential,
    out: &mut [u8],
) -> CtapResult<usize> {
    let (x, y) = crypto::public_key_xy(&pm.private_key).map_err(|_| CtapError::Processing)?;

    // authData = rpIdHash || flags || signCount || attestedCredentialData
    let mut auth_data = [0u8; 192];
    let mut n = 0usize;
    auth_data[n..n + 32].copy_from_slice(&pm.rp_id_hash);
    n += 32;
    let mut flags = 0x01u8 | 0x40; // UP | AT
    if pm.uv {
        flags |= 0x04; // UV
    }
    auth_data[n] = flags;
    n += 1;
    auth_data[n..n + 4].copy_from_slice(&0u32.to_be_bytes()); // initial signCount
    n += 4;
    auth_data[n..n + 16].copy_from_slice(&AAGUID);
    n += 16;
    auth_data[n..n + 2].copy_from_slice(&(32u16).to_be_bytes());
    n += 2;
    auth_data[n..n + 32].copy_from_slice(&pm.cred_id);
    n += 32;
    {
        let mut w = crate::cbor::Writer::new(&mut auth_data[n..]);
        write_cose_p256_key(&mut w, -7, &x, &y).cbor()?;
        n += w.len();
    }
    let auth_data = &auth_data[..n];

    // Persist the credential before telling the platform about it.
    let mut cred = StoredCredential::default();
    cred.cred_id = pm.cred_id;
    cred.rp_id_hash = pm.rp_id_hash;
    cred.private_key = pm.private_key;
    cred.sign_count = 0;
    cred.seq = auth.state.next_seq;
    cred.flags = (if pm.rk { CRED_FLAG_RK } else { 0 })
        | ((pm.cred_protect & 0x03) << CRED_PROTECT_SHIFT);
    cred.user_id_len = pm.user_id_len;
    cred.user_id = pm.user_id;
    cred.user_name_len = pm.user_name_len;
    cred.user_name = pm.user_name;
    cred.user_display_len = pm.user_display_len;
    cred.user_display = pm.user_display;

    let idx = auth.state.add_credential(cred).map_err(|_| CtapError::KeyStoreFull)?;
    auth.state.next_seq = auth.state.next_seq.wrapping_add(1);
    if let Err(e) = auth.state.commit(&mut auth.storage) {
        auth.state.remove_credential(idx);
        auth.state.next_seq = auth.state.next_seq.wrapping_sub(1);
        return Err(e.as_ctap());
    }

    // Response: { 1: fmt "none", 2: authData, 3: attStmt {} }
    let mut w = crate::cbor::Writer::new(out);
    w.map(3).cbor()?;
    w.uint(1).cbor()?;
    w.text("none").cbor()?;
    w.uint(2).cbor()?;
    w.bytes(auth_data).cbor()?;
    w.uint(3).cbor()?;
    w.map(0).cbor()?;
    Ok(w.len())
}

/// `pinUvAuth(protocol, key, msg)` (CTAP 2.1 §6.5.7): protocol 1 truncates the
/// HMAC to 16 bytes, protocol 2 returns the full 32-byte HMAC.
pub(crate) fn pin_uv_auth(_protocol: u8, key: &[u8], msg: &[u8]) -> [u8; 32] {
    crypto::hmac_sha256(key, msg)
}

pub(crate) fn verify_pin_uv_auth(protocol: u8, key: &[u8], msg: &[u8], param: &[u8]) -> bool {
    let expected = pin_uv_auth(protocol, key, msg);
    let want = if protocol == 1 { 16 } else { 32 };
    param.len() == want && crypto::ct_eq(&expected[..want], param)
}