//! Request builders and the platform side of clientPIN, shared by the
//! integration tests. Everything runs on any [`VirtualAuthenticator`].
#![allow(dead_code)]

use librekey_core::cbor::{Error as CborError, Writer};
use librekey_core::crypto;
use librekey_core::error::CtapError;
use librekey_core::storage::Storage;
use librekey_host::value::Value;
use librekey_host::{HostError, VirtualAuthenticator, encode};

pub const RP: &str = "example.com";

pub fn cdh(seed: u8) -> [u8; 32] {
    [seed; 32]
}

pub fn cose_p256(
    w: &mut Writer<'_>,
    alg: i64,
    x: &[u8; 32],
    y: &[u8; 32],
) -> Result<(), CborError> {
    w.map(5)?;
    w.int(1)?;
    w.int(2)?;
    w.int(3)?;
    w.int(alg)?;
    w.int(-1)?;
    w.int(1)?;
    w.int(-2)?;
    w.bytes(x)?;
    w.int(-3)?;
    w.bytes(y)?;
    Ok(())
}

pub fn cred_desc(w: &mut Writer<'_>, id: &[u8]) -> Result<(), CborError> {
    w.map(2)?;
    w.text("id")?;
    w.bytes(id)?;
    w.text("type")?;
    w.text("public-key")?;
    Ok(())
}

#[derive(Clone)]
pub struct McReq {
    pub cdh: [u8; 32],
    pub rp_id: String,
    pub user_id: Vec<u8>,
    pub user_name: String,
    pub user_display: String,
    pub rk: bool,
    pub uv: bool,
    pub cred_protect: Option<u64>,
    pub exclude: Vec<Vec<u8>>,
    pub pin: Option<(u8, Vec<u8>)>,
    pub alg: i64,
    pub cred_blob: Option<Vec<u8>>,
    pub hmac_secret: bool,
    pub large_blob_key: bool,
    pub min_pin_length: bool,
    /// Encoded extension map written verbatim, replacing the fields above.
    pub ext_raw: Option<Vec<u8>>,
}

impl McReq {
    pub fn new(rp: &str, user_id: &[u8]) -> Self {
        Self {
            cdh: cdh(1),
            rp_id: rp.to_string(),
            user_id: user_id.to_vec(),
            user_name: String::new(),
            user_display: String::new(),
            rk: false,
            uv: false,
            cred_protect: None,
            exclude: Vec::new(),
            pin: None,
            alg: -7,
            cred_blob: None,
            hmac_secret: false,
            large_blob_key: false,
            min_pin_length: false,
            ext_raw: None,
        }
    }

    pub fn to_cbor(&self) -> Vec<u8> {
        encode(|w| {
            let ext_n = usize::from(self.cred_protect.is_some())
                + usize::from(self.cred_blob.is_some())
                + usize::from(self.hmac_secret)
                + usize::from(self.large_blob_key)
                + usize::from(self.min_pin_length);
            let mut n = 4; // 1,2,3,4
            if !self.exclude.is_empty() {
                n += 1;
            }
            if ext_n > 0 || self.ext_raw.is_some() {
                n += 1;
            }
            n += 1; // options
            if self.pin.is_some() {
                n += 2;
            }
            w.map(n)?;
            w.uint(1)?;
            w.bytes(&self.cdh)?;

            w.uint(2)?;
            w.map(1)?;
            w.text("id")?;
            w.text(&self.rp_id)?;

            w.uint(3)?;
            w.map(3)?;
            w.text("id")?;
            w.bytes(&self.user_id)?;
            w.text("name")?;
            w.text(&self.user_name)?;
            w.text("displayName")?;
            w.text(&self.user_display)?;

            w.uint(4)?;
            w.array(1)?;
            w.map(2)?;
            w.text("type")?;
            w.text("public-key")?;
            w.text("alg")?;
            w.int(self.alg)?;

            if !self.exclude.is_empty() {
                w.uint(5)?;
                w.array(self.exclude.len())?;
                for id in &self.exclude {
                    cred_desc(w, id)?;
                }
            }
            if let Some(raw) = &self.ext_raw {
                w.uint(6)?;
                w.raw(raw)?;
            } else if ext_n > 0 {
                w.uint(6)?;
                w.map(ext_n)?;
                if let Some(blob) = &self.cred_blob {
                    w.text("credBlob")?;
                    w.bytes(blob)?;
                }
                if let Some(level) = self.cred_protect {
                    w.text("credProtect")?;
                    w.uint(level)?;
                }
                if self.hmac_secret {
                    w.text("hmac-secret")?;
                    w.bool(true)?;
                }
                if self.large_blob_key {
                    w.text("largeBlobKey")?;
                    w.bool(true)?;
                }
                if self.min_pin_length {
                    w.text("minPinLength")?;
                    w.bool(true)?;
                }
            }
            w.uint(7)?;
            w.map(2)?;
            w.text("rk")?;
            w.bool(self.rk)?;
            w.text("uv")?;
            w.bool(self.uv)?;
            if let Some((proto, param)) = &self.pin {
                w.uint(8)?;
                w.bytes(param)?;
                w.uint(9)?;
                w.uint(*proto as u64)?;
            }
            Ok(())
        })
    }
}

