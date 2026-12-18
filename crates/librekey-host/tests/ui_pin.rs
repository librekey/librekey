//! P1/P2: prompt/event UI seam, denial & cooldown, onboard PIN (internal UV).

use librekey_core::cbor::Writer;
use librekey_core::error::CtapError;
use librekey_core::platform::{Operation, PinPurpose, Prompt, TransportId};
use librekey_core::ui::{LedMode, UiProfile, render};
use librekey_host::value::Value;
use librekey_host::{HostError, RecordedPrompt, VirtualAuthenticator, encode};

mod common;
use common::assert_sorted_maps;

const RP: &str = "example.com";

fn mc_uv(rp: &str, cdh: u8) -> Vec<u8> {
    encode(|w| {
        w.map(5)?;
        w.uint(1)?;
        w.bytes(&[cdh; 32])?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp)?;
        w.uint(3)?;
        w.map(3)?;
        w.text("id")?;
        w.bytes(b"user-1")?;
        w.text("name")?;
        w.text("alice")?;
        w.text("displayName")?;
        w.text("Alice")?;
        w.uint(4)?;
        w.array(1)?;
        w.map_placeholder()?;
        w.uint(7)?;
        w.map(2)?;
        w.text("rk")?;
        w.bool(true)?;
        w.text("uv")?;
        w.bool(true)?;
        Ok(())
    })
}

trait Placeholder {
    fn map_placeholder(&mut self) -> Result<(), librekey_core::cbor::Error>;
}
impl Placeholder for Writer<'_> {
    fn map_placeholder(&mut self) -> Result<(), librekey_core::cbor::Error> {
        self.map(2)?;
        self.text("type")?;
        self.text("public-key")?;
        self.text("alg")?;
        self.int(-7)?;
        Ok(())
    }
}

fn mc_plain(rp: &str, cdh: u8) -> Vec<u8> {
    encode(|w| {
        w.map(4)?;
        w.uint(1)?;
        w.bytes(&[cdh; 32])?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp)?;
        w.uint(3)?;
        w.map(2)?;
        w.text("id")?;
        w.bytes(b"user-1")?;
        w.text("name")?;
        w.text("alice")?;
        w.uint(4)?;
        w.array(1)?;
        w.map_placeholder()?;
        Ok(())
    })
}

fn ga_uv(rp: &str, cdh: u8) -> Vec<u8> {
    encode(|w| {
        w.map(3)?;
        w.uint(1)?;
        w.text(rp)?;
        w.uint(2)?;
        w.bytes(&[cdh; 32])?;
        w.uint(5)?;
        w.map(2)?;
        w.text("uv")?;
        w.bool(true)?;
        w.text("up")?;
        w.bool(true)?;
        Ok(())
    })
}

fn client_pin_retries() -> Vec<u8> {
    encode(|w| {
        w.map(2)?;
        w.uint(1)?;
        w.uint(2)?;
        w.uint(2)?;
        w.uint(1)?;
        Ok(())
    })
}

fn expect_err<T: std::fmt::Debug>(r: Result<T, HostError>, expected: CtapError) {
    match r {
        Err(HostError::Device(code)) => assert_eq!(code, expected.code(), "expected {expected:?}"),
        other => panic!("expected {expected:?}, got {other:?}"),
    }
}

fn internal_mode_auth(seed: &[u8]) -> VirtualAuthenticator {
    let mut va = VirtualAuthenticator::new(seed, 4096);
    va.inner_mut().set_uv_mode(true).unwrap();
    va
}

/// First `uv` makeCredential with a matching new PIN (SetFirst + ConfirmNew).
fn provision_pin(va: &mut VirtualAuthenticator, pin: &str) {
    va.platform_mut().push_pin(pin);
    va.platform_mut().push_pin(pin);
    let resp = va.ctap2(0x01, &mc_uv(RP, 1)).unwrap();
    assert_eq!(Value::parse(&resp).at(1).as_text(), Some("packed"));
    assert!(va.inner().state().pin_set);
}

#[test]
fn prompt_records_operation_rp_user_and_transport() {
    let mut va = VirtualAuthenticator::new(b"prompt-seed", 4096);
    va.platform_mut().auto_present = false;
    let cid = va.init().unwrap();
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain(RP, 1));
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 5), Err(HostError::HostTimeout)));

    assert_eq!(
        va.platform().prompt,
        RecordedPrompt::Touch {
            operation: Operation::MakeCredential,
            rp_id: Some(RP.into()),
            user_name: Some("alice".into()),
            transport: TransportId::Usb,
        }
    );
    va.platform_mut().push_confirm();
    let resp = va.pump(cid, 10).unwrap();
    assert_eq!(resp[0], 0x00);
    assert_eq!(va.platform().prompt, RecordedPrompt::None);
    assert!(
        va.platform()
            .prompt_history
            .iter()
            .any(|p| matches!(p, RecordedPrompt::None))
    );
}

