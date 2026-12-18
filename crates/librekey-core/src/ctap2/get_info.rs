//! authenticatorGetInfo (0x04).

use super::*;
use crate::authenticator::Authenticator;
use crate::cbor::Writer;
use crate::error::CtapResult;
use crate::platform::{Platform, TRANSPORT_BLE, TRANSPORT_NFC, TRANSPORT_USB};
use crate::storage::Storage;

#[inline(never)]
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

    // Only discoverable credentials occupy the MAX_CREDENTIALS resident table
    // slots (non-discoverable credentials are stateless, wrapped into their
    // credential ID), so free discoverable capacity is the free slot count.
    let remaining = crate::state::MAX_CREDENTIALS.saturating_sub(auth.state.cred_count);
    let mask = auth.platform.transport_mask();
    let mut transports = [""; 3];
    let mut transport_count = 0usize;
    if mask & TRANSPORT_USB != 0 {
        transports[transport_count] = "usb";
        transport_count += 1;
    }
    if mask & TRANSPORT_BLE != 0 {
        transports[transport_count] = "ble";
        transport_count += 1;
    }
    if mask & TRANSPORT_NFC != 0 {
        transports[transport_count] = "nfc";
        transport_count += 1;
    }
    if transport_count == 0 {
        transports[0] = "usb";
        transport_count = 1;
    }

    let mut w = Writer::new(out);
    // Static parts of the fixed-shape response are pre-encoded CBOR chunks.
    // This keeps the firmware-side encoder small (getInfo is answered over
    // every transport); the dynamic fields below are still encoded with the
    // typed writer. Tests decode the whole map, so drift in these bytes fails.
    w.raw(&[0xB1]).cbor()?; // map(17)
    // 1: versions
    w.raw(&[
        0x01, 0x82, 0x68, 0x46, 0x49, 0x44, 0x4F, 0x5F, 0x32, 0x5F, 0x31, 0x68, 0x46, 0x49, 0x44,
        0x4F, 0x5F, 0x32, 0x5F, 0x30,
    ])
    .cbor()?;
    // 2: extensions
    w.raw(&[
        0x02, 0x85, 0x6B, 0x63, 0x72, 0x65, 0x64, 0x50, 0x72, 0x6F, 0x74, 0x65, 0x63, 0x74, 0x6B,
        0x68, 0x6D, 0x61, 0x63, 0x2D, 0x73, 0x65, 0x63, 0x72, 0x65, 0x74, 0x68, 0x63, 0x72, 0x65,
        0x64, 0x42, 0x6C, 0x6F, 0x62, 0x6C, 0x6C, 0x61, 0x72, 0x67, 0x65, 0x42, 0x6C, 0x6F, 0x62,
        0x4B, 0x65, 0x79, 0x6C, 0x6D, 0x69, 0x6E, 0x50, 0x69, 0x6E, 0x4C, 0x65, 0x6E, 0x67, 0x74,
        0x68,
    ])
    .cbor()?;
    // 3: aaguid
    w.raw(&[
        0x03, 0x50, 0x6C, 0x69, 0x62, 0x72, 0x65, 0x6B, 0x65, 0x79, 0x20, 0x70, 0x61, 0x73, 0x73,
        0x6B, 0x65, 0x79,
    ])
    .cbor()?;

    // 4: options. Internal-PIN mode advertises uv=true and clientPin=false;
    // clientPIN mode advertises clientPin reflecting whether a PIN is set and
    // pinUvAuthToken for its permission-scoped tokens (subcommand 0x09).
    // Keys are written in the CTAP2 canonical order (CTAP 2.1 §6: lower major
    // type, shorter length, then byte-wise lexical order): rk, up, [uv], plat,
    // alwaysUv, authnrCfg, clientPin, largeBlobs, [pinUvAuthToken]. Chrome and
    // libfido2 reject the whole response when map keys are out of order.
    let internal = auth.state.uv_internal();
    w.uint(4).cbor()?;
    w.map(8).cbor()?;
    // Static option pairs are pre-encoded slices (no stack temporary).
    const RK_TRUE: &[u8] = &[0x62, b'r', b'k', 0xf5];
    const UP_TRUE: &[u8] = &[0x62, b'u', b'p', 0xf5];
    const PLAT_FALSE: &[u8] = &[0x64, b'p', b'l', b'a', b't', 0xf4];
    const K_CLIENT_PIN: &[u8] = &[0x69, b'c', b'l', b'i', b'e', b'n', b't', b'P', b'i', b'n'];
    const K_ALWAYS_UV: &[u8] = &[0x68, b'a', b'l', b'w', b'a', b'y', b's', b'U', b'v'];
    const K_AUTHNR_CFG: &[u8] = &[0x69, b'a', b'u', b't', b'h', b'n', b'r', b'C', b'f', b'g'];
    const K_LARGE_BLOBS: &[u8] = &[
        0x6A, b'l', b'a', b'r', b'g', b'e', b'B', b'l', b'o', b'b', b's',
    ];
    const UV_TRUE: &[u8] = &[0x62, b'u', b'v', 0xf5];
    const PIN_UV_AUTH_TOKEN_TRUE: &[u8] = &[
        0x6E, b'p', b'i', b'n', b'U', b'v', b'A', b'u', b't', b'h', b'T', b'o', b'k', b'e', b'n',
        0xf5,
    ];
    w.raw(RK_TRUE).cbor()?;
    w.raw(UP_TRUE).cbor()?;
    if internal {
        w.raw(UV_TRUE).cbor()?;
    }
    w.raw(PLAT_FALSE).cbor()?;
    w.raw(K_ALWAYS_UV).cbor()?;
    w.bool(auth.state.always_uv).cbor()?;
    // authenticatorConfig and largeBlobs need a pinUvAuthToken, which the host
    // cannot obtain in internal-PIN mode (clientPIN is not offered there), so
    // do not advertise them as usable.
    w.raw(K_AUTHNR_CFG).cbor()?;
    w.bool(!internal).cbor()?;
    w.raw(K_CLIENT_PIN).cbor()?;
    w.bool(if internal { false } else { auth.state.pin_set })
        .cbor()?;
    w.raw(K_LARGE_BLOBS).cbor()?;
    w.bool(!internal).cbor()?;
    if !internal {
        w.raw(PIN_UV_AUTH_TOKEN_TRUE).cbor()?;
    }

    // 5: maxMsgSize
    w.raw(&[0x05, 0x19, 0x04, 0x00]).cbor()?;
    // 6: pinUvAuthProtocols (prefer protocol 2)
    w.raw(&[0x06, 0x82, 0x02, 0x01]).cbor()?;
    // 7: maxCredentialCountInList
    w.raw(&[0x07, 16]).cbor()?;
    // 8: maxCredentialIdLength
    w.raw(&[0x08, 0x18, 0x91]).cbor()?;
    // 9: transports (from the board's actual transport mask)
    w.uint(9).cbor()?;
    w.array(transport_count).cbor()?;
    for t in &transports[..transport_count] {
        w.text(t).cbor()?;
    }
    // 10: algorithms (ES256). Entry keys in canonical order: "alg" (3 bytes)
    // sorts before "type" (4 bytes).
    w.raw(&[
        0x0A, 0x81, 0xA2, 0x63, 0x61, 0x6C, 0x67, 0x26, 0x64, 0x74, 0x79, 0x70, 0x65, 0x6A, 0x70,
        0x75, 0x62, 0x6C, 0x69, 0x63, 0x2D, 0x6B, 0x65, 0x79,
    ])
    .cbor()?;
    // 0x0B: maxSerializedLargeBlobArray
    w.raw(&[0x0B, 0x19, 0x04, 0x00]).cbor()?;
    // 0x0C: forcePINChange
    w.uint(0x0C).cbor()?;
    w.bool(auth.state.force_pin_change).cbor()?;
    // 0x0D: minPINLength (current minimum set by authenticatorConfig)
    w.uint(0x0D).cbor()?;
    w.uint(auth.state.min_pin_length as u64).cbor()?;
    // 0x0E: firmwareVersion
    w.raw(&[0x0E, 0x1A, 0x00, 0x01, 0x00, 0x00]).cbor()?;
    // 0x0F: maxCredBlobLength
    w.raw(&[0x0F, 0x18, 0x20]).cbor()?;
    // 0x10: maxRPIDsForSetMinPINLength
    w.raw(&[0x10, 0x02]).cbor()?;
    // 0x14: remainingDiscoverableCredentials. Key numbers 0x0C..0x14 follow
    // CTAP 2.1 Proposed Standard (2021-06-15): 0x13 is `certifications`,
    // which this device does not report.
    w.uint(0x14).cbor()?;
    w.uint(remaining as u64).cbor()?;

    Ok(w.len())
}
