//! CTAP2 flows on the real flash store (`FlashStore`), driven over a
//! NOR-semantics fake flash and rebooted between steps.

mod common;

use common::*;
use librekey_core::authenticator::RESET_WINDOW_MS;
use librekey_core::crypto;
use librekey_core::error::CtapError;
use librekey_core::state::MAX_CREDENTIALS;
use librekey_core::storage::{PAGE_SIZE, Storage};
use librekey_host::value::Value;
use librekey_host::{HostPlatform, VirtualAuthenticator};
use librekey_store::testutil::FakeFlash;
use librekey_store::{BANK_PAGES, FlashStore};

type FlashVa = VirtualAuthenticator<FlashStore<FakeFlash>>;

fn boot(flash: FakeFlash) -> FlashVa {
    VirtualAuthenticator::with_parts(FlashStore::new(flash), HostPlatform::new(b"flash-seed"))
}

/// A copy of the device's flash contents and program/erase counters.
fn flash_of(va: &mut FlashVa) -> FakeFlash {
    va.inner_mut().storage_mut().flash().clone()
}

/// Power cycle: drop the device and boot a new one from the same flash.
fn reboot(mut va: FlashVa) -> FlashVa {
    let flash = flash_of(&mut va);
    boot(flash)
}

/// Flip one payload byte in every programmed snapshot page, so that no
/// complete record is left in either bank.
fn damage_snapshots(flash: &mut FakeFlash) {
    let erased = *FakeFlash::new().page(0);
    for page in 0..2 * BANK_PAGES {
        if *flash.page(page) != erased {
            flash.page_mut(page)[100] ^= 0xFF;
        }
    }
}

fn remaining_slots(va: &mut FlashVa) -> u64 {
    Value::parse(&va.get_info().unwrap())
        .at(0x14)
        .as_u64()
        .unwrap()
}

/// One user-presence assertion of `cred`; the signature must verify against
/// the key registered before any reboot.
fn assert_once(va: &mut FlashVa, cred: &CredentialData, seed: u8) -> AuthData {
    let mut ga = GaReq::new(RP, cdh(seed));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    check_signature(&resp, cred, seed)
}

fn check_signature(resp: &Value, cred: &CredentialData, seed: u8) -> AuthData {
    let auth_data = resp.at(2).as_bytes().unwrap();
    let mut signed = auth_data.to_vec();
    signed.extend_from_slice(&cdh(seed));
    assert!(crypto::verify_der(
        &cred.x,
        &cred.y,
        &signed,
        resp.at(3).as_bytes().unwrap()
    ));
    parse_auth_data(auth_data)
}