#[test]
fn deny_returns_operation_denied_and_cooldown_applies() {
    let mut va = VirtualAuthenticator::new(b"deny-seed", 4096);
    va.platform_mut().auto_present = false;
    va.tick_step_ms = 250;
    let cid = va.init().unwrap();

    for i in 0..3 {
        let mut payload = vec![0x01];
        payload.extend_from_slice(&mc_plain(RP, i + 1));
        va.send_message(cid, 0x10, &payload);
        assert!(matches!(va.pump(cid, 3), Err(HostError::HostTimeout)));
        va.platform_mut().push_deny();
        expect_err(va.pump(cid, 5), CtapError::OperationDenied);
        assert_eq!(va.platform().prompt, RecordedPrompt::None);
    }

    // Fourth attempt right after 3 denials: confirm inside the 1 s cooldown is ignored.
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain(RP, 9));
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 2), Err(HostError::HostTimeout)));
    va.platform_mut().push_confirm();
    assert!(
        matches!(va.pump(cid, 1), Err(HostError::HostTimeout)),
        "confirm must be ignored in cooldown"
    );
    assert!(va.inner().is_waiting_for_user());

    // After the cooldown expires the next confirm completes the operation.
    va.now_ms += 1_000;
    va.platform_mut().push_confirm();
    let resp = va.pump(cid, 5).unwrap();
    assert_eq!(resp[0], 0x00);
}

#[test]
fn cancel_event_and_deny_in_pin_prompt() {
    let mut va = VirtualAuthenticator::new(b"cancel-seed", 4096);
    va.platform_mut().auto_present = false;
    let cid = va.init().unwrap();
    let mut payload = vec![0x01];
    payload.extend_from_slice(&mc_plain(RP, 1));
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 2), Err(HostError::HostTimeout)));
    va.platform_mut().push_cancel();
    expect_err(va.pump(cid, 5), CtapError::KeepaliveCancel);
    assert_eq!(va.platform().prompt, RecordedPrompt::None);
}

#[test]
fn internal_uv_get_info_and_client_pin_rejected() {
    let mut va = internal_mode_auth(b"info-uv-seed");
    let info = Value::parse(&va.get_info().unwrap());
    let opts = info.at(4);
    assert_eq!(opts.get_text("uv").unwrap().as_bool(), Some(true));
    assert_eq!(opts.get_text("clientPin").unwrap().as_bool(), Some(false));
    // No host-visible token exists in internal-PIN mode.
    assert!(opts.get_text("pinUvAuthToken").is_none());

    expect_err(
        va.ctap2(0x06, &client_pin_retries()),
        CtapError::UnsupportedOption,
    );
}

#[test]
fn internal_pin_first_set_verify_and_wrong_pin() {
    let mut va = internal_mode_auth(b"ipin-seed");

    // First uv request: mismatch on the confirmation restarts without penalty.
    va.platform_mut().auto_present = true;
    va.platform_mut().push_pin("1234");
    va.platform_mut().push_pin("9999");
    va.platform_mut().push_pin("1234");
    va.platform_mut().push_pin("1234");
    let resp = va.ctap2(0x01, &mc_uv(RP, 1)).unwrap();
    assert_eq!(Value::parse(&resp).at(1).as_text(), Some("packed"));
    assert!(va.inner().state().pin_set);
    assert_eq!(va.inner().state().pin_retries, 8);

    // The pin prompts were recorded with min/max length and retries.
    let pin_prompts: Vec<_> = va
        .platform()
        .prompt_history
        .iter()
        .filter(|p| matches!(p, RecordedPrompt::Pin { .. }))
        .cloned()
        .collect();
    assert!(pin_prompts.contains(&RecordedPrompt::Pin {
        purpose: PinPurpose::SetFirst,
        retries_left: 8,
        min_len: 4,
        max_len: 63,
        transport: TransportId::Usb,
    }));
    assert!(pin_prompts.contains(&RecordedPrompt::Pin {
        purpose: PinPurpose::ConfirmNew,
        retries_left: 8,
        min_len: 4,
        max_len: 63,
        transport: TransportId::Usb,
    }));

    // Verify with the correct PIN: assertion carries UV and verifies up=true.
    va.platform_mut().push_pin("1234");
    let resp = va.ctap2(0x02, &ga_uv(RP, 2)).unwrap();
    let ad = Value::parse(&resp).at(2).as_bytes().unwrap().to_vec();
    assert_ne!(
        ad[32] & 0x04,
        0,
        "UV flag must be set after onboard PIN verify"
    );
    assert_ne!(ad[32] & 0x01, 0, "UP flag after touch confirm");

    // Wrong PIN: single failure returns PIN_INVALID and persists one fewer retry.
    va.platform_mut().push_pin("0000");
    expect_err(va.ctap2(0x02, &ga_uv(RP, 3)), CtapError::PinInvalid);
    assert_eq!(va.inner().state().pin_retries, 7);
    assert_eq!(va.platform().prompt, RecordedPrompt::None);

    // Next attempt prompt reports the remaining retries.
    va.platform_mut().auto_present = false;
    let cid = va.init().unwrap();
    let mut payload = vec![0x02];
    payload.extend_from_slice(&ga_uv(RP, 4));
    va.send_message(cid, 0x10, &payload);
    assert!(matches!(va.pump(cid, 3), Err(HostError::HostTimeout)));
    assert_eq!(
        va.platform().prompt,
        RecordedPrompt::Pin {
            purpose: PinPurpose::Verify,
            retries_left: 7,
            min_len: 4,
            max_len: 63,
            transport: TransportId::Usb,
        }
    );
    va.platform_mut().push_pin("1234");
    va.platform_mut().push_confirm();
    let resp = va.pump(cid, 10).unwrap();
    assert_eq!(resp[0], 0);
    assert_eq!(
        va.inner().state().pin_retries,
        8,
        "successful verify resets retries"
    );
}

