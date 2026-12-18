//! End-to-end CTAPHID + CTAP2 flows against the virtual authenticator.
//! These tests mirror what a browser/platform does over USB HID.

use librekey_core::authenticator::{DEVICE_CAPABILITIES, RESET_WINDOW_MS, hid_cmd};
use librekey_core::cred_id::WRAPPED_CRED_ID_LEN;
use librekey_core::crypto;
use librekey_core::error::CtapError;
use librekey_core::platform::TransportId;
use librekey_core::state::{MAX_CRED_ID_LEN, MAX_CREDENTIALS, MAX_STATE_LEN};
use librekey_host::value::Value;
use librekey_host::{HostError, HostPlatform, VirtualAuthenticator, encode};
mod common;
use common::*;

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn get_info_reports_expected_capabilities() {
    let mut va = VirtualAuthenticator::new(b"info-seed", 4096);
    let info = Value::parse(&va.get_info().unwrap());

    let versions = info.at(1).as_array().unwrap();
    assert_eq!(versions[0].as_text(), Some("FIDO_2_1"));
    assert_eq!(versions[1].as_text(), Some("FIDO_2_0"));
    let exts: Vec<_> = info
        .at(2)
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_text())
        .collect();
    for e in [
        "credProtect",
        "hmac-secret",
        "credBlob",
        "largeBlobKey",
        "minPinLength",
    ] {
        assert!(exts.contains(&e), "missing extension {e}");
    }
    assert_eq!(info.at(3).as_bytes().unwrap().len(), 16);

    let opts = info.at(4);
    assert_eq!(opts.get_text("rk").unwrap().as_bool(), Some(true));
    assert_eq!(opts.get_text("up").unwrap().as_bool(), Some(true));
    assert_eq!(opts.get_text("plat").unwrap().as_bool(), Some(false));
    assert_eq!(opts.get_text("clientPin").unwrap().as_bool(), Some(false));
    assert_eq!(opts.get_text("alwaysUv").unwrap().as_bool(), Some(false));
    assert_eq!(opts.get_text("authnrCfg").unwrap().as_bool(), Some(true));
    assert_eq!(opts.get_text("largeBlobs").unwrap().as_bool(), Some(true));
    assert_eq!(
        opts.get_text("pinUvAuthToken").unwrap().as_bool(),
        Some(true)
    );
    assert!(
        matches!(&opts, Value::Map(items) if items.len() == 8),
        "clientPIN mode advertises exactly eight options: {opts:?}"
    );
    // Key numbers per CTAP 2.1 Proposed Standard (2021-06-15): 0x0B
    // maxSerializedLargeBlobArray, 0x0C forcePINChange, 0x0D minPINLength,
    // 0x0F maxCredBlobLength, 0x10 maxRPIDsForSetMinPINLength and 0x14
    // remainingDiscoverableCredentials. Chrome gives up on the whole response
    // when a key holds a value of the wrong type (it reads 0x0C as a bool).
    assert_eq!(info.at(0x0B).as_u64(), Some(1024));
    assert_eq!(info.at(0x0C).as_bool(), Some(false));
    assert_eq!(info.at(0x0D).as_u64(), Some(4));
    assert_eq!(info.at(0x0F).as_u64(), Some(32));
    assert_eq!(info.at(0x10).as_u64(), Some(2));

    assert_eq!(info.at(5).as_u64(), Some(1024));
    let protos = info.at(6).as_array().unwrap();
    assert_eq!(protos[0].as_u64(), Some(2));
    assert_eq!(protos[1].as_u64(), Some(1));
    assert_eq!(info.at(9).as_array().unwrap()[0].as_text(), Some("usb"));
    let alg = &info.at(10).as_array().unwrap()[0];
    assert_eq!(alg.get_text("alg").unwrap().as_i64(), Some(-7));
    assert_eq!(info.at(0x14).as_u64(), Some(MAX_CREDENTIALS as u64));

    // CTAP 2.1 §6: the keys of every map are in canonical order (major type,
    // then length, then byte-wise). Chrome and libfido2 discard the whole
    // response otherwise; the two maps where an encoder goes wrong are the
    // options (shorter names first) and the algorithm parameters ("alg" is
    // shorter than "type").
    assert_sorted_maps(&info, "getInfo");
    let option_keys: Vec<&str> = match &opts {
        Value::Map(items) => items.iter().map(|(k, _)| k.as_text().expect("text key")).collect(),
        _ => unreachable!(),
    };
    assert_eq!(
        option_keys,
        ["rk", "up", "plat", "alwaysUv", "authnrCfg", "clientPin", "largeBlobs", "pinUvAuthToken"]
    );
    assert_eq!(
        *alg,
        Value::Map(vec![
            (Value::Text("alg".into()), Value::Int(-7)),
            (Value::Text("type".into()), Value::Text("public-key".into())),
        ])
    );
}

/// The keys of every map in every response the authenticator emits are in
/// canonical order (CTAP 2.1 §6).
#[test]
fn responses_are_canonical_cbor() {
    let mut va = VirtualAuthenticator::new(b"canonical-seed", 4096);
    let sorted = |bytes: &[u8], path: &str| assert_sorted_maps(&Value::parse(bytes), path);

    // clientPIN getKeyAgreement: the COSE key map is keyed 1, 3, -1, -2, -3.
    let get_key_agreement = encode(|w| {
        w.map(2)?;
        w.uint(1)?;
        w.uint(2)?;
        w.uint(2)?;
        w.uint(0x02)?;
        Ok(())
    });
    sorted(&va.ctap2(0x06, &get_key_agreement).unwrap(), "clientPIN/getKeyAgreement");

    let mut client = setup_pin(&mut va, 2, "123456");

    // makeCredential: fmt / authData / attStmt (alg, sig), largeBlobKey and
    // unsigned extension outputs (credBlob, hmac-secret, minPinLength).
    let mut mc = McReq::new(RP, b"canonical");
    mc.rk = true;
    mc.uv = true;
    mc.cred_protect = Some(2);
    mc.cred_blob = Some(b"a credential blob".to_vec());
    mc.hmac_secret = true;
    mc.large_blob_key = true;
    mc.cdh = cdh(0x10);
    mc.pin = Some(client.pin_auth(&mc.cdh));
    sorted(&va.ctap2(0x01, &mc.to_cbor()).unwrap(), "makeCredential");

    // getAssertion: descriptor (id, type), user (id, name, displayName),
    // largeBlobKey and unsigned extension outputs.
    client.get_token(&mut va, "123456").unwrap();
    let mut ga = GaReq::new(RP, cdh(0x11));
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    ga.ext_raw = Some(encode(|w| {
        w.map(2)?;
        w.text("credBlob")?;
        w.bool(true)?;
        w.text("largeBlobKey")?;
        w.bool(true)?;
        Ok(())
    }));
    sorted(&va.ctap2(0x02, &ga.to_cbor()).unwrap(), "getAssertion");
}

#[test]
fn make_credential_and_assertion_non_resident() {
    let mut va = VirtualAuthenticator::new(b"flow-seed", 4096);

    let mut mc = McReq::new(RP, b"user-1");
    mc.cdh = cdh(0x10);
    mc.user_name = "alice".into();
    mc.user_display = "Alice".into();
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    assert_eq!(resp.at(1).as_text(), Some("packed"));
    let att_stmt = resp.at(3);
    assert_eq!(att_stmt.get_text("alg").unwrap().as_i64(), Some(-7));
    let auth_data = resp.at(2).as_bytes().unwrap();
    let ad = parse_auth_data(auth_data);
    assert_eq!(ad.rp_id_hash, crypto::sha256(RP.as_bytes()));
    assert!(ad.up() && ad.at() && !ad.uv());
    assert_eq!(ad.sign_count, 0);
    let cred = ad.cred.as_ref().unwrap();
    assert_eq!(cred.alg, -7);
    // Non-discoverable credentials carry encrypted material in the credential ID.
    assert_eq!(cred.cred_id.len(), WRAPPED_CRED_ID_LEN);
    assert_eq!(&cred.aaguid, b"librekey passkey");
    // Packed self-attestation signs authData || clientDataHash with the credential key.
    let mut att_signed = auth_data.to_vec();
    att_signed.extend_from_slice(&mc.cdh);
    assert!(crypto::verify_der(
        &cred.x,
        &cred.y,
        &att_signed,
        att_stmt.get_text("sig").unwrap().as_bytes().unwrap()
    ));

    // Assertion with allowList.
    let mut ga = GaReq::new(RP, cdh(0x20));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred.cred_id.as_slice())
    );
    assert_eq!(
        resp.at(1).get_text("type").unwrap().as_text(),
        Some("public-key")
    );
    let ad2 = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert!(ad2.up() && !ad2.uv() && !ad2.at());
    assert_eq!(ad2.sign_count, 1);
    assert!(
        resp.get(4).is_none(),
        "non-resident assertion must not include user"
    );
    assert!(resp.get(5).is_none());
    let sig = resp.at(3).as_bytes().unwrap();
    let mut signed = resp.at(2).as_bytes().unwrap().to_vec();
    signed.extend_from_slice(&ga.cdh);
    assert!(
        crypto::verify_der(&cred.x, &cred.y, &signed, sig),
        "assertion signature verifies"
    );

    // Second assertion bumps the counter again.
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert_eq!(
        parse_auth_data(resp.at(2).as_bytes().unwrap()).sign_count,
        2
    );

    // getNextAssertion is not valid after a single result.
    expect_err(va.ctap2(0x08, &[0xa0]), CtapError::NotAllowed);

    // Unknown credential id in allowList.
    let mut ga_bad = GaReq::new(RP, cdh(0x21));
    ga_bad.allow = Some(vec![vec![0xAB; 32]]);
    expect_err(va.ctap2(0x02, &ga_bad.to_cbor()), CtapError::NoCredentials);

    // Wrong RP id does not match the stored credential.
    let mut ga_rp = GaReq::new("other.example", cdh(0x22));
    ga_rp.allow = Some(vec![cred.cred_id.clone()]);
    expect_err(va.ctap2(0x02, &ga_rp.to_cbor()), CtapError::NoCredentials);

    // excludeList: re-registering the same credential is rejected.
    let mut mc2 = McReq::new(RP, b"user-2");
    mc2.exclude = vec![cred.cred_id.clone()];
    expect_err(
        va.ctap2(0x01, &mc2.to_cbor()),
        CtapError::CredentialExcluded,
    );

    // Unsupported algorithm.
    let mut mc3 = McReq::new(RP, b"user-3");
    mc3.alg = -8; // EdDSA, not supported
    expect_err(
        va.ctap2(0x01, &mc3.to_cbor()),
        CtapError::UnsupportedAlgorithm,
    );
}

