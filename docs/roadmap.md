# Roadmap

## Done

* Board abstraction layer (`librekey-board` + `boards/*`, this milestone):
  hardware-independent `BoardInfo` metadata, `RandomSource`, peripheral traits
  (`Buttons`, `KeyMatrix`, `Display`, `Led`, `Fingerprint`), generic
  `ButtonPlatform` and `KeypadOledPlatform` (prompt state machine, PIN entry,
  settings menu, toasts, rendering, LED patterns, display flush retry) and the
  `Board` trait; concrete `boards/ch32v203-ref` and `boards/esp32c3-devkit`
  crates own pins, drivers, flash store and console; both firmwares' `board.rs`
  were removed and their mains now only add USB HID or native BLE. Host tests
  112 total; CH32 firmware 111776 B code, ESP32-C3 935059 B total (both build
  and link; not yet verified on hardware).
* P4b native BLE backend on **ESP32-C3** (`chips/esp32c3` + `firmware/esp32c3`,
  this milestone): `esp-hal` 1.3 + `esp-radio` BLE controller + `trouble-host`
  0.8 stack; FIDO service `0xFFFD` (control point 512 B, status notify,
  control point length, revision `0x20`) with authenticated permissions and an
  extra `encrypted && authenticated` check; LE Secure Connections via
  KeyboardOnly Passkey Entry (6-digit code typed on the USB Serial/JTAG
  console); `NativeBle: BleBackend` bridging the async stack to the sync
  `Router` loop; `CtapBleBridge` + FIDO frame codec in `librekey-ble::fido`
  (core unchanged); shared `crates/librekey-store` extracted from the
  CH32V203 store; BOOT (GPIO9) opens the 60 s discovery window / confirms
  touch. Firmware builds and links (`librekey-esp32c3`, ~936 KiB total incl.
  radio blobs, 2 MiB app partition). 15 new host tests (total 93). Known
  limits: RAM-only bonds, static random address (no RPA), no keypad/OLED/LED,
  hardware bring-up still to do. See [`esp32c3.md`](esp32c3.md).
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
> Remaining: companion BLE MCU firmware + CH32V203 UART backend, ESP32-C3
> hardware bring-up + bond persistence/RPA, other ESP32-C chips / CH32V208,
> WYSIWYS menus/unpair action (P5), and real-hardware bring-up of CH32V203
> USB + board UI.

### Hardware bring-up (ESP32-C3)
* Flash with `espflash --partition-table firmware/esp32c3/partitions.csv` and
  verify the console banner, BOOT discovery window, `LibreKey-C3` advertising,
  Passkey Entry over the serial console, and a FIDO2-over-BLE
  makeCredential/getAssertion from a host.
* Persist trouble-host bonds (flash-backed bond store / partition) and add
  RPA (resolvable private address with IRK) to match the privacy design.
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
* ESP32-C family expansion: ESP32-C2 / C6 / C61 support (chip feature + pin
  map + target), validated against the same bring-up checklist.
* CI: `cargo test --workspace --exclude librekey-fw-esp32c3`, `cargo build
  --release --target riscv32imc-unknown-none-elf` for both firmwares, and a
  size-budget check on the ELF.
* Optional: hardware-in-the-loop test harness using a Linux host and
  `python-fido2` over hidraw.