#[derive(Clone)]
pub struct GaReq {
    pub rp_id: String,
    pub cdh: [u8; 32],
    pub allow: Option<Vec<Vec<u8>>>,
    pub uv: bool,
    pub up: bool,
    pub pin: Option<(u8, Vec<u8>)>,
    pub ext_raw: Option<Vec<u8>>,
}

impl GaReq {
    pub fn new(rp: &str, cdh: [u8; 32]) -> Self {
        Self {
            rp_id: rp.to_string(),
            cdh,
            allow: None,
            uv: false,
            up: true,
            pin: None,
            ext_raw: None,
        }
    }

    pub fn to_cbor(&self) -> Vec<u8> {
        encode(|w| {
            let mut n = 3; // 1,2,5,(3 allowList),(4 extensions),(6,7 pin auth)
            if self.allow.is_some() {
                n += 1;
            }
            if self.ext_raw.is_some() {
                n += 1;
            }
            if self.pin.is_some() {
                n += 2;
            }
            w.map(n)?;
            w.uint(1)?;
            w.text(&self.rp_id)?;
            w.uint(2)?;
            w.bytes(&self.cdh)?;
            if let Some(allow) = &self.allow {
                w.uint(3)?;
                w.array(allow.len())?;
                for id in allow {
                    cred_desc(w, id)?;
                }
            }
            if let Some(raw) = &self.ext_raw {
                w.uint(4)?;
                w.raw(raw)?;
            }
            w.uint(5)?;
            w.map(2)?;
            w.text("uv")?;
            w.bool(self.uv)?;
            w.text("up")?;
            w.bool(self.up)?;
            if let Some((proto, param)) = &self.pin {
                w.uint(6)?;
                w.bytes(param)?;
                w.uint(7)?;
                w.uint(*proto as u64)?;
            }
            Ok(())
        })
    }
}

pub struct CredentialData {
    pub aaguid: [u8; 16],
    pub cred_id: Vec<u8>,
    pub alg: i64,
    pub x: [u8; 32],
    pub y: [u8; 32],
}

pub struct AuthData {
    pub rp_id_hash: [u8; 32],
    pub flags: u8,
    pub sign_count: u32,
    pub cred: Option<CredentialData>,
}

impl AuthData {
    pub fn up(&self) -> bool {
        self.flags & 0x01 != 0
    }
    pub fn uv(&self) -> bool {
        self.flags & 0x04 != 0
    }
    pub fn at(&self) -> bool {
        self.flags & 0x40 != 0
    }
}