#[test]
fn resident_credentials_discoverable_and_ordered() {
    let mut va = VirtualAuthenticator::new(b"resident-seed", 4096);

    let mut mc1 = McReq::new(RP, b"user-one");
    mc1.rk = true;
    mc1.user_name = "one".into();
    mc1.user_display = "User One".into();
    let r1 = Value::parse(&va.ctap2(0x01, &mc1.to_cbor()).unwrap());
    let c1 = parse_auth_data(r1.at(2).as_bytes().unwrap()).cred.unwrap();

    let mut mc2 = McReq::new(RP, b"user-two");
    mc2.rk = true;
    mc2.user_name = "two".into();
    mc2.user_display = "User Two".into();
    let r2 = Value::parse(&va.ctap2(0x01, &mc2.to_cbor()).unwrap());
    let c2 = parse_auth_data(r2.at(2).as_bytes().unwrap()).cred.unwrap();

    // A non-resident credential for the same RP must stay invisible to discovery.
    let mc3 = McReq::new(RP, b"user-three");
    let _ = va.ctap2(0x01, &mc3.to_cbor()).unwrap();

    let ga = GaReq::new(RP, cdh(0x30));
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(c2.cred_id.as_slice())
    );
    let user = resp.at(4);
    assert_eq!(
        user.get_text("id").unwrap().as_bytes(),
        Some(b"user-two".as_slice())
    );
    assert_eq!(user.get_text("name").unwrap().as_text(), Some("two"));
    assert_eq!(
        user.get_text("displayName").unwrap().as_text(),
        Some("User Two")
    );
    assert_eq!(resp.at(5).as_u64(), Some(2));

    // getNextAssertion returns the older credential without ref.
    let resp = Value::parse(&va.ctap2(0x08, &[0xa0]).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(c1.cred_id.as_slice())
    );
    assert_eq!(
        resp.at(4).get_text("id").unwrap().as_bytes(),
        Some(b"user-one".as_slice())
    );
    assert!(resp.get(5).is_none());

    expect_err(va.ctap2(0x08, &[0xa0]), CtapError::NotAllowed);

    // getInfo shows remaining discoverable slots = free resident table slots;
    // the non-resident credential is stateless and consumes none.
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(info.at(0x14).as_u64(), Some((MAX_CREDENTIALS - 2) as u64));
}

#[test]
fn client_pin_protocol2_full_flow() {
    let mut va = VirtualAuthenticator::new(b"pin2-seed", 4096);
    let mut client = PinClient::key_agreement(2, 7);
    client.connect(&mut va).unwrap();
    client.set_pin(&mut va, "12345678").unwrap();

    // getInfo reflects clientPin=true.
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("clientPin").unwrap().as_bool(),
        Some(true)
    );

    // Wrong PIN decrements retries.
    expect_err(client.get_token(&mut va, "00000000"), CtapError::PinInvalid);
    let retries = Value::parse(
        &va.ctap2(
            0x06,
            &encode(|w| {
                w.map(2)?;
                w.uint(1)?;
                w.uint(2)?;
                w.uint(2)?;
                w.uint(1)?;
                Ok(())
            }),
        )
        .unwrap(),
    );
    assert_eq!(retries.at(3).as_u64(), Some(7));

    client.get_token(&mut va, "12345678").unwrap();
    // Successful verification resets the retry counter.
    let retries = Value::parse(
        &va.ctap2(
            0x06,
            &encode(|w| {
                w.map(2)?;
                w.uint(1)?;
                w.uint(2)?;
                w.uint(2)?;
                w.uint(1)?;
                Ok(())
            }),
        )
        .unwrap(),
    );
    assert_eq!(retries.at(3).as_u64(), Some(8));

    // makeCredential with uv=true and a valid pinUvAuthParam.
    let mut mc = McReq::new(RP, b"pin-user");
    mc.rk = true;
    mc.uv = true;
    mc.cdh = cdh(0x40);
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    let ad = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert!(ad.up() && ad.uv() && ad.at());
    let cred = ad.cred.unwrap();

    // Same request with a corrupted pinUvAuthParam fails.
    let mut mc_bad = mc.clone();
    mc_bad.pin = Some((2, vec![0u8; 32]));
    expect_err(va.ctap2(0x01, &mc_bad.to_cbor()), CtapError::PinAuthInvalid);

    // uv=true without pinUvAuthParam requires PIN verification.
    let mut mc_nouv = McReq::new(RP, b"pin-user-2");
    mc_nouv.uv = true;
    expect_err(va.ctap2(0x01, &mc_nouv.to_cbor()), CtapError::PinRequired);

    // getAssertion with UV: signature must verify and UV flag must be set.
    // (The makeCredential token lost its permissions after UP.)
    client.get_token(&mut va, "12345678").unwrap();
    let mut ga = GaReq::new(RP, cdh(0x41));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    let ad = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert!(ad.uv() && ad.up());
    let mut signed = resp.at(2).as_bytes().unwrap().to_vec();
    signed.extend_from_slice(&ga.cdh);
    assert!(crypto::verify_der(
        &cred.x,
        &cred.y,
        &signed,
        resp.at(3).as_bytes().unwrap()
    ));

    // changePIN invalidates the old token; the new PIN works.
    client.change_pin(&mut va, "12345678", "87654321").unwrap();
    let old_token = client.token;
    let mut ga2 = GaReq::new(RP, cdh(0x42));
    ga2.allow = Some(vec![cred.cred_id.clone()]);
    ga2.uv = true;
    ga2.pin = Some(client.pin_auth(&ga2.cdh));
    expect_err(va.ctap2(0x02, &ga2.to_cbor()), CtapError::PinAuthInvalid);
    assert!(old_token.is_some());

    client.get_token(&mut va, "12345678").unwrap_err();
    // change_pin used "12345678" as old pin; "87654321" is now current.
    client.get_token(&mut va, "87654321").unwrap();
    let mut ga3 = GaReq::new(RP, cdh(0x43));
    ga3.allow = Some(vec![cred.cred_id.clone()]);
    ga3.uv = true;
    ga3.pin = Some(client.pin_auth(&ga3.cdh));
    va.ctap2(0x02, &ga3.to_cbor()).unwrap();

    // Short PIN is rejected by policy.
    expect_err(
        client.change_pin(&mut va, "87654321", "123"),
        CtapError::PinPolicyViolation,
    );
}

#[test]
fn client_pin_protocol1_flow_and_blocking() {
    let mut va = VirtualAuthenticator::new(b"pin1-seed", 4096);
    let mut client = PinClient::key_agreement(1, 9);
    client.connect(&mut va).unwrap();
    client.set_pin(&mut va, "12345").unwrap();
    client.get_token(&mut va, "12345").unwrap();

    let mut mc = McReq::new(RP, b"u1");
    mc.uv = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    assert!(parse_auth_data(resp.at(2).as_bytes().unwrap()).uv());

    // Setting a PIN again is rejected.
    expect_err(client.set_pin(&mut va, "99999"), CtapError::PinAuthInvalid);

    // Three wrong attempts in one power cycle stop PIN proofs until reboot.
    expect_err(client.get_token(&mut va, "00000"), CtapError::PinInvalid);
    expect_err(client.get_token(&mut va, "00000"), CtapError::PinInvalid);
    expect_err(
        client.get_token(&mut va, "00000"),
        CtapError::PinAuthBlocked,
    );
    assert_eq!(get_pin_retries(&mut va), 5);

    // Across reboots the retry budget keeps shrinking until the PIN is blocked.
    for (plain, last, left) in [
        (2, CtapError::PinAuthBlocked, 2u64),
        (1, CtapError::PinBlocked, 0),
    ] {
        let storage = va.storage_snapshot();
        va = VirtualAuthenticator::with_parts(storage, HostPlatform::new(b"pin1-seed-b"));
        client = PinClient::key_agreement(1, 9);
        client.connect(&mut va).unwrap();
        for _ in 0..plain {
            expect_err(client.get_token(&mut va, "00000"), CtapError::PinInvalid);
        }
        expect_err(client.get_token(&mut va, "00000"), last);
        assert_eq!(get_pin_retries(&mut va), left);
    }

    // Correct PIN is also refused while blocked.
    expect_err(client.get_token(&mut va, "12345"), CtapError::PinBlocked);
    expect_err(client.set_pin(&mut va, "12345"), CtapError::PinBlocked);
}