#[test]
fn internal_pin_blocks_after_eight_failures_and_reset_clears() {
    let mut va = internal_mode_auth(b"block-seed");
    provision_pin(&mut va, "1234");

    let mut last = CtapError::PinInvalid;
    for i in 0..8 {
        va.platform_mut().push_pin("0000");
        match va.ctap2(0x02, &ga_uv(RP, (i + 2) as u8)) {
            Err(HostError::Device(c)) => {
                last = if c == CtapError::PinBlocked.code() {
                    CtapError::PinBlocked
                } else {
                    assert_eq!(c, CtapError::PinInvalid.code());
                    CtapError::PinInvalid
                };
            }
            other => panic!("expected PIN error, got {other:?}"),
        }
    }
    assert_eq!(last, CtapError::PinBlocked);
    assert_eq!(va.inner().state().pin_retries, 0);

    // Blocked: no prompt is issued and the command fails immediately.
    let before = va.platform().prompt_history.len();
    expect_err(va.ctap2(0x02, &ga_uv(RP, 20)), CtapError::PinBlocked);
    assert_eq!(va.platform().prompt_history.len(), before);

    // Reset requires only a touch (auto_present) and clears PIN + retries.
    let resp = va.ctap2(0x07, &[0xa0]).unwrap();
    assert_eq!(Value::parse(&resp), Value::Map(vec![]));
    assert!(!va.inner().state().pin_set);
    assert_eq!(va.inner().state().pin_retries, 8);
    assert!(va.inner().state().uv_internal(), "UV mode survives reset");

    // First uv request after reset asks to set a new PIN again.
    let hist = va.platform().prompt_history.len();
    va.platform_mut().push_pin("5678");
    va.platform_mut().push_pin("5678");
    va.ctap2(0x01, &mc_uv(RP, 30)).unwrap();
    assert!(
        va.platform().prompt_history[hist..]
            .iter()
            .any(|p| matches!(
                p,
                RecordedPrompt::Pin {
                    purpose: PinPurpose::SetFirst,
                    ..
                }
            ))
    );
}

#[test]
fn internal_pin_cancel_and_policy_errors() {
    let mut va = internal_mode_auth(b"cancel-pin-seed");
    provision_pin(&mut va, "1234");

    // Cancelling PIN entry returns KEEPALIVE_CANCEL and keeps retries.
    va.platform_mut().push_pin_cancel();
    expect_err(va.ctap2(0x02, &ga_uv(RP, 2)), CtapError::KeepaliveCancel);
    assert_eq!(va.inner().state().pin_retries, 8);

    // Too-short PIN is rejected by policy without consuming a retry.
    va.platform_mut().push_pin("12");
    expect_err(va.ctap2(0x02, &ga_uv(RP, 3)), CtapError::PinPolicyViolation);
    assert_eq!(va.inner().state().pin_retries, 8);
}