pub fn parse_auth_data(data: &[u8]) -> AuthData {
    assert!(data.len() >= 37, "authData too short: {}", data.len());
    let mut rp = [0u8; 32];
    rp.copy_from_slice(&data[..32]);
    let flags = data[32];
    let sign_count = u32::from_be_bytes([data[33], data[34], data[35], data[36]]);
    let mut pos = 37;
    let cred = if flags & 0x40 != 0 {
        let mut aaguid = [0u8; 16];
        aaguid.copy_from_slice(&data[pos..pos + 16]);
        pos += 16;
        let id_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;
        let cred_id = data[pos..pos + id_len].to_vec();
        pos += id_len;
        let (key, used) = Value::parse_prefix(&data[pos..]);
        pos += used;
        let x = key.at(-2).as_bytes().expect("x").to_vec();
        let y = key.at(-3).as_bytes().expect("y").to_vec();
        let mut xx = [0u8; 32];
        xx.copy_from_slice(&x);
        let mut yy = [0u8; 32];
        yy.copy_from_slice(&y);
        Some(CredentialData {
            aaguid,
            cred_id,
            alg: key.at(3).as_i64().unwrap(),
            x: xx,
            y: yy,
        })
    } else {
        None
    };
    assert_eq!(pos, data.len(), "unexpected trailing authData bytes");
    AuthData {
        rp_id_hash: rp,
        flags,
        sign_count,
        cred,
    }
}

pub fn expect_err<T: std::fmt::Debug>(r: Result<T, HostError>, expected: CtapError) {
    match r {
        Err(HostError::Device(code)) => assert_eq!(
            code,
            expected.code(),
            "expected {expected:?} (0x{:02x}), got 0x{code:02x}",
            expected.code()
        ),
        other => panic!("expected error {expected:?}, got {other:?}"),
    }
}

/// Encode one map key the way CTAP puts it on the wire.
///
/// CTAP 2.1 §6 orders the keys of every map by major type, then by length,
/// then byte-wise. With minimally encoded integers that is the same as
/// comparing these encodings byte by byte (so `"alg"` sorts before `"type"`,
/// and `-1` before `-2`).
pub fn encoded_map_key(key: &Value) -> Vec<u8> {
    match key {
        Value::Uint(v) => encode(|w| w.uint(*v)),
        Value::Int(v) => encode(|w| w.int(*v)),
        Value::Text(s) => encode(|w| w.text(s)),
        Value::Bytes(b) => encode(|w| w.bytes(b)),
        Value::Bool(b) => encode(|w| w.bool(*b)),
        Value::Null => encode(|w| w.null()),
        other => panic!("maps keyed by {other:?} do not occur in CTAP2"),
    }
}