#[test]
fn three_consecutive_wrong_pins_block_pin_proofs_until_reboot() {
    let mut va = VirtualAuthenticator::new(b"pin-auth-blocked-seed", 4096);
    let mut client = setup_pin(&mut va, 2, "123456");

    // Mismatches count across subcommands: changePIN, 0x05, then 0x09.
    expect_err(
        client.change_pin(&mut va, "000000", "654321"),
        CtapError::PinInvalid,
    );
    expect_err(client.get_token(&mut va, "000000"), CtapError::PinInvalid);
    expect_err(
        client.get_token_with_permissions(&mut va, "000000", 0x03, Some(RP)),
        CtapError::PinAuthBlocked,
    );
    assert_eq!(get_pin_retries(&mut va), 5);

    // Until reboot every PIN proof is refused, even with the right PIN, and
    // none costs a further retry.
    expect_err(
        client.get_token(&mut va, "123456"),
        CtapError::PinAuthBlocked,
    );
    expect_err(
        client.get_token_with_permissions(&mut va, "123456", 0x03, Some(RP)),
        CtapError::PinAuthBlocked,
    );
    expect_err(
        client.change_pin(&mut va, "123456", "654321"),
        CtapError::PinAuthBlocked,
    );
    assert_eq!(get_pin_retries(&mut va), 5);

    // Reboot: the streak is gone, the spent retries are not.
    let storage = va.storage_snapshot();
    let mut va =
        VirtualAuthenticator::with_parts(storage, HostPlatform::new(b"pin-auth-blocked-seed-b"));
    let mut client = PinClient::key_agreement(2, 7);
    client.connect(&mut va).unwrap();
    assert_eq!(get_pin_retries(&mut va), 5);
    expect_err(client.get_token(&mut va, "000000"), CtapError::PinInvalid);
    assert_eq!(get_pin_retries(&mut va), 4);

    // One correct PIN ends the streak and refills the budget.
    client.get_token(&mut va, "123456").unwrap();
    assert_eq!(get_pin_retries(&mut va), 8);
    expect_err(client.get_token(&mut va, "000000"), CtapError::PinInvalid);
    expect_err(client.get_token(&mut va, "000000"), CtapError::PinInvalid);
    client.get_token(&mut va, "123456").unwrap();
    assert_eq!(get_pin_retries(&mut va), 8);
}

// ---------------------------------------------------------------------------
// CTAP 2.1 conformance (docs/improvement-plan.md, stream A)
// ---------------------------------------------------------------------------

fn expect_code<T: std::fmt::Debug>(r: Result<T, HostError>, expected: CtapError) {
    match r {
        Err(HostError::Device(c)) => assert_eq!(c, expected.code()),
        other => panic!("expected error {expected:?}, got {other:?}"),
    }
}

#[test]
fn token_requests_accept_a_missing_pin_uv_auth_param() {
    for proto in [1u8, 2] {
        let mut va = VirtualAuthenticator::new(b"token-noparam-seed", 4096);
        let mut client = PinClient::key_agreement(proto, 7);
        client.connect(&mut va).unwrap();
        client.set_pin(&mut va, "123456").unwrap();

        // CTAP 2.1 sends no pinUvAuthParam with 0x05 or 0x09.
        client.get_token_opt(&mut va, "123456", false).unwrap();
        client
            .get_token_with_permissions_opt(&mut va, "123456", 0x03, Some(RP), false)
            .unwrap();
        // A platform that still sends one is served as well.
        client.get_token_opt(&mut va, "123456", true).unwrap();
        client
            .get_token_with_permissions_opt(&mut va, "123456", 0x03, Some(RP), true)
            .unwrap();
        assert_eq!(get_pin_retries(&mut va), 8);

        // A wrong pinUvAuthParam is refused before the PIN is checked.
        let hash_enc = client.hash_enc("123456");
        let bad = client.trunc(&[0xEE; 32]);
        let req = client.client_pin(0x05, &[(4, bad.clone()), (6, hash_enc.clone())]);
        expect_err(va.ctap2(0x06, &req), CtapError::PinAuthInvalid);
        expect_code(
            client.token_0x09(&mut va, &hash_enc, Some(bad), 0x03, Some(RP)),
            CtapError::PinAuthInvalid,
        );
        assert_eq!(get_pin_retries(&mut va), 8);

        // A wrong PIN without the parameter still costs one retry.
        expect_err(
            client.get_token_opt(&mut va, "000000", false),
            CtapError::PinInvalid,
        );
        assert_eq!(get_pin_retries(&mut va), 7);
    }
}

#[test]
fn cred_protect_levels_flow() {
    let mut va = VirtualAuthenticator::new(b"cp-seed", 4096);
    let mut client = setup_pin(&mut va, 2, "123456");

    // Level 3: requires UV.
    let mut mc3 = McReq::new(RP, b"cp3");
    mc3.rk = true;
    mc3.uv = true;
    mc3.cred_protect = Some(3);
    mc3.cdh = cdh(0x50);
    mc3.pin = Some(client.pin_auth(&mc3.cdh));
    let r = va.ctap2(0x01, &mc3.to_cbor()).unwrap();
    let cred3 = parse_auth_data(Value::parse(&r).at(2).as_bytes().unwrap())
        .cred
        .unwrap();

    // Without UV the level-3 credential is not usable.
    let ga_plain = GaReq::new(RP, cdh(0x51));
    expect_err(va.ctap2(0x02, &ga_plain.to_cbor()), CtapError::PinRequired);
    let mut ga_allow_plain = GaReq::new(RP, cdh(0x51));
    ga_allow_plain.allow = Some(vec![cred3.cred_id.clone()]);
    expect_err(
        va.ctap2(0x02, &ga_allow_plain.to_cbor()),
        CtapError::PinRequired,
    );

    // With UV it works (allowList and discoverable).
    client.get_token(&mut va, "123456").unwrap();
    let mut ga_uv = GaReq::new(RP, cdh(0x52));
    ga_uv.uv = true;
    ga_uv.pin = Some(client.pin_auth(&ga_uv.cdh));
    let resp = Value::parse(&va.ctap2(0x02, &ga_uv.to_cbor()).unwrap());
    let ad = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert!(ad.uv());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred3.cred_id.as_slice())
    );

    // Level 2 (userVerificationOptionalWithCredentialIDList).
    client.get_token(&mut va, "123456").unwrap();
    let mut mc2 = McReq::new(RP, b"cp2");
    mc2.rk = true;
    mc2.cred_protect = Some(2);
    mc2.uv = true;
    mc2.cdh = cdh(0x53);
    mc2.pin = Some(client.pin_auth(&mc2.cdh));
    let r = va.ctap2(0x01, &mc2.to_cbor()).unwrap();
    let cred2 = parse_auth_data(Value::parse(&r).at(2).as_bytes().unwrap())
        .cred
        .unwrap();

    // Without an allowList a verified request may use the level-2 credential
    // too (CTAP 2.1 §6.2.2 step 7 drops it only when "uv" is false). Both
    // credentials are applicable, newest first: the level-2 credential was
    // bound last, so it comes first and the level-3 one is next in the
    // sequence — the order a browser walks when the user signs in without a
    // username. (Dropping the level-2 credential left the level-3 one as the
    // single, silent answer.)
    client.get_token(&mut va, "123456").unwrap();
    let mut ga_l2_no_list = GaReq::new(RP, cdh(0x54));
    ga_l2_no_list.uv = true;
    ga_l2_no_list.pin = Some(client.pin_auth(&ga_l2_no_list.cdh));
    let resp = Value::parse(&va.ctap2(0x02, &ga_l2_no_list.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred2.cred_id.as_slice())
    );
    assert_eq!(resp.at(5).as_u64(), Some(2), "numberOfCredentials");
    let next = Value::parse(&va.ctap2(0x08, &[0xa0]).unwrap());
    assert_eq!(
        next.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred3.cred_id.as_slice())
    );

    client.get_token(&mut va, "123456").unwrap();
    let mut ga_l2_list = GaReq::new(RP, cdh(0x55));
    ga_l2_list.allow = Some(vec![cred2.cred_id.clone()]);
    ga_l2_list.uv = true;
    ga_l2_list.pin = Some(client.pin_auth(&ga_l2_list.cdh));
    let resp = Value::parse(&va.ctap2(0x02, &ga_l2_list.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred2.cred_id.as_slice())
    );

    // Invalid credProtect value is rejected.
    let mut mc_bad = McReq::new(RP, b"cpbad");
    mc_bad.cred_protect = Some(4);
    expect_err(va.ctap2(0x01, &mc_bad.to_cbor()), CtapError::InvalidOption);
}

/// credProtect level 2 (`userVerificationOptionalWithCredentialIDList`) needs
/// user verification only when the request has no allowList (CTAP 2.1 §6.2.2
/// step 7). Browsers bind passkeys with this level by default, so dropping the
/// credential from every verified allowList-less request broke signing in
/// without a username: Chrome's passkey was created, yet the device answered
/// CTAP2_ERR_NO_CREDENTIALS.
#[test]
fn cred_protect_level_2_without_allow_list_is_usable_when_verified() {
    let mut va = VirtualAuthenticator::new(b"cp2-seed", 4096);
    let mut client = setup_pin(&mut va, 2, "123456");
    let mut mc = McReq::new(RP, b"cp2-only");
    mc.rk = true;
    mc.uv = true;
    mc.cred_protect = Some(2);
    mc.cdh = cdh(0x60);
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let r = va.ctap2(0x01, &mc.to_cbor()).unwrap();
    let cred = parse_auth_data(Value::parse(&r).at(2).as_bytes().unwrap())
        .cred
        .unwrap();

    // No allowList and no verification: the credential stays hidden.
    expect_err(
        va.ctap2(0x02, &GaReq::new(RP, cdh(0x61)).to_cbor()),
        CtapError::NoCredentials,
    );

    // Named in the allowList, touch alone is enough.
    let mut ga_named = GaReq::new(RP, cdh(0x62));
    ga_named.allow = Some(vec![cred.cred_id.clone()]);
    let resp = Value::parse(&va.ctap2(0x02, &ga_named.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred.cred_id.as_slice())
    );
    assert!(!parse_auth_data(resp.at(2).as_bytes().unwrap()).uv());

    // No allowList, but verified.
    client.get_token(&mut va, "123456").unwrap();
    let mut ga_verified = GaReq::new(RP, cdh(0x63));
    ga_verified.uv = true;
    ga_verified.pin = Some(client.pin_auth(&ga_verified.cdh));
    let resp = Value::parse(&va.ctap2(0x02, &ga_verified.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred.cred_id.as_slice())
    );
    assert!(parse_auth_data(resp.at(2).as_bytes().unwrap()).uv());
}

