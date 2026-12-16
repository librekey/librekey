//! authenticatorGetInfo (0x04).

use super::*;
use crate::authenticator::{Authenticator, MAX_MSG};
use crate::cbor::Writer;
use crate::error::CtapResult;
use crate::platform::Platform;
use crate::storage::Storage;

pub(crate) fn handle<S: Storage, P: Platform>(
    auth: &mut Authenticator<S, P>,
    data: &[u8],
    out: &mut [u8],
) -> CtapResult<usize> {
    // getInfo takes no parameters. Tolerate an empty map; anything else with
    // content is rejected as malformed.
    if !data.is_empty() {
        let it = MapIter::new(Reader::new(data))?;
        it.finish()?;
    }

    let resident = resident_count(&auth.state);
    let remaining = crate::state::MAX_CREDENTIALS.saturating_sub(resident);

    let mut w = Writer::new(out);
    w.map(17).cbor()?;

    // 1: versions
    w.uint(1).cbor()?;
    w.array(2).cbor()?;
    w.text("FIDO_2_1").cbor()?;
    w.text("FIDO_2_0").cbor()?;

    // 2: extensions
    w.uint(2).cbor()?;
    w.array(5).cbor()?;
    w.text("credProtect").cbor()?;
    w.text("hmac-secret").cbor()?;
    w.text("credBlob").cbor()?;
    w.text("largeBlobKey").cbor()?;
    w.text("minPinLength").cbor()?;

    // 3: aaguid
    w.uint(3).cbor()?;
    w.bytes(&AAGUID).cbor()?;

    // 4: options. Internal-PIN mode advertises uv=true and clientPin=false;
    // clientPIN mode advertises clientPin reflecting whether a PIN is set.
    let internal = auth.state.uv_internal();
    w.uint(4).cbor()?;
    w.map(if internal { 8 } else { 7 }).cbor()?;
    w.text("rk").cbor()?;
    w.bool(true).cbor()?;
    w.text("up").cbor()?;
    w.bool(true).cbor()?;
    w.text("plat").cbor()?;
    w.bool(false).cbor()?;
    w.text("clientPin").cbor()?;
    w.bool(if internal { false } else { auth.state.pin_set }).cbor()?;
    w.text("alwaysUv").cbor()?;
    w.bool(auth.state.always_uv).cbor()?;
    w.text("authnrCfg").cbor()?;
    w.bool(true).cbor()?;
    w.text("largeBlobs").cbor()?;
    w.bool(true).cbor()?;
    if internal {
        w.text("uv").cbor()?;
        w.bool(true).cbor()?;
    }

    // 5: maxMsgSize
    w.uint(5).cbor()?;
    w.uint(MAX_MSG as u64).cbor()?;

    // 6: pinUvAuthProtocols (prefer protocol 2)
    w.uint(6).cbor()?;
    w.array(2).cbor()?;
    w.uint(2).cbor()?;
    w.uint(1).cbor()?;

    // 7: maxCredentialCountInList
    w.uint(7).cbor()?;
    w.uint(MAX_CREDENTIAL_COUNT_IN_LIST as u64).cbor()?;

    // 8: maxCredentialIdLength
    w.uint(8).cbor()?;
    w.uint(crate::state::MAX_CRED_ID_LEN as u64).cbor()?;

    // 9: transports
    w.uint(9).cbor()?;
    w.array(1).cbor()?;
    w.text("usb").cbor()?;

    // 10: algorithms
    w.uint(10).cbor()?;
    w.array(1).cbor()?;
    w.map(2).cbor()?;
    w.text("type").cbor()?;
    w.text("public-key").cbor()?;
    w.text("alg").cbor()?;
    w.int(-7).cbor()?;

    // 0x0B: maxSerializedLargeBlobArray
    w.uint(0x0B).cbor()?;
    w.uint(crate::state::LARGE_BLOB_MAX_LEN as u64).cbor()?;

    // 0x0C: minPINLength (current minimum set by authenticatorConfig)
    w.uint(0x0C).cbor()?;
    w.uint(auth.state.min_pin_length as u64).cbor()?;

    // 0x0D: firmwareVersion
    w.uint(0x0D).cbor()?;
    w.uint(FIRMWARE_VERSION as u64).cbor()?;

    // 0x0E: forcePINChange
    w.uint(0x0E).cbor()?;
    w.bool(auth.state.force_pin_change).cbor()?;

    // 0x0F: maxCredBlobLength
    w.uint(0x0F).cbor()?;
    w.uint(crate::state::MAX_CRED_BLOB_LEN as u64).cbor()?;

    // 0x10: maxRPIDsForSetMinPINLength
    w.uint(0x10).cbor()?;
    w.uint(crate::state::MAX_MIN_PIN_LENGTH_RP_IDS as u64).cbor()?;

    // 0x13: remainingDiscoverableCredentials
    w.uint(0x13).cbor()?;
    w.uint(remaining as u64).cbor()?;

    Ok(w.len())
}