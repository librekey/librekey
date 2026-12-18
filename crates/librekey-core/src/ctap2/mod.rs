//! CTAP2 command layer.
//!
//! Each command handler parses the CBOR request from the CTAPHID message,
//! updates the authenticator state and writes the CBOR response into `out`
//! (the 0x00 status byte is prepended by the caller). Commands that need user
//! presence return [`Outcome::Pending`] and are finished later from
//! [`crate::Authenticator::tick`].

pub(crate) mod client_pin;
pub(crate) mod config;
pub(crate) mod get_assertion;
pub(crate) mod get_info;
pub(crate) mod large_blobs;
pub(crate) mod make_credential;

use crate::authenticator::{Authenticator, Operation, Origin, Outcome, Pending};
use crate::cbor::{self, Len, Reader};
use crate::error::{CtapError, CtapResult};
use crate::platform::Platform;
use crate::storage::Storage;

pub const CMD_MAKE_CREDENTIAL: u8 = 0x01;
pub const CMD_GET_ASSERTION: u8 = 0x02;
pub const CMD_GET_INFO: u8 = 0x04;
pub const CMD_CLIENT_PIN: u8 = 0x06;
pub const CMD_RESET: u8 = 0x07;
pub const CMD_GET_NEXT_ASSERTION: u8 = 0x08;
pub const CMD_LARGE_BLOBS: u8 = 0x0C;
pub const CMD_CONFIG: u8 = 0x0D;

/// AAGUID reported by getInfo. Placeholder for the open-source project; a
/// production product must register its own UUID with the FIDO Alliance.
pub const AAGUID: [u8; 16] = *b"librekey passkey";

/// Firmware version reported by getInfo (major << 16 | minor << 8 | patch).
pub const FIRMWARE_VERSION: u32 = 0x0001_0000;

/// Maximum number of credentials a platform should send in allowList/excludeList.
/// Single source for both the getInfo field and the parser limits.
pub const MAX_CREDENTIAL_COUNT_IN_LIST: u32 = 16;

/// Minimum PIN length in Unicode code points (canonical value lives beside the
/// PIN entry checks in `authenticator`).
pub const MIN_PIN_LENGTH: usize = crate::authenticator::MIN_PIN_LEN as usize;
/// Maximum PIN length in bytes (CTAP2 limit).
pub const MAX_PIN_BYTES: usize = crate::authenticator::MAX_PIN_LEN as usize;

/// Extension trait to convert CBOR writer results with `?`.
pub(crate) trait CborExt<T> {
    fn cbor(self) -> CtapResult<T>;
}

impl<T> CborExt<T> for Result<T, cbor::Error> {
    fn cbor(self) -> CtapResult<T> {
        self.map_err(cbor_err)
    }
}

pub(crate) fn cbor_err(e: cbor::Error) -> CtapError {
    match e {
        cbor::Error::TypeMismatch | cbor::Error::IndefiniteString => CtapError::CborUnexpectedType,
        _ => CtapError::InvalidCbor,
    }
}

/// Key of a CTAP2 request map. CTAP2 uses integer keys, but some parameters
/// (credential descriptors, COSE keys) use text keys.
pub(crate) enum Key<'a> {
    Int(i64),
    Text(&'a str),
    /// Non-int/non-text key: value has been skipped by the iterator.
    Other,
}

/// Iterator over the entries of a CBOR map. Every call to [`Self::next_key`]
/// must be followed by reading or skipping the value (the iterator will skip
/// any values left over in [`Self::finish`]).
pub(crate) struct MapIter<'a> {
    pub r: Reader<'a>,
    remaining: Option<usize>,
}

impl<'a> MapIter<'a> {
    pub fn new(mut r: Reader<'a>) -> CtapResult<Self> {
        let len = r.read_map_len().map_err(cbor_err)?;
        Ok(Self {
            remaining: match len {
                Len::Def(n) => Some(n),
                Len::Indef => None,
            },
            r,
        })
    }

    pub fn next_key(&mut self) -> CtapResult<Option<Key<'a>>> {
        if self.remaining == Some(0) {
            return Ok(None);
        }
        if self.remaining.is_none() {
            if self.r.is_break() {
                self.r.read_break().map_err(cbor_err)?;
                return Ok(None);
            }
        } else if let Some(n) = self.remaining.as_mut() {
            *n -= 1;
        }
        let t = self.r.peek_type().map_err(cbor_err)?;
        let key = match (t.major, t.indef) {
            (0, false) | (1, false) => Key::Int(self.r.read_int().map_err(cbor_err)?),
            (3, false) => Key::Text(self.r.read_text().map_err(cbor_err)?),
            _ => {
                self.r.skip().map_err(cbor_err)?;
                Key::Other
            }
        };
        Ok(Some(key))
    }

    pub fn skip_value(&mut self) -> CtapResult<()> {
        self.r.skip().map_err(cbor_err)
    }

    /// Consume any remaining entries (skipping their values) and return the
    /// underlying reader positioned after the map.
    pub fn finish(mut self) -> CtapResult<Reader<'a>> {
        while self.next_key()?.is_some() {
            self.r.skip().map_err(cbor_err)?;
        }
        Ok(self.r)
    }
}

/// Read an optional text field, copying it into a fixed buffer truncated on a
/// UTF-8 character boundary. Returns the length. Used for user names.
pub(crate) fn copy_text_truncated(s: &str, out: &mut [u8]) -> usize {
    if s.len() <= out.len() {
        out[..s.len()].copy_from_slice(s.as_bytes());
        return s.len();
    }
    let mut end = out.len();
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    out[..end].copy_from_slice(&s.as_bytes()[..end]);
    end
}