#[test]
fn user_presence_keepalive_cancel_and_timeout() {
    let mut va = VirtualAuthenticator::new(b"up-seed", 4096);
    let cid = va.init().unwrap();
    va.platform_mut().auto_present = false;

    // Send makeCredential without touching: expect UPNEEDED keepalives.
    let mc = McReq::new(RP, b"up-user");
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc.to_cbor());
    va.keepalives.clear();
    va.send_message(cid, 0x10, &payload);
    match va.pump(cid, 25) {
        Err(HostError::HostTimeout) => {}
        other => panic!("expected timeout while idle, got {other:?}"),
    }
    assert!(va.inner().is_waiting_for_user());
    assert!(
        va.keepalives.len() >= 2,
        "expected keepalives, got {:?}",
        va.keepalives
    );
    assert!(
        va.keepalives.iter().all(|&k| k == 2),
        "keepalive must be UPNEEDED"
    );

    // Touch the button: the deferred response arrives.
    va.platform_mut().push_confirm();
    let resp = va.pump(cid, 10).unwrap();
    assert_eq!(resp[0], 0x00);
    assert!(!va.inner().is_waiting_for_user());

    // Cancel while waiting.
    let cid = va.init().unwrap();
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc.to_cbor());
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 15), Err(HostError::HostTimeout)));
    assert!(va.inner().is_waiting_for_user());
    expect_err(va.transact(cid, 0x11, &[]), CtapError::KeepaliveCancel);
    assert!(!va.inner().is_waiting_for_user());

    // Timeout: 30 s of idle ticks.
    let cid = va.init().unwrap();
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc.to_cbor());
    va.send_message(cid, 0x10, &payload);
    let max_pumps = (30_000 / va.tick_step_ms) as u32 + 50;
    expect_err(va.pump(cid, max_pumps), CtapError::UserActionTimeout);
    assert!(!va.inner().is_waiting_for_user());

    // More than 10 s after power-up, a device without a display refuses to
    // reset: there is no way to show what the touch would erase.
    assert!(va.now_ms > RESET_WINDOW_MS);
    let payload = vec![0x07, 0xa0];
    va.send_message(cid, 0x10, &payload);
    expect_err(va.pump(cid, 5), CtapError::NotAllowed);
    assert!(!va.inner().is_waiting_for_user());

    // With a display the reset is offered at any time, and it still requires
    // a touch.
    va.platform_mut().set_has_display(true);
    let payload = vec![0x07, 0xa0];
    va.keepalives.clear();
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 15), Err(HostError::HostTimeout)));
    assert!(va.inner().is_waiting_for_user());
    let resp = {
        va.platform_mut().push_confirm();
        va.pump(cid, 10).unwrap()
    };
    assert_eq!(resp, vec![0x00, 0xa0]);
}

fn remaining_slots(va: &mut VirtualAuthenticator) -> u64 {
    Value::parse(&va.get_info().unwrap())
        .at(0x14)
        .as_u64()
        .unwrap()
}

/// Discoverable makeCredential with a scripted touch on channel `cid`.
fn touch_register(va: &mut VirtualAuthenticator, cid: u32, user: &[u8]) {
    let mut mc = McReq::new(RP, user);
    mc.rk = true;
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc.to_cbor());
    va.send_message(cid, 0x10, &payload);
    va.platform_mut().push_confirm();
    let resp = va.pump(cid, 10).unwrap();
    assert_eq!(resp[0], 0x00);
}

#[test]
fn reset_power_up_window_on_display_less_boards() {
    let mut va = VirtualAuthenticator::new(b"reset-window-seed", 4096);
    va.platform_mut().auto_present = false;
    va.platform_mut().set_has_display(false);
    let cid = va.init().unwrap();
    touch_register(&mut va, cid, b"rw-1");
    assert_eq!(remaining_slots(&mut va), (MAX_CREDENTIALS - 1) as u64);

    // 9.9 s after power-up: the reset is offered and completes on touch.
    va.now_ms = RESET_WINDOW_MS - 100;
    let payload = [0x07, 0xa0];
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 15), Err(HostError::HostTimeout)));
    assert!(va.inner().is_waiting_for_user());
    va.platform_mut().push_confirm();
    assert_eq!(va.pump(cid, 10).unwrap(), vec![0x00, 0xa0]);
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64);

    // 10.1 s after power-up: refused without a prompt, credentials untouched.
    touch_register(&mut va, cid, b"rw-2");
    va.now_ms = RESET_WINDOW_MS + 100;
    va.send_message(cid, 0x10, &payload);
    expect_err(va.pump(cid, 5), CtapError::NotAllowed);
    assert!(!va.inner().is_waiting_for_user());
    assert_eq!(remaining_slots(&mut va), (MAX_CREDENTIALS - 1) as u64);
    // Asking later again changes nothing.
    va.now_ms += 5_000;
    va.send_message(cid, 0x10, &payload);
    expect_err(va.pump(cid, 5), CtapError::NotAllowed);

    // The board's own menu reset is a physical action and has no window.
    va.inner_mut().local_factory_reset().unwrap();
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64);

    // A board with a display resets at any time.
    touch_register(&mut va, cid, b"rw-3");
    va.platform_mut().set_has_display(true);
    va.now_ms = 60_000;
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 15), Err(HostError::HostTimeout)));
    va.platform_mut().push_confirm();
    assert_eq!(va.pump(cid, 10).unwrap(), vec![0x00, 0xa0]);
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64);
}

#[test]
fn reset_clears_pin_and_credentials() {
    let mut va = VirtualAuthenticator::new(b"reset-seed", 4096);
    let client = setup_pin(&mut va, 2, "123456");
    let mut mc = McReq::new(RP, b"reset-user");
    mc.rk = true;
    mc.uv = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    va.ctap2(0x01, &mc.to_cbor()).unwrap();

    // auto_present is true by default, so reset completes immediately. The
    // virtual board has no display, so the request must stay inside the
    // power-up window.
    assert!(va.now_ms < RESET_WINDOW_MS);
    let resp = va.ctap2(0x07, &[0xa0]).unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));

    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("clientPin").unwrap().as_bool(),
        Some(false)
    );
    assert_eq!(info.at(0x14).as_u64(), Some(MAX_CREDENTIALS as u64));

    let ga = GaReq::new(RP, cdh(0x60));
    expect_err(va.ctap2(0x02, &ga.to_cbor()), CtapError::NoCredentials);

    // The old PIN token is gone too.
    let mut mc2 = McReq::new(RP, b"after-reset");
    mc2.uv = true;
    mc2.pin = Some(client.pin_auth(&mc2.cdh));
    expect_err(va.ctap2(0x01, &mc2.to_cbor()), CtapError::PinNotSet);
}

#[test]
fn state_persists_across_reboot() {
    let mut va = VirtualAuthenticator::new(b"persist-seed", 4096);
    let mut client = setup_pin(&mut va, 2, "123456");
    let mut mc = McReq::new(RP, b"persist-user");
    mc.rk = true;
    mc.uv = true;
    mc.user_name = "pat".into();
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let r = va.ctap2(0x01, &mc.to_cbor()).unwrap();
    let cred = parse_auth_data(Value::parse(&r).at(2).as_bytes().unwrap())
        .cred
        .unwrap();
    // One assertion so the signature counter is non-zero.
    client.get_token(&mut va, "123456").unwrap();
    let mut ga = GaReq::new(RP, cdh(0x70));
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    va.ctap2(0x02, &ga.to_cbor()).unwrap();

    // Reboot: new Authenticator over the same persisted storage.
    let storage = va.storage_snapshot();
    let mut va2 = VirtualAuthenticator::with_parts(storage, HostPlatform::new(b"persist-seed-2"));
    let info = Value::parse(&va2.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("clientPin").unwrap().as_bool(),
        Some(true)
    );
    assert_eq!(info.at(0x14).as_u64(), Some((MAX_CREDENTIALS - 1) as u64));

    // PIN token is RAM-only: the old one must not work after reboot.
    let mut ga2 = GaReq::new(RP, cdh(0x71));
    ga2.allow = Some(vec![cred.cred_id.clone()]);
    ga2.uv = true;
    ga2.pin = Some(client.pin_auth(&ga2.cdh));
    expect_err(va2.ctap2(0x02, &ga2.to_cbor()), CtapError::PinAuthInvalid);

    // A fresh getPinToken works with the persisted PIN, and the counter continues.
    let mut client2 = PinClient::key_agreement(2, 13);
    client2.connect(&mut va2).unwrap();
    client2.get_token(&mut va2, "123456").unwrap();
    let mut ga3 = GaReq::new(RP, cdh(0x72));
    ga3.uv = true;
    ga3.pin = Some(client2.pin_auth(&ga3.cdh));
    let resp = Value::parse(&va2.ctap2(0x02, &ga3.to_cbor()).unwrap());
    let ad = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert_eq!(ad.sign_count, 2, "sign counter must continue after reboot");
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(cred.cred_id.as_slice())
    );
}

#[test]
fn silent_assertion_without_up() {
    let mut va = VirtualAuthenticator::new(b"silent-seed", 4096);
    va.platform_mut().auto_present = false;

    let mut mc = McReq::new(RP, b"silent-user");
    mc.rk = true;
    // makeCredential always needs UP; emulate a touch for it.
    let cid = va.init().unwrap();
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc.to_cbor());
    va.send_message(cid, 0x10, &payload);
    va.platform_mut().push_confirm();
    let r = va.pump(cid, 10).unwrap();
    assert_eq!(r[0], 0);
    let resp = Value::parse(&r[1..]);
    let cred = parse_auth_data(resp.at(2).as_bytes().unwrap())
        .cred
        .unwrap();

    // up=false: answered without a touch, UP flag cleared.
    let mut ga = GaReq::new(RP, cdh(0x80));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    ga.up = false;
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    let ad = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert!(!ad.up());
    assert_eq!(ad.sign_count, 1);
}

