//! `librekey-sim` — host-side simulator CLI for the LibreKey passkey core.
//!
//! Runs the same CTAPHID/CTAP2 protocol code that runs on the CH32V203
//! firmware against an in-memory authenticator (RAM storage + deterministic
//! DRBG + scripted user presence), so the protocol flows can be exercised
//! without hardware.
//!
//! Usage:
//!   librekey-sim info    print the parsed getInfo response
//!   librekey-sim demo    getInfo -> makeCredential -> getAssertion and verify
//!                        the resulting ES256 assertion signature (default)

use std::process::exit;

use librekey_core::cbor::Writer;
use librekey_core::crypto;
use librekey_core::ctap2::{CMD_GET_ASSERTION, CMD_MAKE_CREDENTIAL};
use librekey_host::value::Value;
use librekey_host::{HostError, VirtualAuthenticator};

const RP: &str = "example.com";

fn die(msg: impl std::fmt::Display) -> ! {
    eprintln!("error: {msg}");
    exit(1)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn make_credential_cbor(cdh: &[u8; 32], rp_id: &str, user_id: &[u8], rk: bool) -> Vec<u8> {
    librekey_host::encode(|w: &mut Writer<'_>| {
        // 1 clientDataHash, 2 rp, 3 user, 4 pubKeyCredParams, 7 options
        w.map(5)?;
        w.uint(1)?;
        w.bytes(cdh)?;
        w.uint(2)?;
        w.map(1)?;
        w.text("id")?;
        w.text(rp_id)?;
        w.uint(3)?;
        w.map(2)?;
        w.text("id")?;
        w.bytes(user_id)?;
        w.text("displayName")?;
        w.text("LibreKey Demo")?;
        w.uint(4)?;
        w.array(1)?;
        w.map(2)?;
        w.text("type")?;
        w.text("public-key")?;
        w.text("alg")?;
        w.int(-7)?;
        w.uint(7)?;
        w.map(2)?;
        w.text("rk")?;
        w.bool(rk)?;
        w.text("uv")?;
        w.bool(false)?;
        Ok(())
    })
}

fn get_assertion_cbor(cdh: &[u8; 32], rp_id: &str, allow: &[Vec<u8>]) -> Vec<u8> {
    librekey_host::encode(|w: &mut Writer<'_>| {
        // 1 rpId, 2 clientDataHash, 3 allowList, 5 options
        w.map(4)?;
        w.uint(1)?;
        w.text(rp_id)?;
        w.uint(2)?;
        w.bytes(cdh)?;
        w.uint(3)?;
        w.array(allow.len())?;
        for id in allow {
            w.map(2)?;
            w.text("id")?;
            w.bytes(id)?;
            w.text("type")?;
            w.text("public-key")?;
        }
        w.uint(5)?;
        w.map(1)?;
        w.text("up")?;
        w.bool(true)?;
        Ok(())
    })
}

struct ParsedCredential {
    id: Vec<u8>,
    x: [u8; 32],
    y: [u8; 32],
}

/// Parse attestation authData (rpIdHash | flags | signCount | attested data).
fn parse_make_credential_auth_data(data: &[u8]) -> Result<(u32, ParsedCredential), String> {
    if data.len() < 37 {
        return Err("authData too short".into());
    }
    let flags = data[32];
    if flags & 0x40 == 0 {
        return Err("AT flag not set in authData".into());
    }
    let sign_count = u32::from_be_bytes([data[33], data[34], data[35], data[36]]);
    let mut pos = 37 + 16; // skip AAGUID
    if pos + 2 > data.len() {
        return Err("truncated credential id length".into());
    }
    let id_len = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
    pos += 2;
    if pos + id_len > data.len() {
        return Err("truncated credential id".into());
    }
    let id = data[pos..pos + id_len].to_vec();
    pos += id_len;
    let (key, used) = Value::parse_prefix(&data[pos..]);
    if pos + used != data.len() {
        return Err("unexpected trailing bytes in authData".into());
    }
    // COSE key: -2 = x, -3 = y
    let x = key.at(-2).as_bytes().ok_or("missing x coordinate")?;
    let y = key.at(-3).as_bytes().ok_or("missing y coordinate")?;
    let (x, y): ([u8; 32], [u8; 32]) = (
        x.try_into().map_err(|_| "x is not 32 bytes")?,
        y.try_into().map_err(|_| "y is not 32 bytes")?,
    );
    Ok((
        sign_count,
        ParsedCredential {
            id,
            x,
            y,
        },
    ))
}

fn text_list(v: Option<&Value>) -> String {
    v.and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_text()).collect::<Vec<_>>().join(", "))
        .unwrap_or_default()
}