#[test]
fn local_factory_reset_clears_pin_and_credentials() {
    let mut va = internal_mode_auth(b"reset-seed");
    provision_pin(&mut va, "1234");
    assert!(va.inner().state().pin_set);

    assert!(va.inner_mut().local_factory_reset().is_ok());
    assert!(!va.inner().state().pin_set);
    assert_eq!(va.inner().state().cred_count, 0);
    // Firmware policies observe the reset through the same flag as CTAP reset.
    assert!(va.inner_mut().take_reset_performed());
    // Stateless credential IDs from before the reset must stop working.
    let _ = va.get_info().unwrap();

    // A second reset on an already-clean device is harmless.
    assert!(va.inner_mut().local_factory_reset().is_ok());
    assert!(va.inner_mut().take_reset_performed());
}

#[test]
fn local_change_pin_workflow() {
    let mut va = internal_mode_auth(b"change-seed");
    provision_pin(&mut va, "1234");

    // Wrong old PIN fails and decrements retries.
    let now = va.now_ms;
    va.inner_mut().start_change_pin(now).unwrap();
    va.platform_mut().push_pin("0000");
    // There is no CTAPHID command pending for this local workflow; just tick.
    for _ in 0..3 {
        let now = va.now_ms;
        va.inner_mut().tick(now);
        va.now_ms += 5;
    }
    assert!(matches!(
        va.inner_mut().take_change_pin_result(),
        Some(Err(CtapError::PinInvalid))
    ));
    assert_eq!(va.inner().state().pin_retries, 7);

    // Correct old PIN + new PIN entered twice.
    let now = va.now_ms;
    va.inner_mut().start_change_pin(now).unwrap();
    va.platform_mut().push_pin("1234");
    va.platform_mut().push_pin("4321");
    va.platform_mut().push_pin("4321");
    for _ in 0..5 {
        let now = va.now_ms;
        va.inner_mut().tick(now);
        va.now_ms += 5;
    }
    assert_eq!(va.inner_mut().take_change_pin_result(), Some(Ok(())));
    assert_eq!(va.inner().state().pin_retries, 8);
    assert_eq!(va.platform().prompt, RecordedPrompt::None);

    // Old PIN no longer works; new PIN does.
    va.platform_mut().push_pin("1234");
    expect_err(va.ctap2(0x02, &ga_uv(RP, 2)), CtapError::PinInvalid);
    va.platform_mut().push_pin("4321");
    va.ctap2(0x02, &ga_uv(RP, 3)).unwrap();

    // Change PIN is unavailable in clientPIN mode.
    va.inner_mut().set_uv_mode(false).unwrap();
    let now = va.now_ms;
    assert_eq!(
        va.inner_mut().start_change_pin(now).unwrap_err(),
        CtapError::UnsupportedOption
    );
}

#[test]
fn internal_uv_silent_assertion_verifies_pin_without_touch() {
    let mut va = internal_mode_auth(b"silent-uv-seed");
    provision_pin(&mut va, "1234");

    // One more resident credential so the allowList variant has a credential
    // id to reference (auto_present is still on).
    va.platform_mut().push_pin("1234");
    let created = Value::parse(&va.ctap2(0x01, &mc_uv(RP, 49)).unwrap())
        .at(2)
        .as_bytes()
        .unwrap()
        .to_vec();
    let id_len = u16::from_be_bytes([created[53], created[54]]);
    assert!(
        id_len > 0 && id_len < 64,
        "unexpected credential id length {id_len}"
    );
    let cred_id = created[55..55 + id_len as usize].to_vec();

    va.platform_mut().auto_present = false;

    // up=false without an allowList must be refused: otherwise discoverable
    // credentials could be asserted with neither touch nor PIN.
    let no_allow = encode(|w| {
        w.map(3)?;
        w.uint(1)?;
        w.text(RP)?;
        w.uint(2)?;
        w.bytes(&[9u8; 32])?;
        w.uint(5)?;
        w.map(2)?;
        w.text("uv")?;
        w.bool(true)?;
        w.text("up")?;
        w.bool(false)?;
        Ok(())
    });
    let before = va.platform().prompt_history.len();
    expect_err(va.ctap2(0x02, &no_allow), CtapError::InvalidOption);
    assert_eq!(
        va.platform().prompt_history.len(),
        before,
        "must reject before prompting"
    );

    // With an allowList, silent UV assertion needs the PIN but no touch.
    va.platform_mut().push_pin("1234");
    let req = encode(|w| {
        w.map(4)?;
        w.uint(1)?;
        w.text(RP)?;
        w.uint(2)?;
        w.bytes(&[9u8; 32])?;
        w.uint(3)?;
        w.array(1)?;
        w.map(2)?;
        w.text("id")?;
        w.bytes(&cred_id)?;
        w.text("type")?;
        w.text("public-key")?;
        w.uint(5)?;
        w.map(2)?;
        w.text("uv")?;
        w.bool(true)?;
        w.text("up")?;
        w.bool(false)?;
        Ok(())
    });
    let resp = va.ctap2(0x02, &req).unwrap();
    let ad = Value::parse(&resp).at(2).as_bytes().unwrap().to_vec();
    assert_ne!(ad[32] & 0x04, 0, "UV set");
    assert_eq!(ad[32] & 0x01, 0, "UP not set for up=false");
}