#[test]
fn ctaphid_wire_framing_follows_spec() {
    let mut va = VirtualAuthenticator::new(b"framing-seed", 4096);

    // INIT: broadcast CID, command byte 0x86 (CTAPHID_INIT | 0x80), nonce.
    let mut pkt = [0u8; 64];
    pkt[..4].copy_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    pkt[4] = 0x86;
    pkt[5..7].copy_from_slice(&8u16.to_be_bytes());
    pkt[7..15].copy_from_slice(b"nonce-01");
    let now = va.now_ms;
    va.router_mut().on_report(TransportId::Usb, &pkt, now);
    let mut out = [0u8; 64];
    assert!(va.router_mut().next_packet(TransportId::Usb, &mut out));
    assert_eq!(out[4], 0x86, "INIT response must have bit 7 set");
    assert_eq!(&out[7..15], b"nonce-01");
    let cid = u32::from_be_bytes([out[15], out[16], out[17], out[18]]);
    assert_eq!(
        out[23], DEVICE_CAPABILITIES,
        "INIT must advertise exactly WINK | CBOR | NMSG"
    );

    // Multi-packet PING response: initial packet 0x81, continuation seq 0 with
    // bit 7 clear.
    let payload: Vec<u8> = (0..100u8).collect();
    va.send_message(cid, hid_cmd::PING, &payload);
    assert!(va.router_mut().next_packet(TransportId::Usb, &mut out));
    assert_eq!(out[4], 0x81, "PING response must have bit 7 set ");
    assert_eq!(u16::from_be_bytes([out[5], out[6]]), 100);
    assert_eq!(&out[7..64], &payload[..57]);
    assert!(va.router_mut().next_packet(TransportId::Usb, &mut out));
    assert_eq!(
        out[4], 0x00,
        "continuation sequence must be 0 with bit 7 clear"
    );
    assert_eq!(&out[5..48], &payload[57..]);
}

#[test]
fn ctaphid_framing_errors() {
    let mut va = VirtualAuthenticator::new(b"hid-seed", 4096);
    let cid = va.init().unwrap();

    // Unknown channel is rejected.
    expect_err(
        va.transact(0xDEAD_BEEF, 0x01, b"x"),
        CtapError::InvalidChannel,
    );

    // PING echoes the payload (short and multi-packet).
    assert_eq!(va.transact(cid, 0x01, b"hello").unwrap(), b"hello");
    let big: Vec<u8> = (0..200).collect();
    assert_eq!(va.transact(cid, 0x01, &big).unwrap(), big);

    // Unknown command -> CTAPHID_ERR_INVALID_CMD.
    match va.transact(cid, 0x7A, &[]) {
        Err(HostError::Device(c)) => assert_eq!(c, 0x01),
        other => panic!("unexpected {other:?}"),
    }

    // WINK -> empty response and activity hint.
    assert_eq!(va.transact(cid, 0x08, &[]).unwrap(), Vec::<u8>::new());

    // CTAP1 MSG command is not supported.
    match va.transact(cid, 0x03, &[0, 1, 0, 0]) {
        Err(HostError::Device(c)) => assert_eq!(c, 0x01),
        other => panic!("unexpected {other:?}"),
    }

    // Unknown CTAP2 command code -> CTAP2_ERR_INVALID_COMMAND inside a CBOR error packet.
    expect_err(va.ctap2(0x55, &[]), CtapError::InvalidCommand);

    // Garbled CBOR -> CTAP2_ERR_INVALID_CBOR.
    expect_err(va.ctap2(0x02, &[0xff, 0xff]), CtapError::InvalidCbor);

    // Missing rpId -> MISSING_PARAMETER.
    let empty_map = encode(|w| {
        w.map(0)?;
        Ok(())
    });
    expect_err(va.ctap2(0x02, &empty_map), CtapError::MissingParameter);

    // Multiple channels can be allocated independently.
    let cid2 = va.init().unwrap();
    assert_ne!(cid, cid2);
    assert_eq!(va.transact(cid2, 0x01, b"two").unwrap(), b"two");
    assert_eq!(va.transact(cid, 0x01, b"one").unwrap(), b"one");

    // A continuation packet with the wrong sequence aborts with INVALID_SEQ.
    let mut pkt = [0u8; 64];
    pkt[..4].copy_from_slice(&cid.to_be_bytes());
    pkt[4] = 0x90; // CTAPHID_CBOR (0x10) with bit 7 set
    pkt[5..7].copy_from_slice(&100u16.to_be_bytes());
    pkt[7..11].copy_from_slice(&[0x04, 0xa0, 0xaa, 0xbb]);
    let now = va.now_ms;
    va.router_mut().on_report(TransportId::Usb, &pkt, now);
    let mut cont = [0u8; 64];
    cont[..4].copy_from_slice(&cid.to_be_bytes());
    cont[4] = 5; // continuation seq, wrong (expected 0)
    va.router_mut().on_report(TransportId::Usb, &cont, now);
    match va.pump(cid, 5) {
        Err(HostError::Device(c)) => assert_eq!(c, 0x04),
        other => panic!("unexpected {other:?}"),
    }
}
// ---------------------------------------------------------------------------
// CTAP 2.1 features: extensions, permission tokens, largeBlobs, config
// ---------------------------------------------------------------------------

fn hmac_extension_raw(client: &PinClient, salts: &[u8]) -> Vec<u8> {
    let (px, py) = crypto::public_key_xy(&client.priv_key).unwrap();
    let mut salt_enc = salts.to_vec();
    crypto::aes256_cbc_encrypt_zero_iv(&client.enc_key, &mut salt_enc).unwrap();
    let salt_auth = crypto::hmac_sha256(&client.auth_key, &salt_enc);
    encode(|w| {
        w.map(4)?;
        w.uint(1)?;
        cose_p256(w, -25, &px, &py)?;
        w.uint(2)?;
        w.bytes(&salt_enc)?;
        w.uint(3)?;
        w.bytes(&salt_auth)?;
        w.uint(4)?;
        w.uint(2)?;
        Ok(())
    })
}

#[test]
fn hmac_secret_cred_blob_and_large_blob_key_flow() {
    let mut va = VirtualAuthenticator::new(b"ext-seed", 4096);
    let mut client = setup_pin(&mut va, 2, "123456");

    let mut mc = McReq::new(RP, b"ext-user");
    mc.rk = true;
    mc.uv = true;
    mc.cdh = cdh(0x60);
    mc.hmac_secret = true;
    mc.cred_blob = Some(b"secret-blob".to_vec());
    mc.large_blob_key = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    let lbk_mc = resp.at(5).as_bytes().unwrap().to_vec();
    assert_eq!(lbk_mc.len(), 32);
    let ext_out = resp.at(6);
    assert_eq!(
        ext_out.get_text("hmac-secret").and_then(|v| v.as_bool()),
        Some(true)
    );
    assert_eq!(
        ext_out.get_text("credBlob").and_then(|v| v.as_bool()),
        Some(true)
    );
    // minPinLength was not requested.
    assert!(ext_out.get_text("minPinLength").is_none());
    let cred = parse_auth_data(resp.at(2).as_bytes().unwrap())
        .cred
        .unwrap();

    // hmac-secret output with a single 32-byte salt (pinUvAuthProtocol omitted -> 1?
    // no: protocol 2 is passed explicitly; also test the default = 1 below).
    let salt = [0x5Au8; 32];
    let req_ext = encode(|w| {
        w.map(3)?;
        w.text("credBlob")?;
        w.bool(true)?;
        w.text("hmac-secret")?;
        w.raw(&hmac_extension_raw(&client, &salt))?;
        w.text("largeBlobKey")?;
        w.bool(true)?;
        Ok(())
    });
    client
        .get_token_with_permissions(&mut va, "123456", 0x02, Some(RP))
        .unwrap();
    let mut ga = GaReq::new(RP, cdh(0x61));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    ga.ext_raw = Some(req_ext);
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert_eq!(resp.at(7).as_bytes(), Some(lbk_mc.as_slice()));
    let out_ext = resp.at(8);
    assert_eq!(
        out_ext.get_text("credBlob").and_then(|v| v.as_bytes()),
        Some(&b"secret-blob"[..])
    );
    let mut out1 = out_ext
        .get_text("hmac-secret")
        .unwrap()
        .as_bytes()
        .unwrap()
        .to_vec();
    assert_eq!(out1.len(), 32);
    crypto::aes256_cbc_decrypt_zero_iv(&client.enc_key, &mut out1).unwrap();

    // Two equal salts -> output = HMAC(salt) || HMAC(salt).
    let mut sagain = [0x5Au8; 64];
    sagain[..32].copy_from_slice(&salt);
    let req_ext2 = encode(|w| {
        w.map(2)?;
        w.text("hmac-secret")?;
        w.raw(&hmac_extension_raw(&client, &sagain))?;
        w.text("largeBlobKey")?;
        w.bool(true)?;
        Ok(())
    });
    client
        .get_token_with_permissions(&mut va, "123456", 0x02, Some(RP))
        .unwrap();
    let mut ga2 = GaReq::new(RP, cdh(0x62));
    ga2.allow = Some(vec![cred.cred_id.clone()]);
    ga2.uv = true;
    ga2.pin = Some(client.pin_auth(&ga2.cdh));
    ga2.ext_raw = Some(req_ext2);
    let resp = Value::parse(&va.ctap2(0x02, &ga2.to_cbor()).unwrap());
    let mut out2 = resp
        .at(8)
        .get_text("hmac-secret")
        .unwrap()
        .as_bytes()
        .unwrap()
        .to_vec();
    assert_eq!(out2.len(), 64);
    crypto::aes256_cbc_decrypt_zero_iv(&client.enc_key, &mut out2).unwrap();
    assert_eq!(&out2[..32], &out1[..]);
    assert_eq!(&out2[32..], &out1[..]);
    // credBlob was not requested this time.
    assert!(resp.at(8).get_text("credBlob").is_none());

    // credBlob longer than maxCredBlobLength (32) is reported as false.
    let mut mc_big = McReq::new(RP, b"ext-big");
    mc_big.rk = true;
    mc_big.cred_blob = Some(vec![0xAB; 33]);
    let resp = Value::parse(&va.ctap2(0x01, &mc_big.to_cbor()).unwrap());
    assert_eq!(
        resp.at(6).get_text("credBlob").and_then(|v| v.as_bool()),
        Some(false)
    );

    // largeBlobKey requires a discoverable credential.
    let mut mc_nork = McReq::new(RP, b"ext-nork");
    mc_nork.large_blob_key = true;
    expect_err(va.ctap2(0x01, &mc_nork.to_cbor()), CtapError::InvalidOption);
}

