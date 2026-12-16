# LibreKey

A hardware **passkey / FIDO2 authenticator** written in Rust: a portable,
`no_std` CTAPHID + CTAP2 protocol core (`librekey-core`) plus chip ports that
only have to provide flash storage, randomness and user presence.

The first hardware target is the **WCH CH32V203** (QingKe V4B, RV32IMAC, USB
HID) using [`ch32-hal`](https://github.com/ch32-rs/ch32-hal).

> Status: working prototype. The protocol core passes the host end-to-end
> test suite; the CH32V203 firmware builds and is size-checked, but has not
> been validated on physical hardware in this repository yet (see
> `docs/ch32v203.md` → *Hardware bring-up checklist*).

## Repository layout

```
crates/
  librekey-core/     Portable no_std FIDO2/CTAP2 core (CBOR, P-256, AES, SHA-256,
                     CTAPHID link + Router, CTAP2 commands, PIN protocols 1 & 2
                     and onboard PIN (LKS2), credential table, snapshot state)
  librekey-ble/      Backend-agnostic BLE building blocks (BleBackend seam,
                     GATT report split/assembly, pairing/security policy,
                     companion MCU frame protocol)
  librekey-ui/       Pure-logic board UI: 4x3 keypad scanner (debounce/long
                     press), PIN entry, settings menu, SSD1306 128x64
                     framebuffer, 5x7 font and screen renderers
  librekey-host/     Host-side simulator, CBOR value tree, integration tests,
                     and the `librekey-sim` CLI
chips/
  ch32v203/          CH32V203 chip layer: power-loss-safe flash credential store
                     (generic over a tiny PageFlash trait, host-testable) and
                     the hardware bindings (ch32-hal flash, entropy, USB IDs +
                     FIDO HID report descriptor)
firmware/
  ch32v203/          Bare-metal firmware: embassy-executor + embassy-usb HID,
                     ticker, board platform (4x3 keypad PC0-PC6, SSD1306 OLED
                     on I2C1 PB8/PB9, buttons PA0/PA2, LED PC13), onboard PIN
                     mode enabled by default, long-# settings menu
docs/                Architecture, porting guide, CH32V203 notes, design,
                     development progress, roadmap
```

## What the core implements

| Area | Support |
| --- | --- |
| Transport | CTAPHID over 64-byte HID reports: INIT, PING, MSG, LOCK, WINK, CBOR, CANCEL, ERROR, KEEPALIVE |
| CTAP2 | `authenticatorGetInfo`, `authenticatorMakeCredential`, `authenticatorGetAssertion`, `authenticatorGetNextAssertion`, `authenticatorClientPIN` (protocols 2 and 1), `authenticatorReset` |
| Credentials | ES256 (`-7`) with P-256 / SHA-256, stateless credentials in the credential ID, resident (discoverable) credentials up to 16, `excludeList` / `allowList` |
| Extensions | `credProtect` levels 1–3 |
| PIN | 8 retries, `getPINRetries`, `getKeyAgreement`, `setPIN`, `changePIN`, `getPINToken`, protocol 1 (AES-256-CBC) and protocol 2 (HKDF + AES-256-CBC, `pinUvAuthProtocols = [2, 1]`) |
| Attestation | `none` (packed/FIDO attestation not implemented yet) |
| Storage | Atomic snapshot commits (power loss safe), 4096-byte max snapshot |
| User presence | Non-blocking poll with CTAPHID keepalives every 100 ms and a 30 s timeout |

Not implemented yet: `hmac-secret`, `largeBlobs`, `credBlob`, `minPinLength`
extension, attestation statements, `authenticatorConfig`, `getPinUvAuthTokenUsingPinWithPermissions` (only the basic PIN token is issued). See `docs/roadmap.md`.

## Try it on the host

Requires a stable Rust toolchain.

```sh
# Protocol core unit tests (CBOR, crypto, state serialization)
cargo test -p librekey-core --features memory-storage

# End-to-end CTAPHID + CTAP2 flow tests against the virtual authenticator
cargo test -p librekey-host

# Flash credential-store tests (host fake flash with CH32V203 erase pattern)
cargo test -p librekey-ch32v203

# Interactive simulator: info / demo (makeCredential -> getAssertion -> verify)
cargo run -p librekey-host --bin librekey-sim -- info
cargo run -p librekey-host --bin librekey-sim -- demo
```

`librekey-sim demo` prints the credential ID, sign counter and verifies the
returned ES256 assertion signature against the credential public key.

## Build the CH32V203 firmware

Prerequisites: Rust stable, the `riscv32imc-unknown-none-elf` target
(`rustup target add riscv32imc-unknown-none-elf`), and `probe-rs` for flashing.

```sh
# From the workspace root:
cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf
# Output: target/riscv32imc-unknown-none-elf/release/librekey-ch32v203 (~93 KiB)

# Or from the firmware directory (uses firmware/ch32v203/.cargo/config.toml):
cd firmware/ch32v203
cargo build --release
probe-rs run --chip CH32V203RBT6 target/../../target/riscv32imc-unknown-none-elf/release/librekey-ch32v203
```

The git dependencies on `ch32-hal` and `embassy` are pinned by revision in the
`Cargo.toml` files. If GitHub is not reachable directly, fetch through a local
proxy with `CARGO_NET_GIT_FETCH_WITH_CLI=true` and `HTTPS_PROXY=...`.

## Hardware target summary (CH32V203RBT6)

| Item | Value |
| --- | --- |
| MCU | CH32V203RBT6: RV32IMAC QingKe V4B, 128 KiB flash, 64 KiB SRAM |
| Clock | 96 MHz from internal HSI; USB 48 MHz via PLL |
| Code region | 0x00000000..0x0001C000 (112 KiB) |
| Credential store | 0x0801C000..0x08020000 (16 KiB, 2 banks × 32 pages of 256 B) |
| USB | PA11 (D−), PA12 (D+), HID usage page 0xF1D0 usage 0x01, 64-byte IN/OUT reports |
| Button (UP) | PA0, active high, internal pull-down |
| LED | PC13, active low (blinks while waiting for touch / during WINK) |
| Noise input | PA1 (floating ADC input, mixed into the entropy pool at boot) |

Details and caveats (including why the 64 KiB C8T6 variant is not supported
yet, and the placeholder USB VID/PID and AAGUID) are in `docs/ch32v203.md`.
The input-confirmation, on-device PIN, BLE transport and multi-transport
routing design is in `docs/design-input-pin-ble.md`; implementation status,
test counts, firmware size and next steps are tracked in
`docs/development-progress.md`.

## Security notes

* Private keys never leave the device; resident credentials are stored in
  internal flash, non-resident credentials are wrapped in the credential ID
  using a device key derived at runtime from a DRBG. Reset wipes all state.
* The CH32V203 has **no hardware TRNG**. Entropy is derived from the 96-bit
  factory UID, ADC noise on a floating pin and timing jitter feeding a
  SHA-256 DRBG (`librekey-core::crypto::Drbg`). This is a pragmatic prototype
  choice; a production build should add an external TRNG or use a part with
  a hardware RNG.
* Flash writes are not yet protected against read-out or fault injection, and
  there is no secure boot. Do not ship this for high-value accounts as-is.

## License

MIT OR Apache-2.0