fn u64_list(v: Option<&Value>) -> String {
    v.and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_u64().map(|n| n.to_string()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .unwrap_or_default()
}

fn cmd_info(va: &mut VirtualAuthenticator) -> Result<(), HostError> {
    let resp = va.get_info()?;
    let info = Value::parse(&resp);
    println!("getInfo ({} bytes):", resp.len());
    println!("  versions:     [{}]", text_list(info.get(1)));
    println!("  extensions:   [{}]", text_list(info.get(2)));
    if let Some(aaguid) = info.get(3).and_then(|v| v.as_bytes()) {
        println!("  aaguid:       {}", String::from_utf8_lossy(aaguid));
    }
    if let Some(opts) = info.get(4) {
        let opt = |k: &str| opts.get_text(k).and_then(|v| v.as_bool()).unwrap_or(false);
        println!(
            "  options:      rk={} up={} plat={} clientPin={}",
            opt("rk"),
            opt("up"),
            opt("plat"),
            opt("clientPin")
        );
    }
    println!("  maxMsgSize:   {}", info.get(5).and_then(|v| v.as_u64()).unwrap_or(0));
    println!("  pinUvAuthProtocols: [{}]", u64_list(info.get(6)));
    println!(
        "  maxCredentialCountInList: {}",
        info.get(7).and_then(|v| v.as_u64()).unwrap_or(0)
    );
    println!(
        "  maxCredentialIdLength:    {}",
        info.get(8).and_then(|v| v.as_u64()).unwrap_or(0)
    );
    println!("  transports:   [{}]", text_list(info.get(9)));
    println!(
        "  minPINLength: {}",
        info.get(0x0C).and_then(|v| v.as_u64()).unwrap_or(0)
    );
    println!(
        "  firmwareVersion: 0x{:06x}",
        info.get(0x0D).and_then(|v| v.as_u64()).unwrap_or(0)
    );
    println!(
        "  remainingDiscoverableCredentials: {}",
        info.get(0x13).and_then(|v| v.as_u64()).unwrap_or(0)
    );
    Ok(())
}

fn cmd_demo(va: &mut VirtualAuthenticator) -> Result<(), HostError> {
    // 1. getInfo
    let info = Value::parse(&va.get_info()?);
    println!(
        "[1/4] getInfo: versions=[{}] extensions=[{}]",
        text_list(info.get(1)),
        text_list(info.get(2))
    );

    // 2. makeCredential (non-resident, UP via the scripted platform)
    let cdh_make = [1u8; 32];
    let mc = make_credential_cbor(&cdh_make, RP, b"demo-user", false);
    let resp = va.ctap2(CMD_MAKE_CREDENTIAL, &mc)?;
    let v = Value::parse(&resp);
    let auth_data_make = v.at(2).as_bytes().ok_or(HostError::Malformed)?;
    let (sign_count, cred) = parse_make_credential_auth_data(auth_data_make).map_err(|e| {
        eprintln!("makeCredential parse error: {e}");
        HostError::Malformed
    })?;
    println!(
        "[2/4] makeCredential: attestation={:?} cred_id={} ({} bytes), signCount={sign_count}",
        v.at(1).as_text().unwrap_or("?"),
        hex(&cred.id),
        cred.id.len()
    );

    // 3. getAssertion with the new credential
    let cdh_get = [2u8; 32];
    let ga = get_assertion_cbor(&cdh_get, RP, std::slice::from_ref(&cred.id));
    let resp = va.ctap2(CMD_GET_ASSERTION, &ga)?;
    let v = Value::parse(&resp);
    let auth_data = v.at(2).as_bytes().ok_or(HostError::Malformed)?;
    let signature = v.at(3).as_bytes().ok_or(HostError::Malformed)?;
    let selected_id = v.at(1).get_text("id").and_then(|x| x.as_bytes()).unwrap_or(&[]);
    if selected_id != cred.id.as_slice() {
        die("getAssertion returned a different credential id");
    }
    println!(
        "[3/4] getAssertion: credential matched, authData={} bytes, signature={} bytes (DER)",
        auth_data.len(),
        signature.len()
    );

    // 4. Verify the ES256 signature over authenticatorData || clientDataHash.
    let mut signed = Vec::with_capacity(auth_data.len() + 32);
    signed.extend_from_slice(auth_data);
    signed.extend_from_slice(&cdh_get);
    if !crypto::verify_der(&cred.x, &cred.y, &signed, signature) {
        die("assertion signature did not verify");
    }
    let flags = auth_data[32];
    println!(
        "[4/4] signature verified (ES256, UP={}, UV={})",
        flags & 0x01 != 0,
        flags & 0x04 != 0
    );
    println!("\nPASS: demo flow completed");
    Ok(())
}

fn main() {
    let cmd = std::env::args().nth(1).unwrap_or_else(|| "demo".to_string());
    let mut va = VirtualAuthenticator::new(b"librekey-sim", 4096);

    let res = match cmd.as_str() {
        "info" => cmd_info(&mut va),
        "demo" => cmd_demo(&mut va),
        "-h" | "--help" | "help" => {
            println!("usage: librekey-sim [info|demo]");
            return;
        }
        other => {
            eprintln!("unknown command: {other} (expected info or demo)");
            exit(2);
        }
    };
    if let Err(e) = res {
        die(format!("{e:?}"));
    }
}