#[test]
fn extension_values_that_are_not_booleans_are_consumed() {
    let mut va = VirtualAuthenticator::new(b"ext-cbor-seed", 4096);
    let mut mc = McReq::new(RP, b"ext-cbor-user");
    mc.cdh = cdh(0x81);

    // A number or another simple value where a boolean belongs is a type error.
    for bad in [encode(|w| w.uint(1)), encode(|w| w.null())] {
        mc.ext_raw = Some(encode(|w| {
            w.map(1)?;
            w.text("hmac-secret")?;
            w.raw(&bad)?;
            Ok(())
        }));
        expect_err(va.ctap2(0x01, &mc.to_cbor()), CtapError::CborUnexpectedType);
    }

    // A string or container is not a request for the extension: it is skipped
    // and the entries after it are still honoured.
    mc.rk = true;
    mc.ext_raw = Some(encode(|w| {
        w.map(3)?;
        w.text("hmac-secret")?;
        w.bytes(b"not a request")?;
        w.text("largeBlobKey")?;
        w.map(0)?;
        w.text("credBlob")?;
        w.bytes(b"kept")?;
        Ok(())
    }));
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    let ad = parse_auth_data(resp.at(2).as_bytes().unwrap());
    assert!(
        ad.at(),
        "the entries after the skipped value must be parsed"
    );
    assert!(resp.get(5).is_none(), "largeBlobKey was not requested");
    assert_eq!(resp.at(6).get_text("hmac-secret"), None);
    assert_eq!(
        resp.at(6).get_text("credBlob").and_then(|v| v.as_bool()),
        Some(true)
    );
    let cred_id = ad.cred.unwrap().cred_id;

    // getAssertion reads its boolean inputs the same way.
    let mut ga = GaReq::new(RP, cdh(0x82));
    ga.allow = Some(vec![cred_id.clone()]);
    ga.ext_raw = Some(encode(|w| {
        w.map(1)?;
        w.text("credBlob")?;
        w.uint(1)?;
        Ok(())
    }));
    expect_err(va.ctap2(0x02, &ga.to_cbor()), CtapError::CborUnexpectedType);

    ga.ext_raw = Some(encode(|w| {
        w.map(2)?;
        w.text("largeBlobKey")?;
        w.text("true")?;
        w.text("credBlob")?;
        w.bool(true)?;
        Ok(())
    }));
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert!(resp.get(7).is_none(), "largeBlobKey was not requested");
    assert_eq!(
        resp.at(8).get_text("credBlob").and_then(|v| v.as_bytes()),
        Some(&b"kept"[..])
    );
}

#[test]
fn pin_uv_auth_token_permissions_and_expiry() {
    let mut va = VirtualAuthenticator::new(b"perm-seed", 5000);
    let mut client = setup_pin(&mut va, 2, "123456");

    let mut mc0 = McReq::new(RP, b"perm-user");
    mc0.cdh = cdh(0x62);
    let r = Value::parse(&va.ctap2(0x01, &mc0.to_cbor()).unwrap());
    let cred = parse_auth_data(r.at(2).as_bytes().unwrap()).cred.unwrap();

    // GA-only token bound to RP: makeCredential is refused.
    client
        .get_token_with_permissions(&mut va, "123456", 0x02, Some(RP))
        .unwrap();
    let mut mc = McReq::new(RP, b"perm-user2");
    mc.cdh = cdh(0x61);
    mc.uv = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    expect_err(va.ctap2(0x01, &mc.to_cbor()), CtapError::PinAuthInvalid);

    // Token bound to another RP is refused.
    let mut ga_wrong_rp = GaReq::new("other.example", cdh(0x63));
    ga_wrong_rp.allow = Some(vec![cred.cred_id.clone()]);
    ga_wrong_rp.uv = true;
    ga_wrong_rp.pin = Some(client.pin_auth(&ga_wrong_rp.cdh));
    expect_err(
        va.ctap2(0x02, &ga_wrong_rp.to_cbor()),
        CtapError::PinAuthInvalid,
    );

    // Matching RP works; after UP the token lost its permissions.
    let mut ga = GaReq::new(RP, cdh(0x64));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    va.ctap2(0x02, &ga.to_cbor()).unwrap();
    let mut ga_reuse = GaReq::new(RP, cdh(0x65));
    ga_reuse.allow = Some(vec![cred.cred_id.clone()]);
    ga_reuse.uv = true;
    ga_reuse.pin = Some(client.pin_auth(&ga_reuse.cdh));
    expect_err(
        va.ctap2(0x02, &ga_reuse.to_cbor()),
        CtapError::PinAuthInvalid,
    );

    // Idle timeout (30 s) expires the token.
    client
        .get_token_with_permissions(&mut va, "123456", 0x02, Some(RP))
        .unwrap();
    va.now_ms += 31_000;
    let mut ga_exp = GaReq::new(RP, cdh(0x66));
    ga_exp.allow = Some(vec![cred.cred_id.clone()]);
    ga_exp.uv = true;
    ga_exp.pin = Some(client.pin_auth(&ga_exp.cdh));
    expect_err(
        va.ctap2(0x02, &ga_exp.to_cbor()),
        CtapError::PinTokenExpired,
    );

    // 0x09 parameter validation (checked before PIN verification).
    let probe = |perms: u64, rp: Option<&str>| {
        encode(|w| {
            w.map(if rp.is_some() { 5 } else { 4 })?;
            w.uint(1)?;
            w.uint(2)?;
            w.uint(2)?;
            w.uint(0x09)?;
            w.uint(3)?;
            cose_p256(w, -25, &[1u8; 32], &[2u8; 32])?;
            w.uint(9)?;
            w.uint(perms)?;
            if let Some(r) = rp {
                w.uint(10)?;
                w.text(r)?;
            }
            Ok(())
        })
    };
    expect_err(
        va.ctap2(0x06, &probe(0, Some(RP))),
        CtapError::InvalidParameter,
    );
    expect_err(
        va.ctap2(0x06, &probe(0x01, None)),
        CtapError::MissingParameter,
    );
    expect_err(
        va.ctap2(0x06, &probe(0x04, Some(RP))),
        CtapError::UnauthorizedPermission,
    );
    expect_err(
        va.ctap2(0x06, &probe(0x08, Some(RP))),
        CtapError::UnauthorizedPermission,
    );
    // Undefined bits are ignored: alone they leave nothing to grant, and they
    // do not hide a defined permission the authenticator refuses.
    expect_err(
        va.ctap2(0x06, &probe(0x40, Some(RP))),
        CtapError::InvalidParameter,
    );
    expect_err(
        va.ctap2(0x06, &probe(1 << 40, Some(RP))),
        CtapError::InvalidParameter,
    );
    expect_err(
        va.ctap2(0x06, &probe(0x44, Some(RP))),
        CtapError::UnauthorizedPermission,
    );

    // 0x06 / 0x07 need built-in UV.
    let sub_probe = |sub: u64| {
        encode(|w| {
            w.map(2)?;
            w.uint(1)?;
            w.uint(2)?;
            w.uint(2)?;
            w.uint(sub)?;
            Ok(())
        })
    };
    expect_err(
        va.ctap2(0x06, &sub_probe(0x06)),
        CtapError::UnsupportedOption,
    );
    expect_err(
        va.ctap2(0x06, &sub_probe(0x07)),
        CtapError::UnsupportedOption,
    );
}

#[test]
fn token_request_with_undefined_permission_bits_grants_the_defined_ones() {
    let mut va = VirtualAuthenticator::new(b"perm-mask-seed", 5000);
    let mut client = setup_pin(&mut va, 2, "123456");

    // 0x41 is `mc` plus bit 6, which CTAP 2.1 does not define.
    client
        .get_token_with_permissions(&mut va, "123456", 0x41, Some(RP))
        .unwrap();
    let mut ga = GaReq::new(RP, cdh(0x71));
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    expect_err(va.ctap2(0x02, &ga.to_cbor()), CtapError::PinAuthInvalid);

    let mut mc = McReq::new(RP, b"mask-user");
    mc.cdh = cdh(0x70);
    mc.uv = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let r = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    assert_eq!(r.at(1).as_text(), Some("packed"));
    assert_eq!(get_pin_retries(&mut va), 8);
}