/// Read a boolean extension input such as `"hmac-secret": true`. A number or
/// other simple value that is not a boolean is a type error; a string or a
/// container means the extension was not requested.
pub(crate) fn read_ext_bool(r: &mut Reader<'_>) -> CtapResult<bool> {
    let t = r.peek_type().map_err(cbor_err)?;
    if t.is_int() || t.is_simple() {
        r.read_bool().map_err(cbor_err)
    } else {
        r.skip().map_err(cbor_err)?;
        Ok(false)
    }
}

/// Parse a COSE_Key with EC2 / P-256 public key and return (x, y).
pub(crate) fn parse_cose_p256_public(r: &mut Reader<'_>) -> CtapResult<([u8; 32], [u8; 32])> {
    let mut it = MapIter::new(*r)?;
    let mut kty: Option<i64> = None;
    let mut crv: Option<i64> = None;
    let mut x: Option<[u8; 32]> = None;
    let mut y: Option<[u8; 32]> = None;
    while let Some(k) = it.next_key()? {
        match k {
            Key::Int(1) => kty = Some(it.r.read_int().map_err(cbor_err)?),
            Key::Int(-1) => crv = Some(it.r.read_int().map_err(cbor_err)?),
            Key::Int(k @ (-2 | -3)) => {
                let b = it.r.read_bytes().map_err(cbor_err)?;
                if b.len() != 32 {
                    return Err(CtapError::InvalidParameter);
                }
                let mut v = [0u8; 32];
                v.copy_from_slice(b);
                if k == -2 {
                    x = Some(v);
                } else {
                    y = Some(v);
                }
            }
            _ => it.skip_value()?,
        }
    }
    *r = it.finish()?;
    if kty != Some(2) || crv != Some(1) {
        return Err(CtapError::InvalidParameter);
    }
    match (x, y) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err(CtapError::MissingParameter),
    }
}

/// Encode an EC2 / P-256 COSE key with the given `alg` (-7 ES256 or -25 ECDH-ES+HKDF-256).
pub(crate) fn write_cose_p256_key(
    w: &mut cbor::Writer<'_>,
    alg: i64,
    x: &[u8; 32],
    y: &[u8; 32],
) -> Result<(), cbor::Error> {
    w.map(5)?;
    w.int(1)?;
    w.int(2)?; // kty: EC2
    w.int(3)?;
    w.int(alg)?;
    w.int(-1)?;
    w.int(1)?; // crv: P-256
    w.int(-2)?;
    w.bytes(x)?;
    w.int(-3)?;
    w.bytes(y)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Dispatch
// ---------------------------------------------------------------------------

impl<S: Storage, P: Platform> Authenticator<S, P> {
    /// Execute one authenticated CTAP2 command. Returns the response bytes
    /// (starting with the 0x00 status byte) or `None` if the command is
    /// deferred until user presence is confirmed.
    pub(crate) fn dispatch_ctap2(
        &mut self,
        origin: Origin,
        cmd: u8,
        data: &[u8],
        out: &mut [u8],
        now_ms: u64,
    ) -> CtapResult<Option<usize>> {
        if self.pending.is_some() {
            return Err(CtapError::OperationPending);
        }
        // A corrupt snapshot locks everything except getInfo and a reset,
        // which is the only operation allowed to overwrite the stored bytes.
        if self.state_corrupt && !matches!(cmd, CMD_GET_INFO | CMD_RESET) {
            return Err(CtapError::Processing);
        }
        // Only getNextAssertion continues an assertion sequence.
        if cmd != CMD_GET_NEXT_ASSERTION {
            self.last_assertion = None;
        }
        // Handlers write the CBOR response at out[1..]; out[0] is the status byte.
        let body = &mut out[1..];
        let outcome = match cmd {
            CMD_GET_INFO => Outcome::Done(get_info::handle(self, data, body)?),
            CMD_MAKE_CREDENTIAL => make_credential::start(self, origin, data, body, now_ms)?,
            CMD_GET_ASSERTION => get_assertion::start(self, origin, data, body, now_ms)?,
            CMD_GET_NEXT_ASSERTION => Outcome::Done(get_assertion::next_assertion(
                self, origin, now_ms, data, body,
            )?),
            CMD_CLIENT_PIN => Outcome::Done(client_pin::handle(self, data, body, now_ms)?),
            CMD_RESET => {
                self.start_reset(origin, now_ms)?;
                Outcome::Pending
            }
            CMD_LARGE_BLOBS => {
                Outcome::Done(large_blobs::handle(self, origin, data, body, now_ms)?)
            }
            CMD_CONFIG => Outcome::Done(config::handle(self, data, body, now_ms)?),
            _ => return Err(CtapError::InvalidCommand),
        };
        match outcome {
            Outcome::Done(n) => {
                out[0] = CtapError::Success.code();
                Ok(Some(1 + n))
            }
            Outcome::Pending => Ok(None),
        }
    }

    /// A reset wipes everything, so on a display-less board it is only
    /// accepted right after power-up: the user who just plugged the device in
    /// is the one who can have meant it (CTAP 2.1 §6.6).
    fn start_reset(&mut self, origin: Origin, now_ms: u64) -> CtapResult<()> {
        let since_power_up = self
            .power_up_ms
            .map_or(0, |boot| now_ms.saturating_sub(boot));
        if !self.platform.has_display() && since_power_up >= crate::authenticator::RESET_WINDOW_MS {
            return Err(CtapError::NotAllowed);
        }
        let pending = Pending::Reset {
            origin,
            deadline_ms: now_ms + crate::authenticator::UP_TIMEOUT_MS,
            last_keepalive_ms: now_ms,
        };
        self.enter_touch(pending, Operation::Reset, None, None, origin.transport());
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// getInfo helpers shared with tests
// ---------------------------------------------------------------------------