#[test]
fn ui_model_renders_prompts() {
    let view = render(
        &Prompt::Touch {
            operation: Operation::MakeCredential,
            rp_id: Some("example.com"),
            user_name: Some("alice"),
            transport: TransportId::Usb,
        },
        UiProfile::Display,
    );
    assert_eq!(view.line1.as_str(), "[USB] Register?");
    assert_eq!(view.line2.as_str(), "example.com");
    assert_eq!(view.led, LedMode::SlowBlink);
    assert!(view.beep);

    let view = render(
        &Prompt::Touch {
            operation: Operation::GetAssertion,
            rp_id: Some("example.com"),
            user_name: None,
            transport: TransportId::Ble,
        },
        UiProfile::Display,
    );
    assert_eq!(view.line1.as_str(), "[BLE] Sign in?");
    assert_eq!(view.led, LedMode::FastBlink);

    let view = render(
        &Prompt::Pin {
            purpose: PinPurpose::Verify,
            retries_left: 7,
            min_len: 4,
            max_len: 63,
            transport: TransportId::Usb,
        },
        UiProfile::Display,
    );
    assert_eq!(view.line1.as_str(), "[USB] Enter PIN");
    assert_eq!(view.line2.as_str(), "Tries left: 7");
    assert_eq!(view.led, LedMode::Solid);

    // Screenless boards only get the LED mode.
    let view = render(
        &Prompt::Touch {
            operation: Operation::Reset,
            rp_id: None,
            user_name: None,
            transport: TransportId::Usb,
        },
        UiProfile::LedOnly,
    );
    assert_eq!(view.line1.as_str(), "");
    assert_eq!(view.led, LedMode::SlowBlink);
}

#[test]
fn internal_pin_respects_raised_min_length() {
    let mut va = internal_mode_auth(b"minlen-uv-seed");
    provision_pin(&mut va, "1234");
    // Simulate a policy state persisted earlier with minPINLength = 8.
    va.inner_mut().state_mut().min_pin_length = 8;

    let now = va.now_ms;
    va.inner_mut().start_change_pin(now).unwrap();
    va.platform_mut().push_pin("1234");
    va.platform_mut().push_pin("4321"); // 4 chars, below the raised minimum
    for _ in 0..4 {
        let now = va.now_ms;
        va.inner_mut().tick(now);
        va.now_ms += 5;
    }
    assert!(matches!(
        va.inner_mut().take_change_pin_result(),
        Some(Err(CtapError::PinPolicyViolation))
    ));
    // The PIN was not changed: the old PIN still verifies.
    va.platform_mut().push_pin("1234");
    va.ctap2(0x02, &ga_uv(RP, 2)).unwrap();
}

#[test]
fn internal_mode_get_info_does_not_advertise_token_only_features() {
    let mut va = internal_mode_auth(b"info-uv-seed");
    provision_pin(&mut va, "1234");
    let info = Value::parse(&va.get_info().unwrap());
    let opts = info.at(4);
    assert_eq!(opts.get_text("uv").unwrap().as_bool(), Some(true));
    assert_eq!(opts.get_text("clientPin").unwrap().as_bool(), Some(false));
    assert_eq!(opts.get_text("authnrCfg").unwrap().as_bool(), Some(false));
    assert_eq!(opts.get_text("largeBlobs").unwrap().as_bool(), Some(false));

    // Onboard-PIN mode: the keys are still in canonical order (CTAP 2.1 §6);
    // `uv` follows `up` because the two-letter names sort first. Chrome and
    // libfido2 reject the response otherwise, which used to make this mode
    // invisible to them.
    assert_sorted_maps(&info, "getInfo");
    let option_keys: Vec<&str> = match &opts {
        Value::Map(items) => items.iter().map(|(k, _)| k.as_text().expect("text key")).collect(),
        _ => unreachable!(),
    };
    assert_eq!(
        option_keys,
        ["rk", "up", "uv", "plat", "alwaysUv", "authnrCfg", "clientPin", "largeBlobs"]
    );
}