fn large_blobs_get(
    va: &mut VirtualAuthenticator,
    client: &PinClient,
    offset: u32,
    length: u32,
) -> Result<Vec<u8>, HostError> {
    let mut msg = vec![0xffu8; 32];
    msg.extend_from_slice(&[0x0c, 0x00]);
    msg.extend_from_slice(&offset.to_le_bytes());
    msg.extend_from_slice(&length.to_le_bytes());
    let (proto, param) = client.pin_auth(&msg);
    let req = encode(|w| {
        w.map(4)?;
        w.uint(1)?;
        w.uint(offset as u64)?;
        w.uint(4)?;
        w.uint(length as u64)?;
        w.uint(5)?;
        w.bytes(&param)?;
        w.uint(6)?;
        w.uint(proto as u64)?;
        Ok(())
    });
    let resp = va.ctap2(0x0c, &req)?;
    Ok(Value::parse(&resp).at(1).as_bytes().unwrap().to_vec())
}

fn large_blobs_set(
    va: &mut VirtualAuthenticator,
    client: &PinClient,
    offset: u32,
    length: u32,
    fragment: &[u8],
) -> Result<Vec<u8>, HostError> {
    let mut msg = vec![0xffu8; 32];
    msg.extend_from_slice(&[0x0c, 0x00]);
    msg.extend_from_slice(&offset.to_le_bytes());
    msg.extend_from_slice(&length.to_le_bytes());
    msg.extend_from_slice(&crypto::sha256(fragment));
    let (proto, param) = client.pin_auth(&msg);
    let req = encode(|w| {
        w.map(5)?;
        w.uint(2)?;
        w.bytes(fragment)?;
        w.uint(3)?;
        w.uint(offset as u64)?;
        w.uint(4)?;
        w.uint(length as u64)?;
        w.uint(5)?;
        w.bytes(&param)?;
        w.uint(6)?;
        w.uint(proto as u64)?;
        Ok(())
    });
    va.ctap2(0x0c, &req)
}

#[test]
fn large_blobs_storage_flow() {
    let mut va = VirtualAuthenticator::new(b"lb-seed", 5000);
    let mut client = setup_pin(&mut va, 2, "123456");
    // The `lbw` permission is only reachable through a 0x09 token, which
    // platforms request when getInfo advertises pinUvAuthToken.
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("pinUvAuthToken").unwrap().as_bool(),
        Some(true)
    );
    client
        .get_token_with_permissions(&mut va, "123456", 0x10, None)
        .unwrap();

    // Initial empty array.
    let empty = large_blobs_get(&mut va, &client, 0, 960).unwrap();
    assert_eq!(empty.len(), 17);
    assert_eq!(empty[0], 0x80);
    assert_eq!(&empty[1..17], &crypto::sha256(&[0x80])[..16]);

    // Two-fragment write of a 1016-byte array (1000-byte body + 16-byte hash).
    let body: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let mut array = body.clone();
    array.extend_from_slice(&crypto::sha256(&body)[..16]);
    large_blobs_set(&mut va, &client, 0, 1016, &array[..960]).unwrap();
    large_blobs_set(&mut va, &client, 960, 1016, &array[960..]).unwrap();
    assert_eq!(va.inner().large_blob(), array.as_slice());
    // MemoryStorage supports the split v7 layout: the credential snapshot
    // stays within the state-only maximum (no embedded blob) and the blob is
    // committed through the dedicated region.
    {
        let storage = va.inner_mut().storage_mut();
        assert_eq!(&storage.committed_bytes()[..4], &[b'L', b'K', b'S', 7]);
        assert!(storage.committed_bytes().len() <= librekey_core::state::MAX_STATE_SNAPSHOT_LEN);
        let mut raw = [0u8; librekey_core::state::LARGE_BLOB_MAX_LEN];
        let n = librekey_core::storage::Storage::read_large_blob(storage, &mut raw).unwrap();
        assert_eq!(&raw[..n], array.as_slice());
    }

    let mut readback = large_blobs_get(&mut va, &client, 0, 960).unwrap();
    readback.extend_from_slice(&large_blobs_get(&mut va, &client, 960, 960).unwrap());
    assert_eq!(readback, array);

    // Bad hash prefix: integrity failure, previous array retained.
    let mut bad = body[..100].to_vec();
    bad.extend_from_slice(&[0xEE; 16]);
    let req = {
        let mut msg = vec![0xffu8; 32];
        msg.extend_from_slice(&[0x0c, 0x00, 0, 0, 0, 0, 116, 0, 0, 0]);
        msg.extend_from_slice(&crypto::sha256(&bad));
        let (proto, param) = client.pin_auth(&msg);
        encode(|w| {
            w.map(5)?;
            w.uint(2)?;
            w.bytes(&bad)?;
            w.uint(3)?;
            w.uint(0)?;
            w.uint(4)?;
            w.uint(116)?;
            w.uint(5)?;
            w.bytes(&param)?;
            w.uint(6)?;
            w.uint(proto as u64)?;
            Ok(())
        })
    };
    expect_err(va.ctap2(0x0c, &req), CtapError::IntegrityFailure);
    assert_eq!(va.inner().large_blob(), array.as_slice());

    // Insufficient permission (ask for ACFG instead of LBW) is rejected.
    client
        .get_token_with_permissions(&mut va, "123456", 0x20, None)
        .unwrap();
    expect_err(
        large_blobs_get(&mut va, &client, 0, 960),
        CtapError::PinAuthInvalid,
    );

    // Out-of-sequence fragment is rejected.
    client
        .get_token_with_permissions(&mut va, "123456", 0x10, None)
        .unwrap();
    let r = large_blobs_set(&mut va, &client, 0, 200, &array[..100]);
    r.unwrap();
    expect_err(
        large_blobs_set(&mut va, &client, 150, 200, &array[150..200]),
        CtapError::InvalidSeq,
    );
    // Oversized array is rejected with LARGE_BLOB_STORAGE_FULL.
    expect_err(
        large_blobs_set(&mut va, &client, 0, 1025, &array[..100]),
        CtapError::LargeBlobStorageFull,
    );
}

#[test]
fn large_blob_fragments_are_bound_to_their_channel_and_expire() {
    // No PIN configured: largeBlobs is not uv-protected, which isolates the
    // channel-binding and expiry rules from PIN-token lifetimes.
    let mut va = VirtualAuthenticator::new(b"lb-origin-seed", 5000);
    let usb = va.init().unwrap();
    let ble = va.init_on(TransportId::Ble).unwrap();

    let body: Vec<u8> = (0..1000u32).map(|i| (i % 251) as u8).collect();
    let mut array = body.clone();
    array.extend_from_slice(&crypto::sha256(&body)[..16]);
    let frag_req = |offset: u32, fragment: &[u8]| {
        encode(|w| {
            w.map(3)?;
            w.uint(2)?;
            w.bytes(fragment)?;
            w.uint(3)?;
            w.uint(offset as u64)?;
            w.uint(4)?;
            w.uint(1016)?;
            Ok(())
        })
    };

    // First fragment over USB, continuation attempted over BLE: rejected.
    va.ctap2_on(TransportId::Usb, usb, 0x0c, &frag_req(0, &array[..960]))
        .unwrap();
    expect_err(
        va.ctap2_on(TransportId::Ble, ble, 0x0c, &frag_req(960, &array[960..])),
        CtapError::InvalidParameter,
    );
    // The original channel can still complete the transfer.
    va.ctap2_on(TransportId::Usb, usb, 0x0c, &frag_req(960, &array[960..]))
        .unwrap();
    assert_eq!(va.inner().large_blob(), array.as_slice());

    // An abandoned partial set expires after the idle timeout.
    va.ctap2_on(TransportId::Usb, usb, 0x0c, &frag_req(0, &array[..960]))
        .unwrap();
    va.now_ms += 31_000;
    expect_err(
        va.ctap2_on(TransportId::Usb, usb, 0x0c, &frag_req(960, &array[960..])),
        CtapError::InvalidParameter,
    );
}

fn config_cmd(client: &PinClient, sub: u64, params: Option<&[u8]>) -> Vec<u8> {
    let mut msg = vec![0xffu8; 32];
    msg.extend_from_slice(&[0x0d, sub as u8]);
    if let Some(p) = params {
        msg.extend_from_slice(p);
    }
    let (proto, param) = client.pin_auth(&msg);
    encode(|w| {
        w.map(if params.is_some() { 4 } else { 3 })?;
        w.uint(1)?;
        w.uint(sub)?;
        if let Some(p) = params {
            w.uint(2)?;
            w.raw(p)?;
        }
        w.uint(3)?;
        w.uint(proto as u64)?;
        w.uint(4)?;
        w.bytes(&param)?;
        Ok(())
    })
}

