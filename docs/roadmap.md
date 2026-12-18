# Roadmap

## Done

* DIY-class chip expansion — **nRF52840**, **CH32V307**, **CH32V208** (this
  milestone): three new chip/board/firmware stacks behind the shared
  `librekey-usb` + `librekey-store` seams, bringing the tree to fifteen
  firmware targets.
  * **nRF52840** (Cortex-M4F, 1 MiB flash): `chips/nrf52840` +
    `boards/nrf52840-dongle` (`boards/nrf52840-dongle.kdl`, PCA10059: SW1 P1.06,
    LD1 P0.06) + `firmware/nrf52840`;
    vendored `embassy-nrf` 0.11 with USB-driver API shim; ExternalXtal HFCLK,
    20 KiB store at top of flash over NVMC (4 KiB erase sectors), hardware RNG
    (`embassy_nrf::rng::Rng`), PID `0x0008`; USB-only (BLE needs nrf-sdc +
    trouble-host later).
  * **CH32V307** (RV32IMAFC, 480 KiB flash): `chips/ch32v307` +
    `boards/ch32v307-devkit` (PA0/PE11) + `firmware/ch32v307`; `ch32-hal`
    `otg_fs` USB OTG FS HID, hardware TRNG (`Rng`, no software fallback), 20 KiB
    store at top of the 236 KiB `USR_1` block, PID `0x0007`; code 116 588 /
    241 664 B.
  * **CH32V208** (RV32IMC, 128 KiB flash, BLE radio not driven): `chips/ch32v208`
    + `boards/ch32v208-devkit` (PA0/PC13) + `firmware/ch32v208`; `ch32-hal`
    `usbd` USB HID, 7.5 KiB compact store, UID+jitter DRBG, PID `0x0006`;
    code 112 330 / 123 392 B.
  * Shared changes: `librekey-board-config` adds the three chips (nRF pin style
    `P0.xx`/`P1.xx`, NVMC flash pin macro, USB-only validation);
    `librekey-usb::now_ms` and board `now_ms` use u64 tick conversion so the
    32 768 Hz RTC1 tick works; `justfile` gains build/flash/check-size recipes
    and `build-all`/`size`/`package` entries; CI matrix + CH32 size budget gate;
    README, `docs/architecture.md`, `vendor/README.md` and per-chip docs
    (`docs/nrf52840.md`, `docs/ch32v307.md`, `docs/ch32v208.md`).
* CTAP 2.1 protocol completion (this milestone): `PinUvAuthToken` permission
  model (`authenticatorClientPIN` 0x09
  `getPinUvAuthTokenUsingPinWithPermissions`: permission bits mc/ga/cm/be/lbw/acfg,
  RP-ID binding, 30 s idle expiry → `PIN_TOKEN_EXPIRED`, permissions reduced to
  `lbw` after a user-presence operation); `hmac-secret` (PIN protocols 1/2,
  one or two 32-byte salts, ECDH with the client’s key agreement key),
  `credBlob` (≤32 bytes stored with the credential), `largeBlobKey`,
  `minPinLength` extension output for whitelisted RP IDs;
  `authenticatorLargeBlobs` (0x0C, chunked get/set, 1024-byte persisted array
  with 16-byte SHA-256 prefix check, `LARGE_BLOB_STORAGE_FULL`/`INTEGRITY_FAILURE`);
  `authenticatorConfig` (0x0D: `toggleAlwaysUv`, `setMinPINLength` with RP
  whitelist and `forceChangePin`; `enableEnterpriseAttestation` rejected);
  packed self-attestation (`fmt: "packed"`, ES256 signature by the credential
  key over authData‖clientDataHash); resident credentials share the global
  signature counter (all assertions use the authenticator-global counter);
  `getInfo` reports FIDO_2_1 first, the new extensions/options (`alwaysUv`,
  `authnrCfg`, `largeBlobs`) and fields `maxSerializedLargeBlobArray`,
  `minPINLength`, `firmwareVersion`, `forcePINChange`, `maxCredBlobLength`,
  `maxRPIDsForSetMinPINLength`, `remainingDiscoverableCredentials`.
  State snapshot is now `LKS` v7 (`MAX_STATE_SNAPSHOT_LEN` 2288) with the
  large-blob array split into an independent two-bank region whenever the
  storage supports it (legacy v6/v5 embedded snapshots, `MAX_STATE_LEN` 3314,
  are accepted and migrated on the next commit); the credential table is 8
  resident slots, the default flash store is 20 KiB (two 4 KiB snapshot banks
  + 4 KiB hot log + two 4 KiB large-blob banks; CH32V203 uses a compact
  7.5 KiB embedded geometry with 14-page banks and 2 hot pages, STM32F411 a
  12 KiB embedded logical store) and `sign_der` encodes ASN.1 DER manually. CTAPHID framing
  follows the spec (initial packet `cmd|0x80`, continuation 7-bit seq, `INIT`
  8-byte nonce). Host tests now cover CBOR/state randomized roundtrips,
  corrupt-snapshot lockout, legacy-snapshot migration, hot-log
  persistence/compaction, channel-scoped assertion/largeBlobs staging and
  multi-transport output filtering — see `docs/development-progress.md`.
  Not done: device-unique attestation certificates (`x5c`), enterprise
  attestation, built-in-UV PIN token subcommands (0x06/0x07 →
  `UNSUPPORTED_OPTION`), individually-attested credential IDs (optional).