/// Assert that every map inside `value` has strictly increasing keys.
///
/// Chrome ("Map keys must be strictly monotonically increasing …") and
/// libfido2 (`ctap_check_cbor`) discard a whole response when a single map is
/// out of order, which is why the authenticator's encoders are held to it.
pub fn assert_sorted_maps(value: &Value, path: &str) {
    match value {
        Value::Map(items) => {
            for pair in items.windows(2) {
                let (a, b) = (encoded_map_key(&pair[0].0), encoded_map_key(&pair[1].0));
                assert!(a < b, "{path}: key {a:02x?} must sort before {b:02x?}");
            }
            for (key, item) in items {
                assert_sorted_maps(item, &format!("{path}/{key:?}"));
            }
        }
        Value::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                assert_sorted_maps(item, &format!("{path}[{index}]"));
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// Platform side of clientPIN (used by several tests)
// ---------------------------------------------------------------------------

pub struct PinClient {
    pub proto: u8,
    pub priv_key: [u8; 32],
    pub peer_x: [u8; 32],
    pub peer_y: [u8; 32],
    pub enc_key: [u8; 32],
    pub auth_key: [u8; 32],
    pub token: Option<[u8; 32]>,
}

impl PinClient {
    pub fn key_agreement(proto: u8, seed: u8) -> Self {
        let mut raw = [seed; 32];
        raw[0] = 0x11;
        raw[31] = seed | 1;
        let priv_key = crypto::generate_keypair(&mut |out| out.copy_from_slice(&raw)).unwrap();
        Self {
            proto,
            priv_key,
            peer_x: [0; 32],
            peer_y: [0; 32],
            enc_key: [0; 32],
            auth_key: [0; 32],
            token: None,
        }
    }

    /// Perform getKeyAgreement and derive session keys.
    pub fn connect<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
    ) -> Result<(), HostError> {
        let req = encode(|w| {
            w.map(2)?;
            w.uint(1)?;
            w.uint(self.proto as u64)?;
            w.uint(2)?;
            w.uint(0x02)?;
            Ok(())
        });
        let resp = Value::parse(&va.ctap2(0x06, &req)?);
        let key = resp.at(1);
        self.peer_x.copy_from_slice(key.at(-2).as_bytes().unwrap());
        self.peer_y.copy_from_slice(key.at(-3).as_bytes().unwrap());
        assert_eq!(key.at(1).as_i64(), Some(2));
        assert_eq!(key.at(-1).as_i64(), Some(1));
        assert_eq!(key.at(3).as_i64(), Some(-25));
        let shared = crypto::ecdh(&self.priv_key, &self.peer_x, &self.peer_y).unwrap();
        if self.proto == 1 {
            self.enc_key = shared;
            self.auth_key = shared;
        } else {
            self.enc_key = crypto::pin_protocol2_aes_key(&shared);
            self.auth_key = crypto::pin_protocol2_shared_secret(&shared);
        }
        Ok(())
    }

    pub fn encrypt_pin(&self, pin: &str) -> Vec<u8> {
        let mut buf = [0u8; 64];
        buf[..pin.len()].copy_from_slice(pin.as_bytes());
        crypto::aes256_cbc_encrypt_zero_iv(&self.enc_key, &mut buf).unwrap();
        buf.to_vec()
    }

    pub fn hash_enc(&self, pin: &str) -> Vec<u8> {
        let full = crypto::sha256(pin.as_bytes());
        let mut buf = [0u8; 16];
        buf.copy_from_slice(&full[..16]);
        crypto::aes256_cbc_encrypt_zero_iv(&self.enc_key, &mut buf).unwrap();
        buf.to_vec()
    }

    pub fn trunc(&self, mac: &[u8; 32]) -> Vec<u8> {
        if self.proto == 1 {
            mac[..16].to_vec()
        } else {
            mac.to_vec()
        }
    }

    pub fn client_pin(&self, sub: u64, extra: &[(u64, Vec<u8>)]) -> Vec<u8> {
        encode(|w| {
            w.map(3 + extra.len())?;
            w.uint(1)?;
            w.uint(self.proto as u64)?;
            w.uint(2)?;
            w.uint(sub)?;
            w.uint(3)?;
            cose_p256(
                w,
                -25,
                &{
                    let (x, _) = crypto::public_key_xy(&self.priv_key).unwrap();
                    x
                },
                &{
                    let (_, y) = crypto::public_key_xy(&self.priv_key).unwrap();
                    y
                },
            )?;
            for (k, v) in extra {
                w.uint(*k)?;
                w.bytes(v)?;
            }
            Ok(())
        })
    }

    pub fn set_pin<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        pin: &str,
    ) -> Result<(), HostError> {
        let new_pin_enc = self.encrypt_pin(pin);
        let mut extra = vec![(5u64, new_pin_enc.clone())];
        let param = if self.proto == 1 {
            let hash_enc = self.hash_enc(pin);
            extra.push((6, hash_enc.clone()));
            crypto::hmac_sha256(&self.auth_key, &new_pin_enc)
        } else {
            crypto::hmac_sha256(&self.auth_key, &new_pin_enc)
        };
        extra.insert(0, (4, self.trunc(&param)));
        let req = self.client_pin(0x03, &extra);
        let resp = va.ctap2(0x06, &req)?;
        assert_eq!(Value::parse(&resp), Value::Map(vec![]));
        Ok(())
    }

    pub fn change_pin<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        old_pin: &str,
        new_pin: &str,
    ) -> Result<(), HostError> {
        let new_pin_enc = self.encrypt_pin(new_pin);
        let old_hash_enc = self.hash_enc(old_pin);
        let mut buf = Vec::new();
        buf.extend_from_slice(&new_pin_enc);
        buf.extend_from_slice(&old_hash_enc);
        let param = crypto::hmac_sha256(&self.auth_key, &buf);
        let req = self.client_pin(
            0x04,
            &[(4, self.trunc(&param)), (5, new_pin_enc), (6, old_hash_enc)],
        );
        let resp = va.ctap2(0x06, &req)?;
        assert_eq!(Value::parse(&resp), Value::Map(vec![]));
        Ok(())
    }

    pub fn get_token<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        pin: &str,
    ) -> Result<(), HostError> {
        self.get_token_opt(va, pin, true)
    }

    /// `getPinToken` (0x05). `with_param = false` omits `pinUvAuthParam`, as a
    /// CTAP 2.1 platform does.
    pub fn get_token_opt<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        pin: &str,
        with_param: bool,
    ) -> Result<(), HostError> {
        let hash_enc = self.hash_enc(pin);
        let mut extra = vec![(6u64, hash_enc)];
        if with_param {
            let param = crypto::hmac_sha256(&self.auth_key, &extra[0].1);
            extra.insert(0, (4, self.trunc(&param)));
        }
        let req = self.client_pin(0x05, &extra);
        self.read_token(va, &req)
    }

    /// 0x09 getPinUvAuthTokenUsingPinWithPermissions.
    pub fn get_token_with_permissions<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        pin: &str,
        permissions: u32,
        rp_id: Option<&str>,
    ) -> Result<(), HostError> {
        self.get_token_with_permissions_opt(va, pin, permissions, rp_id, true)
    }

    pub fn get_token_with_permissions_opt<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        pin: &str,
        permissions: u32,
        rp_id: Option<&str>,
        with_param: bool,
    ) -> Result<(), HostError> {
        let hash_enc = self.hash_enc(pin);
        let param = with_param.then(|| {
            let mac = crypto::hmac_sha256(&self.auth_key, &hash_enc);
            self.trunc(&mac)
        });
        self.token_0x09(va, &hash_enc, param, permissions, rp_id)
    }

    pub fn token_0x09<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        hash_enc: &[u8],
        param: Option<Vec<u8>>,
        permissions: u32,
        rp_id: Option<&str>,
    ) -> Result<(), HostError> {
        let (x, y) = crypto::public_key_xy(&self.priv_key).unwrap();
        let req = encode(|w| {
            let n = 5 + usize::from(param.is_some()) + usize::from(rp_id.is_some()); // 1,2,3,6,9 (+4, +10)
            w.map(n)?;
            w.uint(1)?;
            w.uint(self.proto as u64)?;
            w.uint(2)?;
            w.uint(0x09)?;
            w.uint(3)?;
            cose_p256(w, -25, &x, &y)?;
            if let Some(p) = &param {
                w.uint(4)?;
                w.bytes(p)?;
            }
            w.uint(6)?;
            w.bytes(hash_enc)?;
            w.uint(9)?;
            w.uint(permissions as u64)?;
            if let Some(rp) = rp_id {
                w.uint(10)?;
                w.text(rp)?;
            }
            Ok(())
        });
        self.read_token(va, &req)
    }

    /// Send a token request and keep the decrypted pinUvAuthToken.
    pub fn read_token<S: Storage>(
        &mut self,
        va: &mut VirtualAuthenticator<S>,
        req: &[u8],
    ) -> Result<(), HostError> {
        let resp = va.ctap2(0x06, req)?;
        let v = Value::parse(&resp);
        let mut enc = v.at(2).as_bytes().unwrap().to_vec();
        assert_eq!(enc.len(), 32);
        crypto::aes256_cbc_decrypt_zero_iv(&self.enc_key, &mut enc).unwrap();
        let mut token = [0u8; 32];
        token.copy_from_slice(&enc);
        self.token = Some(token);
        Ok(())
    }

    pub fn pin_auth(&self, msg: &[u8]) -> (u8, Vec<u8>) {
        let token = self.token.expect("token acquired");
        let mac = crypto::hmac_sha256(&token, msg);
        (self.proto, self.trunc(&mac))
    }
}

pub fn setup_pin<S: Storage>(va: &mut VirtualAuthenticator<S>, proto: u8, pin: &str) -> PinClient {
    let mut client = PinClient::key_agreement(proto, 7);
    client.connect(va).unwrap();
    client.set_pin(va, pin).unwrap();
    client.get_token(va, pin).unwrap();
    client
}

pub fn get_pin_retries<S: Storage>(va: &mut VirtualAuthenticator<S>) -> u64 {
    let req = encode(|w| {
        w.map(2)?;
        w.uint(1)?;
        w.uint(2)?;
        w.uint(2)?;
        w.uint(1)?;
        Ok(())
    });
    Value::parse(&va.ctap2(0x06, &req).unwrap())
        .at(3)
        .as_u64()
        .unwrap()
}