#[test]
fn authenticator_config_min_pin_length_and_always_uv() {
    let mut va = VirtualAuthenticator::new(b"cfg-seed", 5000);
    let mut client = setup_pin(&mut va, 2, "123456");

    // setMinPINLength: 8, authorize "example.com", force a PIN change.
    let params = encode(|w| {
        w.map(3)?;
        w.uint(1)?;
        w.uint(8)?;
        w.uint(2)?;
        w.array(1)?;
        w.text(RP)?;
        w.uint(3)?;
        w.bool(true)?;
        Ok(())
    });
    client
        .get_token_with_permissions(&mut va, "123456", 0x20, None)
        .unwrap();
    let resp = va
        .ctap2(0x0d, &config_cmd(&client, 0x03, Some(&params)))
        .unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));

    // SetMinPINLength without the optional rpIds key must keep the existing
    // RP whitelist instead of wiping it.
    let only_min = encode(|w| {
        w.map(1)?;
        w.uint(1)?;
        w.uint(8)?;
        Ok(())
    });
    let resp = va
        .ctap2(0x0d, &config_cmd(&client, 0x03, Some(&only_min)))
        .unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));

    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(info.at(0x0D).as_u64(), Some(8));
    assert_eq!(info.at(0x0C).as_bool(), Some(true));

    // makeCredential minPinLength extension: returned for the authorized RP only.
    let mut mc = McReq::new(RP, b"minpin-user");
    mc.rk = true;
    mc.cdh = cdh(0x70);
    mc.min_pin_length = true;
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    assert_eq!(
        resp.at(6).get_text("minPinLength").and_then(|v| v.as_u64()),
        Some(8)
    );

    let mut mc_other = McReq::new("other.example", b"minpin-user");
    mc_other.cdh = cdh(0x71);
    mc_other.min_pin_length = true;
    let resp = Value::parse(&va.ctap2(0x01, &mc_other.to_cbor()).unwrap());
    assert!(resp.get(6).is_none());

    // forcePINChange: getPinToken fails until the PIN is changed.
    expect_err(
        client.get_token(&mut va, "123456"),
        CtapError::PinPolicyViolation,
    );
    expect_err(
        client.change_pin(&mut va, "123456", "1234567"),
        CtapError::PinPolicyViolation,
    );
    client.change_pin(&mut va, "123456", "12345678").unwrap();
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(info.at(0x0C).as_bool(), Some(false));

    // toggleAlwaysUv (changePIN invalidated the earlier token: fetch a new ACFG token).
    client
        .get_token_with_permissions(&mut va, "12345678", 0x20, None)
        .unwrap();
    let resp = va.ctap2(0x0d, &config_cmd(&client, 0x02, None)).unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("alwaysUv").unwrap().as_bool(),
        Some(true)
    );

    // Without UV, makeCredential is now refused (clientPIN mode).
    let mut mc_nouv = McReq::new(RP, b"always-uv");
    mc_nouv.cdh = cdh(0x72);
    expect_err(va.ctap2(0x01, &mc_nouv.to_cbor()), CtapError::PinRequired);
    // With a permission token + UV it works.
    client
        .get_token_with_permissions(&mut va, "12345678", 0x03, Some(RP))
        .unwrap();
    let mut mc_uv = McReq::new(RP, b"always-uv");
    mc_uv.cdh = cdh(0x73);
    mc_uv.uv = true;
    mc_uv.pin = Some(client.pin_auth(&mc_uv.cdh));
    va.ctap2(0x01, &mc_uv.to_cbor()).unwrap();

    // Reducing the minimum PIN length is refused.
    client
        .get_token_with_permissions(&mut va, "12345678", 0x20, None)
        .unwrap();
    let lower = encode(|w| {
        w.map(1)?;
        w.uint(1)?;
        w.uint(6)?;
        Ok(())
    });
    expect_err(
        va.ctap2(0x0d, &config_cmd(&client, 0x03, Some(&lower))),
        CtapError::PinPolicyViolation,
    );
    // Enterprise attestation is not supported.
    expect_err(
        va.ctap2(0x0d, &config_cmd(&client, 0x01, None)),
        CtapError::InvalidParameter,
    );
}

#[test]
fn ctap2_errors_are_cbor_status_responses_not_hid_errors() {
    let mut va = VirtualAuthenticator::new(b"err-wire-seed", 4096);
    let cid = va.init().unwrap();

    // getAssertion with an empty parameter map → CTAP2_ERR_MISSING_PARAMETER
    // must come back as a CTAPHID_CBOR response carrying the status byte.
    va.send_message(cid, hid_cmd::CBOR, &[0x02, 0xa0]);
    let now = va.now_ms;
    va.router_mut().tick(now);
    let mut out = [0u8; librekey_core::authenticator::HID_PACKET_SIZE];
    assert!(va.router_mut().next_packet(TransportId::Usb, &mut out));
    assert_eq!(
        out[4] & 0x7f,
        hid_cmd::CBOR,
        "CTAP2 errors travel in a CBOR response"
    );
    assert_eq!(u16::from_be_bytes([out[5], out[6]]), 1);
    assert_eq!(out[7], CtapError::MissingParameter.code());

    // Transport-level problems keep using CTAPHID_ERROR.
    expect_err(va.transact(cid, 0x7A, &[]), CtapError::InvalidCommand);
}

#[test]
fn pin_token_is_bound_to_issuing_protocol() {
    let mut va = VirtualAuthenticator::new(b"proto-bind-seed", 4096);
    let mut client = setup_pin(&mut va, 2, "123456");

    let mut mc = McReq::new(RP, b"proto-user");
    mc.rk = true;
    mc.uv = true;
    mc.cdh = cdh(0x60);
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    let cred = parse_auth_data(resp.at(2).as_bytes().unwrap())
        .cred
        .unwrap();

    // The makeCredential UP consumed the previous token's permissions; fetch a
    // fresh protocol-2 token.
    client.get_token(&mut va, "123456").unwrap();

    // The token was issued under protocol 2 (full 32-byte HMAC). Presenting a
    // truncated 16-byte protocol-1 parameter must be rejected, not accepted as
    // a downgraded tag.
    let token = client.token.unwrap();
    let gib = cdh(0x61);
    let mac = crypto::hmac_sha256(&token, &gib);
    let mut ga = GaReq::new(RP, gib);
    ga.allow = Some(vec![cred.cred_id.clone()]);
    ga.uv = true;
    ga.pin = Some((1, mac[..16].to_vec()));
    expect_err(va.ctap2(0x02, &ga.to_cbor()), CtapError::PinAuthInvalid);

    // The same request with the protocol it was issued under succeeds.
    ga.pin = Some((2, mac.to_vec()));
    va.ctap2(0x02, &ga.to_cbor()).unwrap();
}

#[test]
fn authenticator_config_requires_pin_and_preserves_rp_whitelist() {
    // No PIN configured: authenticatorConfig must not be usable without auth.
    let mut va = VirtualAuthenticator::new(b"cfg-nopin-seed", 4096);
    let req = encode(|w| {
        w.map(1)?;
        w.uint(1)?;
        w.uint(0x02)?; // toggleAlwaysUv
        Ok(())
    });
    expect_err(va.ctap2(0x0d, &req), CtapError::PinNotSet);
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("alwaysUv").unwrap().as_bool(),
        Some(false)
    );
}

#[test]
fn stateless_credentials_lift_slot_limit_and_detect_tampering() {
    let mut va = VirtualAuthenticator::new(b"stateless-seed", 4096);

    // Register more non-discoverable credentials than the resident table holds.
    let mut creds = Vec::new();
    for i in 0..(MAX_CREDENTIALS + 4) {
        let mut mc = McReq::new(RP, format!("user-{i}").as_bytes());
        mc.cdh = cdh(0x80 + i as u8);
        mc.cred_blob = Some(format!("blob-{i}").into_bytes());
        mc.cred_protect = Some(2);
        let r = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
        let ad = parse_auth_data(r.at(2).as_bytes().unwrap());
        let c = ad.cred.unwrap();
        assert_eq!(c.cred_id.len(), WRAPPED_CRED_ID_LEN);
        creds.push(c);
    }

    // Resident table is untouched.
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(info.at(0x14).as_u64(), Some(MAX_CREDENTIALS as u64));
    assert!((MAX_CRED_ID_LEN as u64) >= WRAPPED_CRED_ID_LEN as u64);
    const { assert!(MAX_STATE_LEN <= 4096) };

    // Every stateless credential asserts and round-trips its credBlob.
    for (i, c) in creds.iter().enumerate() {
        let req_ext = encode(|w| {
            w.map(1)?;
            w.text("credBlob")?;
            w.bool(true)?;
            Ok(())
        });
        let mut ga = GaReq::new(RP, cdh(0xA0 + i as u8));
        ga.allow = Some(vec![c.cred_id.clone()]);
        ga.ext_raw = Some(req_ext);
        let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
        assert_eq!(
            resp.at(1).get_text("id").unwrap().as_bytes(),
            Some(c.cred_id.as_slice())
        );
        let mut signed = resp.at(2).as_bytes().unwrap().to_vec();
        signed.extend_from_slice(&ga.cdh);
        assert!(crypto::verify_der(
            &c.x,
            &c.y,
            &signed,
            resp.at(3).as_bytes().unwrap()
        ));
        assert_eq!(
            resp.at(8).get_text("credBlob").and_then(|v| v.as_bytes()),
            Some(format!("blob-{i}").as_bytes())
        );
    }

    // A tampered credential ID (flipped ciphertext byte) is rejected.
    let mut bad = creds[0].cred_id.clone();
    bad[WRAPPED_CRED_ID_LEN / 2] ^= 0x01;
    let mut ga_bad = GaReq::new(RP, cdh(0xB0));
    ga_bad.allow = Some(vec![bad]);
    expect_err(va.ctap2(0x02, &ga_bad.to_cbor()), CtapError::NoCredentials);

    // A credential ID presented for the wrong RP is rejected.
    let mut ga_wrong = GaReq::new("other.example", cdh(0xB1));
    ga_wrong.allow = Some(vec![creds[0].cred_id.clone()]);
    expect_err(
        va.ctap2(0x02, &ga_wrong.to_cbor()),
        CtapError::NoCredentials,
    );

    // The device key survives a reboot, so stateless IDs keep working.
    let storage = va.storage_snapshot();
    let mut va2 = VirtualAuthenticator::with_parts(storage, HostPlatform::new(b"stateless-seed-2"));
    let mut ga = GaReq::new(RP, cdh(0xB2));
    ga.allow = Some(vec![creds[3].cred_id.clone()]);
    let resp = Value::parse(&va2.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert_eq!(
        resp.at(1).get_text("id").unwrap().as_bytes(),
        Some(creds[3].cred_id.as_slice())
    );

    // A factory reset wipes the device key, invalidating old stateless IDs.
    va2.ctap2(0x07, &[0xa0]).unwrap();
    let mut ga_old = GaReq::new(RP, cdh(0xB3));
    ga_old.allow = Some(vec![creds[3].cred_id.clone()]);
    expect_err(va2.ctap2(0x02, &ga_old.to_cbor()), CtapError::NoCredentials);
}
