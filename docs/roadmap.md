# Roadmap

## Done

* P1–P3 + P4a common layer (commits `ce782c2`, `96cb74c`, `91e3597`): prompt/event
  UI seam + `UiModel`, onboard PIN (LKS2 `uv_mode`, SetFirst/Verify/Change,
  blocking, `uv=true`/`clientPin=false` getInfo), per-transport `CtapHidLink`
  + `Router` (USB + BLE, isolated channels, cross-transport busy/CANCEL), and
  the `librekey-ble` crate (`BleBackend`, GATT report split/assembly,
  `BleSecurityPolicy`, companion frame protocol + ACK/retransmit tracker).
* Board UI (`089a1fa`): `librekey-ui` pure logic (4x3 keypad scanner with
  debounce/long-press, PIN entry, settings menu, SSD1306 128x64 framebuffer +
  5x7 font + renderers) and CH32V203 firmware integration (PC0–PC6 keypad,
  PB8/PB9 I2C1 SSD1306, PA0/PA2 buttons, onboard PIN mode by default, long-# 
  menu with Change PIN and Unpair BLE placeholder). 17 new host tests.
  See [`development-progress.md`](development-progress.md) for details.
* Portable `no_std` CTAPHID + CTAP2 core (`librekey-core`) with:
  getInfo, makeCredential (`none` attestation, ES256), getAssertion /
  getNextAssertion (allowList and discoverable credentials), clientPIN
  protocol 1 and 2 (8 retries, PIN blocking), reset, credProtect levels 1–3,
  resident credentials (16 slots), snapshot state persistence.
* Host test harness (`librekey-host`: `VirtualAuthenticator`, `HostPlatform`,
  CBOR value tree), 26 integration tests (flows 11, ui_pin 10, router 5) and
  14 core unit tests, crypto known-answer tests. The user-facing desktop
  simulator lives in the sibling project `librepass` (reuses `librekey-core`).
* CH32V203 chip layer: power-loss-safe two-bank flash credential store
  (10 host tests with NOR-semantics fake flash), entropy source (UID + ADC /
  timer jitter → SHA-256 DRBG), USB identity + FIDO HID report descriptor.
* CH32V203RBT6 firmware: embassy-executor + embassy-usb HID over `ch32-hal`,
  5 ms ticker, button/LED/keypad/OLED platform, 96 MHz HSI clock. Release
  image ~108.6 KiB (fits the 112 KiB code region with ~3.4 KiB spare).

## Next

> The input-confirmation, on-device PIN, BLE transport (backend-agnostic:
> companion BLE MCU or native MCU BLE) and multi-transport routing work is
> designed in [`design-input-pin-ble.md`](design-input-pin-ble.md) (phases P1-P5);
> P1–P3, the P4a BLE common layer and the board UI (keypad + OLED + menu) are
> implemented, see [`development-progress.md`](development-progress.md).
> Remaining: companion BLE MCU firmware + CH32V203 UART backend, native BLE
> backend (CH32V208), WYSIWYS menus/unpair action (P5), and real-hardware
> bring-up of USB + board UI.

### Hardware bring-up (CH32V203)
* Flash and run on a real CH32V203RBT6 board; verify USB enumeration, browser
  WebAuthn registration/login (e.g. Chromium on Linux), PIN setup and reset.
* Measure USB behaviour during flash commits (bank-switch erase takes tens to
  hundreds of ms with blocking flash ops); if needed, make the store
  operations interrupt-friendly / chunk erases.
* Add a `probe-rs` / `wlink` flashing recipe and an SDI or RTT debug print
  path for bring-up.

### Hardening and compliance
* Replace placeholder USB VID/PID (register a pid.codes PID) and AAGUID
  (FIDO Alliance metadata).
* Add a real entropy source (external TRNG) or a chip with hardware RNG;
  reseed the DRBG from it. Document threat model.
* Enable flash read-out protection (RDP) and consider secure boot.
* Constant-time review of PIN verification and signature paths; zeroize
  sensitive buffers (PIN token, ECDH shared secret) after use.
* Sign-counter handling for resident credentials per CTAP2 requirements.

### Protocol features
* `hmac-secret` extension (HMAC-Secret outputs wrapped with PIN token).
* `largeBlobs` (serialized large-blob array in flash) + `credBlob`.
* `minPinLength` extension and `getPinUvAuthTokenUsingPinWithPermissions`
  (permissions, `pinUvAuthToken` usage limits per command).
* Attestation: basic/packed attestation with a device-unique attestation key.
* `authenticatorConfig` (change PIN via PIN token, force PIN change, etc.).
* Individually-attested credential IDs / ephemeral secrets (CTAP 2.1) as
  optional refinements.

### Size and variants
* Shrink the firmware below 48 KiB so the CH32V203C8T6 (64 KiB flash, 20 KiB
  SRAM) variant can be enabled:
  * drop ECDSA DER verify/encode paths that the firmware does not need;
  * evaluate a smaller P-256 implementation or shared field arithmetic;
  * trim embassy-usb/executor usage (e.g. single future instead of join).
* Add CH32V203G6U6 (32 KiB flash) feasibility study or publish the RBT6-only
  requirement clearly.

### Portability and tests
* Add a second chip port (e.g. CH32V307 or an ESP32-C3/CH32V003-class device
  without USB → SPI HID bridge) to validate the porting guide.
* CI: `cargo test --workspace`, `cargo build --release --target
  riscv32imc-unknown-none-elf`, and a size-budget check on the ELF.
* Optional: hardware-in-the-loop test harness using a Linux host and
  `python-fido2` over hidraw.