* Board abstraction layer (`librekey-board` + `boards/*`, this milestone):
  hardware-independent `BoardInfo` metadata, `RandomSource`, peripheral traits
  (`Buttons`, `KeyMatrix`, `Display`, `Led`, `Fingerprint`), generic
  `ButtonPlatform` and `KeypadOledPlatform` (prompt state machine, PIN entry,
  settings menu, toasts, rendering, LED patterns, display flush retry) and the
  `Board` trait; concrete `boards/ch32v203-ref` and `boards/esp32-devkit`
  crates own pins, drivers, flash store and console; both firmwares' `board.rs`
  were removed and their mains now only add USB HID or native BLE. Host tests
  112 total; CH32 firmware 111776 B code, ESP32-C3 935059 B total (both build
  and link; not yet verified on hardware).
* P4b native BLE backend on **ESP32-C3** (`chips/esp32` + `firmware/esp32`,
  this milestone): `esp-hal` 1.3 + `esp-radio` BLE controller + `trouble-host`
  0.8 stack; FIDO service `0xFFFD` (control point 512 B, status notify,
  control point length, revision `0x20`) with encrypted permissions and an
  extra `encrypted && is_bonded_peer()` check; LE Secure Connections with
  NoInputNoOutput Just Works (no PIN/passkey prompt on headless boards; the
  KeyboardOnly Passkey Entry path remains for keypad boards, 6-digit code typed on the USB Serial/JTAG
  console); `NativeBle: BleBackend` bridging the async stack to the sync
  `Router` loop; `CtapBleBridge` + FIDO frame codec in `librekey-ble::fido`
  (core unchanged); shared `crates/librekey-store` extracted from the
  CH32V203 store; BOOT (GPIO9) opens the 60 s discovery window / confirms
  touch. Firmware builds and links (`librekey-esp32`, ~936 KiB total incl.
  radio blobs, 2 MiB app partition). 15 new host tests (total 93). Known
  limits: no keypad/OLED; hardware bring-up still to do. (Later milestones
  added the persistent flash bond log, local IRK/RPA advertising, Just Works
  pairing and C3 status LEDs; see `development-progress.md`.)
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
  getInfo, makeCredential (ES256, `packed` self-attestation), getAssertion /
  getNextAssertion (allowList and discoverable credentials), clientPIN
  protocol 1 and 2 (8 retries, PIN blocking), reset, credProtect levels 1–3,
  resident credentials (8 slots), snapshot state persistence.
* Host test harness (`librekey-host`: `VirtualAuthenticator`, `HostPlatform`,
  CBOR value tree), 26 integration tests (flows 11, ui_pin 10, router 5) and
  14 core unit tests, crypto known-answer tests. The user-facing desktop
  simulator lives in the sibling project `librepass` (reuses `librekey-core`).
* CH32V203 chip layer: power-loss-safe two-bank + hot-log flash credential
  store (15 host tests with NOR-semantics fake flash), entropy source (UID +
  ADC / timer jitter → SHA-256 DRBG), USB identity + FIDO HID report descriptor.
* CH32V203RBT6 firmware: embassy-executor + embassy-usb HID over `ch32-hal`,
  5 ms ticker, button/LED/keypad/OLED platform, 96 MHz HSI clock. Release
  image 122 820 B in the 123 392 B compact-store code region (572 B spare;
  re-enabling the Chinese UI still needs roughly 4 KiB more headroom).

## Next

> The input-confirmation, on-device PIN, BLE transport (backend-agnostic:
> companion BLE MCU or native MCU BLE) and multi-transport routing work is
> designed in [`design-input-pin-ble.md`](design-input-pin-ble.md) (phases P1-P5);
> P1–P3, the P4a BLE common layer and the board UI (keypad + OLED + menu) are
> implemented, see [`development-progress.md`](development-progress.md).
> Remaining: companion BLE MCU firmware + CH32V203 UART backend, ESP32-C3
> host pairing end-to-end validation, other ESP32-C chips hardware bring-up,
> BLE transport for nRF52840 (nrf-sdc + trouble-host) and CH32V208 (WCH
> controller), WYSIWYS menus/unpair action (P5), and real-hardware bring-up of
> the USB ports (CH32V203/CH32V208/CH32V307, STM32F411, RP2040/RP2350,
> ESP32-P4, nRF52840).

### Hardware bring-up (ESP32-C3)
* Done: C3 release firmware flashed on a LuatOS CORE-ESP32-C3 (DIO flash
  mode, console banner verified). Remaining: verify BOOT discovery window,
  `LibreKey-C3` advertising, Just Works pairing (no passkey prompt), and a
  FIDO2-over-BLE makeCredential/getAssertion from a host.
* Done: persistent flash bond log + local IRK / RPA advertising (15 min
  rotation). Verify bonds survive a reboot and `reset` unbinds.
* Optional: wire the DevKitM-1 WS2812 LED / add OLED+keypad board for
  Numeric Comparison and local UI.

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
* Done: constant-time PIN/token comparison (`crypto::ct_eq`) and volatile
  zeroization of PIN tokens, ECDH shared secrets, session keys and DRBG state;
  fault-injection hardening (verify-after-sign, redundant retry writes) remains.
* Signature counter uses the CTAP2-permitted authenticator-global counter for
  resident credentials; stateless credential IDs carry per-credential counters.

### Protocol features
* Attestation: basic/packed attestation with a device-unique attestation
  certificate (x5c) and enterprise attestation.
* Built-in-UV PIN token subcommands (`getPinUvAuthTokenUsingUvWithPermissions`
  0x06, `getUvRetries` 0x07) once a built-in UV indicator exists.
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
* ESP32-C family expansion: ESP32-C2 / C6 / C61 support (chip feature + pin
  map + target), validated against the same bring-up checklist.
* CI: `cargo test --workspace --exclude librekey-fw-esp32`, `cargo build
  --release --target riscv32imc-unknown-none-elf` for both firmwares, and a
  size-budget check on the ELF.
* Optional: hardware-in-the-loop test harness using a Linux host and
  `python-fido2` over hidraw.