#[test]
fn pin_credentials_and_counters_survive_reboot() {
    let mut va = boot(FakeFlash::new());
    assert!(!va.inner().is_state_corrupt());
    let client = setup_pin(&mut va, 2, "123456");
    assert_eq!(get_pin_retries(&mut va), 8);

    let mut mc = McReq::new(RP, b"flash-user");
    mc.rk = true;
    mc.uv = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    let resp = Value::parse(&va.ctap2(0x01, &mc.to_cbor()).unwrap());
    let cred = parse_auth_data(resp.at(2).as_bytes().unwrap())
        .cred
        .unwrap();
    assert_eq!(assert_once(&mut va, &cred, 0x11).sign_count, 1);
    assert_eq!(assert_once(&mut va, &cred, 0x12).sign_count, 2);

    // A login is one hot-log page: neither snapshot bank is rewritten.
    let before = flash_of(&mut va);
    assert_eq!(assert_once(&mut va, &cred, 0x13).sign_count, 3);
    let after = flash_of(&mut va);
    assert_eq!(after.programs() - before.programs(), 1);
    assert_eq!(after.erases(), before.erases());

    // Power cycle: PIN, credential, retry count and signature counter persist.
    let mut va = reboot(va);
    assert!(!va.inner().is_state_corrupt());
    assert_eq!(get_pin_retries(&mut va), 8);
    assert_eq!(assert_once(&mut va, &cred, 0x14).sign_count, 4);

    let mut client = PinClient::key_agreement(2, 9);
    client.connect(&mut va).unwrap();
    expect_err(
        client.get_token_with_permissions(&mut va, "000000", 0x02, Some(RP)),
        CtapError::PinInvalid,
    );
    assert_eq!(get_pin_retries(&mut va), 7);

    // The retry decrement is persisted too (it lives in the hot log).
    let mut va = reboot(va);
    assert_eq!(get_pin_retries(&mut va), 7);
    let mut client = PinClient::key_agreement(2, 9);
    client.connect(&mut va).unwrap();
    expect_err(
        client.get_token_with_permissions(&mut va, "000000", 0x02, Some(RP)),
        CtapError::PinInvalid,
    );
    assert_eq!(get_pin_retries(&mut va), 6);
    client
        .get_token_with_permissions(&mut va, "123456", 0x02, Some(RP))
        .unwrap();
    assert_eq!(get_pin_retries(&mut va), 8);

    // The stored PIN hash and credential key both survived: user verification
    // works and the signature verifies with the registered public key.
    let mut ga = GaReq::new(RP, cdh(0x15));
    ga.allow = Some(vec![cred.cred_id.clone()]);
    ga.uv = true;
    ga.pin = Some(client.pin_auth(&ga.cdh));
    let resp = Value::parse(&va.ctap2(0x02, &ga.to_cbor()).unwrap());
    assert_eq!(check_signature(&resp, &cred, 0x15).sign_count, 5);
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64 - 1);

    // A reset wipes the flash, and the wiped device boots empty.
    assert!(va.now_ms < RESET_WINDOW_MS);
    let resp = va.ctap2(0x07, &[0xa0]).unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));
    let mut va = reboot(va);
    assert!(!va.inner().is_state_corrupt());
    let info = Value::parse(&va.get_info().unwrap());
    assert_eq!(
        info.at(4).get_text("clientPin").unwrap().as_bool(),
        Some(false)
    );
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64);
    let ga = GaReq::new(RP, cdh(0x16));
    expect_err(va.ctap2(0x02, &ga.to_cbor()), CtapError::NoCredentials);
}

#[test]
fn damaged_snapshot_locks_the_device_until_reset() {
    let mut va = boot(FakeFlash::new());
    let client = setup_pin(&mut va, 2, "123456");
    let mut mc = McReq::new(RP, b"damaged-user");
    mc.rk = true;
    mc.uv = true;
    mc.pin = Some(client.pin_auth(&mc.cdh));
    va.ctap2(0x01, &mc.to_cbor()).unwrap();
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64 - 1);

    let mut flash = flash_of(&mut va);
    damage_snapshots(&mut flash);
    let mut va = boot(flash);
    let written = flash_of(&mut va).programs();
    assert!(va.inner().is_state_corrupt());
    va.get_info().unwrap();
    let mut mc = McReq::new(RP, b"after-damage");
    mc.cdh = cdh(0x22);
    expect_err(va.ctap2(0x01, &mc.to_cbor()), CtapError::Processing);
    let mut client = PinClient::key_agreement(2, 8);
    expect_err(client.connect(&mut va), CtapError::Processing);
    // Nothing is written over the damaged snapshot before the reset.
    assert_eq!(flash_of(&mut va).programs(), written);

    assert!(va.now_ms < RESET_WINDOW_MS);
    let resp = va.ctap2(0x07, &[0xa0]).unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));
    assert!(!va.inner().is_state_corrupt());
    let mut mc = McReq::new(RP, b"after-reset");
    mc.cdh = cdh(0x23);
    mc.rk = true;
    va.ctap2(0x01, &mc.to_cbor()).unwrap();
    let mut va = reboot(va);
    assert!(!va.inner().is_state_corrupt());
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64 - 1);
}

#[test]
fn interrupted_first_commit_boots_as_a_fresh_device() {
    let mut store = FlashStore::new(FakeFlash::new());
    store.begin_commit(700).unwrap();
    store.write_page(0, &[0x5Au8; PAGE_SIZE]).unwrap();
    let mut va = boot(store.into_inner());
    assert!(!va.inner().is_state_corrupt());
    va.get_info().unwrap();
    let mut mc = McReq::new(RP, b"first-user");
    mc.cdh = cdh(0x31);
    mc.rk = true;
    va.ctap2(0x01, &mc.to_cbor()).unwrap();
    let mut va = reboot(va);
    assert!(!va.inner().is_state_corrupt());
    assert_eq!(remaining_slots(&mut va), MAX_CREDENTIALS as u64 - 1);
}
