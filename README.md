# LibreKey

A hardware **passkey / FIDO2 authenticator** written in Rust: a portable,
`no_std` CTAPHID + CTAP2 protocol core (`librekey-core`) plus chip ports that
only have to provide flash storage, randomness and user presence.

Fifteen firmwares are supported across three ISAs (RISC-V, ARM and Xtensa),
on nine MCU families:

* **WCH CH32V203** (QingKe V4B, RV32IMAC, USB HID) using
  [`ch32-hal`](https://github.com/ch32-rs/ch32-hal) — keypad/OLED board UI,
  onboard PIN.
* **WCH CH32V208** (QingKe V4C, RV32IMAC, 128 KiB flash, 64 KiB SRAM, USB HID
  on PA11/PA12) using `ch32-hal` — CH32V203-class SoC with a BLE radio that is
  not driven yet (USB-only firmware); compact 7.5 KiB credential store at the
  top of flash, UID+jitter DRBG entropy, confirm PA0, LED PC13; see
  `docs/ch32v208.md`.
* **WCH CH32V307** (QingKe V4F, RV32IMAFC, 480 KiB flash, 64 KiB SRAM, USB
  OTG FS HID) using `ch32-hal` — 20 KiB store at the top of the zero-wait
  `USR_1` block, **hardware TRNG** entropy, confirm PA0, LED PE11; see
  `docs/ch32v307.md`. An optional **CH32V307 + PN532 NFC** board profile adds
  a PN532 module on USART3 (PB10/PB11, HSU target mode, ISO14443-4 PICC) so
  WebAuthn requests can be completed by tapping the phone (`pn532` feature).
* **Nordic nRF52840** (ARM Cortex-M4F, 1 MiB flash, 256 KiB SRAM, USB device
  HID, hardware RNG) using the vendored `embassy-nrf` — nRF52840 Dongle
  (PCA10059) reference: 20 KiB store at the top of flash, SW1 (P1.06) confirm,
  LD1 (P0.06) LED; USB-only for now (BLE transport not wired yet); see
  `docs/nrf52840.md`.
* **Espressif ESP32 BLE family** (RISC-V C2/C3/C5/C6/C61/H2 and Xtensa LX7
  S3) using `esp-hal`
  1.3 + `esp-radio`'s BLE controller + `trouble-host` — native FIDO2-over-BLE
  GATT authenticator, BOOT button + serial console. One chip/board/firmware
  stack parameterized by chip feature: **ESP32-C2** (RV32IMC, UART0 console,
  GPIO9), **ESP32-C3** (RV32IMC, USB Serial/JTAG + UART0 GPIO21/20 mirror,
  GPIO9), **ESP32-C5**
  (RV32IMAC, USB Serial/JTAG, BOOT GPIO28), **ESP32-C6** (RV32IMAC, USB
  Serial/JTAG, GPIO9), **ESP32-C61** (RV32IMAC, USB Serial/JTAG, GPIO9),
  **ESP32-H2** (RV32IMAC, USB Serial/JTAG, GPIO9) and **ESP32-S3** (Xtensa
  LX7, USB Serial/JTAG GPIO20/19, BOOT GPIO0; the S3's USB-OTG controller is
  not used by this BLE firmware). See `docs/esp32.md`.
* **Espressif ESP32-P4** (dual-core RV32IMAFC, USB 2.0 OTG, no BLE radio)
  using `esp-hal` 1.3 USB OTG + `librekey-usb` — USB HID CTAPHID transport on
  the dedicated USB Full-Speed pins (GPIO26/27), hardware RNG, credential
  store in a dedicated 24 KiB `storage` flash partition; see `docs/esp32.md`.
* **STM32F411CE** (ARM Cortex-M4F, 512 KiB flash, USB OTG FS HID) using
  `embassy-stm32` — "Black Pill" board: credential store in three dedicated
  128 KiB flash sectors (two snapshot banks and the hot log), UID+jitter DRBG
  entropy, KEY button + PC13 LED (`ButtonPlatform`, see `docs/stm32f411.md`).
* **Raspberry Pi RP2040** (ARM Cortex-M0+, Raspberry Pi Pico, USB device HID)
  using `embassy-rp` — credential store in the top 20 KiB of the 2 MiB QSPI
  flash (cold banks + hot metadata, one 4 KiB sector each), flash-UID+JEDEC+jitter DRBG entropy,
  GPIO15 button + GPIO25 LED (`ButtonPlatform`, see `docs/rp2040.md`).
* **Raspberry Pi RP2350** (ARM Cortex-M33, Raspberry Pi Pico 2, USB device
  HID) using `embassy-rp` — credential store in the top 20 KiB of the 4 MiB
  QSPI flash (the same five-sector layout as the RP2040 port), hardware TRNG,
  GPIO15 button + GPIO25 LED (`ButtonPlatform`).

> Status: working prototype. The protocol core passes the host end-to-end
> test suite (269 tests). A clean build on 2026-12-18 links all 15 firmware
> variants; the CH32V203 image fits its flash budget with 80 bytes to spare
> (see `docs/improvement-plan.md`). ESP32-C3 on the LuatOS
> CORE-ESP32-C3 board has been flashed and its console boot log verified, but
> end-to-end host pairing/WebAuthn and the CH32V203 / CH32V208 / CH32V307 /
> STM32F411 / RP2040 / RP2350 / nRF52840 boards still await real-hardware
> validation (see their `docs/*.md` → *Bring-up checklist*). CH32V203,
> CH32V208, STM32F411 and RP2040 lack a hardware TRNG; their entropy is
> UID/jitter-seeded DRBG and should be upgraded for production. CH32V208 and
> nRF52840 firmwares are USB-only (BLE transport not wired yet); CH32V307 and
> nRF52840 use the on-chip hardware RNG.

## Repository layout

```
crates/
  librekey-core/     Portable no_std FIDO2/CTAP2 core (CBOR, P-256, AES, SHA-256,
                     CTAPHID link + Router, CTAP2 commands, PIN protocols 1 & 2
                     and onboard PIN (LKS v7 state snapshot + hot metadata log), resident credential table, stateless credential IDs)
  librekey-store/    Shared two-bank snapshot + hot-record log flash credential
                     store (no_std, host-tested with NOR-semantics fake flash)
  librekey-ble/      Backend-agnostic BLE building blocks (BleBackend seam,
                     GATT report split/assembly, pairing/security policy,
                     companion MCU frame protocol, FIDO-over-BLE frames +
                     CtapBleBridge)
  librekey-nfc/      Backend-agnostic CTAP2-over-NFC (ISO 7816-4 APDU) logic:
                     FIDO applet AID selection/deselection, short/extended
                     APDUs, command/response chaining, 9100 polling, timeouts
                     (device-side NfcServer + host-side NfcClient)
  librekey-pn532/    no_std zero-dep PN532 HSU/UART driver + target-mode
                     state machine (ISO14443-4 Type A PICC: TgInitAsTarget,
                     TgGetData/TgSetData, 258-byte extended frames, ACK state)
  librekey-ui/       Pure-logic board UI: 4x3 keypad scanner (debounce/long
                     press), PIN entry, settings menu, SSD1306 128x64
                     framebuffer, 5x7 font and screen renderers
  librekey-board/    Board abstraction (no_std, host-tested): BoardInfo
                     metadata, RandomSource, peripheral traits (Buttons,
                     KeyMatrix, Display, Led, Fingerprint), reusable platforms
                     ButtonPlatform and KeypadOledPlatform, Board trait
  librekey-host/     Host-side test harness: VirtualAuthenticator, HostPlatform,
                     CBOR value tree, integration tests
  librekey-schematic/ Host tool: KDL v2 schematic definitions -> SVG, PNG via
                     headless Chrome (official `kdl` crate); renders docs/schematics
  librekey-board-config/ Host+CLI crate: parses/validates KDL board profiles
                     (boards/*.kdl), queries fields for scripts/host tools and
                     generates Rust constants/macros for every board crate
                     (ESP32 BLE family, ESP32-P4 and the CH32V203/CH32V208/
                     CH32V307/STM32F411/RP2040/RP2350/nRF52840 USB boards)
  librekey-usb/      Shared USB CTAPHID stack (embassy-usb): UsbIdentity,
                     TransportBuffers and run_ctaphid() used by the
                     CH32V203 / CH32V208 / CH32V307 / STM32F411 / RP2040 /
                     RP2350 / nRF52840 firmwares, plus
                     `next::run_ctaphid` for embassy-usb 0.7 / esp-hal 1.3
                     USB OTG on ESP32-P4
chips/
  ch32v203/          CH32V203 chip layer: flash store shim (re-exports
                     librekey-store) and hardware bindings (ch32-hal flash,
                     entropy, USB IDs + FIDO HID report descriptor)
  ch32v208/          CH32V208 chip layer: compact 7.5 KiB store at top of
                     128 KiB flash, ch32-hal usbd (PA11/PA12), UID+jitter
                     DRBG entropy, USB IDs (PID 0x0006) + HID desc
  ch32v307/          CH32V307 chip layer: 20 KiB store at top of 236 KiB
                     USR_1 block, ch32-hal otg_fs (PA11/PA12), hardware TRNG
                     entropy (no software fallback), USB IDs (PID 0x0007) + HID desc
  nrf52840/          nRF52840 chip layer: 20 KiB store at top of 1 MiB flash
                     over NVMC, embassy-nrf hardware RNG entropy, embassy-nrf
                     USB driver, USB IDs (PID 0x0008) + HID desc
  esp32/             ESP32 BLE family chip layer (features esp32c2/c3/c5/
                     c6/c61/h2/s3; RISC-V + Xtensa LX7): store geometry (4 KiB sectors), hardware RNG
                     + FlashRegion PageFlash, native BLE backend (esp-radio +
                     trouble-host GATT 0xFFFD, NativeBle: BleBackend, SMP
                     pairing), per-chip CHIP_NAME and BLE device name
  stm32f4/           STM32F4 (ARM Cortex-M4F) chip layer: store geometry in
                     flash sectors 5–7 (two bank sectors + one hot-log sector), HwFlash
                     over embassy-stm32, UID+jitter DRBG, USB IDs (PID 0x0009) + HID desc
  rp/                RP2040 (ARM Cortex-M0+) chip layer: store in top 20 KiB
                     of 2 MiB QSPI flash (one 4 KiB sector per bank/hot log), HwFlash
                     over embassy-rp, UID/JEDEC+jitter DRBG, USB IDs + HID desc
  rp2350/            RP2350 (ARM Cortex-M33) chip layer: store in top 20 KiB
                     of 4 MiB QSPI flash, HwFlash over embassy-rp (rp235xa),
                     hardware TRNG entropy, USB IDs + HID desc
  esp32p4/           ESP32-P4 (dual-core RV32IMAFC) chip layer: 4 KiB flash
                     sector store in the 24 KiB `storage` partition, hardware
                     RNG, USB identity (PID 0x0005)
boards/
  *.kdl              KDL v2 board profiles (chip, target, flash size/mode,
                     transports, console/BOOT/LED pins, storage, pairing IO);
                     shared by the ESP32 board build.rs, justfile, package.sh
                     and host tools (librekey-board-config CLI)
  ch32v208-devkit/   CH32V208 devkit board: top-of-flash 7.5 KiB FlashStore,
                     USB-only ButtonPlatform, confirm PA0 (active high),
                     LED PC13 (active low), boot-jitter entropy helper;
                     BOARD_INFO/pin macros from boards/ch32v208-devkit.kdl
  ch32v307-devkit/   CH32V307 devkit board: top-of-USR_1 20 KiB FlashStore,
                     USB-only ButtonPlatform, confirm PA0, LED PE11,
                     hardware TRNG (`RngIrqs`); BOARD_INFO/pin macros from
                     boards/ch32v307-devkit.kdl
  ch32v307-pn532/    CH32V307 + PN532 NFC board: devkit plus USART3 (PB10/PB11,
                     115200 8N1) HSU driver (`Pn532Uart: ByteIo`), board
                     transports USB + NFC; BOARD_INFO/pin macros from
                     boards/ch32v307-pn532.kdl
  nrf52840-dongle/   nRF52840 Dongle (PCA10059): top-of-flash 20 KiB
                     FlashStore over NVMC, USB-only ButtonPlatform, confirm
                     SW1 P1.06 (active low), LED LD1 P0.06 (active low),
                     hardware RNG; BOARD_INFO/pin macros from
                     boards/nrf52840-dongle.kdl
  ch32v203-ref/      CH32V203 reference board: Ch32v203RefPins/Board wiring
                     flash store, ADC-jitter entropy, 4x3 keypad PC0..PC6,
                     buttons PA0/PA2, SSD1306 OLED I2C1 PB8/PB9, LED PC13 and
                     a KeypadOledPlatform (onboard PIN, settings menu);
                     BOARD_INFO/pin macros generated from boards/ch32v203-ref.kdl
  esp32-devkit/      ESP32 BLE board crate (chip features + `board-*`
                     profile features): build.rs generates BOARD_INFO/
                     BOARD_FLASH_MODE/READY_BANNER and pin macros from the
                     selected boards/*.kdl profile; owns partition lookup +
                     20 KiB `storage` FlashStore + 4 KiB bond log (24 KiB partition), BOOT
                     ButtonPlatform, Console and optional StatusLeds (default
                     C3 profile is luatos-core-esp32c3: DIO flash, USB + UART0
                     GPIO21/20, D4/D5 LEDs)
  stm32f411-blackpill/ STM32F411CEU6 Black Pill: FlashStore in sectors 5–7,
                     UID+jitter DRBG, KEY button PA0, LED PC13, ButtonPlatform;
                     BOARD_INFO/pin macros generated from its KDL profile
  rp2040-pico/       Raspberry Pi Pico: FlashStore in top 20 KiB, flash-UID
                     DRBG, confirm GPIO15, LED GPIO25, ButtonPlatform;
                     BOARD_INFO/pin macros generated from its KDL profile
  rp2350-pico/       Raspberry Pi Pico 2 (RP2350): FlashStore in top 20 KiB
                     of 4 MiB flash, hardware TRNG, confirm GPIO15, LED GPIO25,
                     ButtonPlatform; BOARD_INFO/pin macros from its KDL profile
  esp32p4-devkit/    ESP32-P4 reference board: 24 KiB `storage` flash
                     partition, confirm GPIO35 (active low), status LED GPIO2,
                     ButtonPlatform; board hands USB_FS/GPIO27/GPIO26 to the
                     firmware; BOARD_INFO/pin macros from boards/esp32p4-devkit.kdl
firmware/
  ch32v203/          Bare-metal firmware: embassy-executor + embassy-usb HID,
                     5 ms/event loop; all pins/UI live in the board crate
  ch32v208/          CH32V208 firmware (riscv32imc): ch32-hal usbd + embassy-
                     usb HID via librekey-usb, 96 MHz HSI, 5 ms loop
  ch32v307/          CH32V307 firmware (riscv32imafc): ch32-hal otg_fs +
                     embassy-usb HID via librekey-usb, hardware TRNG, 5 ms loop;
                     `pn532` feature runs NfcService + Pn532Target on USART3
  nrf52840/          nRF52840 firmware (thumbv7em-none-eabihf): embassy-nrf
                     + executor, USB device HID via librekey-usb, ExternalXtal
                     HFCLK, hardware RNG, custom memory.x copied by build.rs
  esp32/             ESP32 BLE family firmware: esp-hal 1.3 + esp-radio BLE
                     + trouble-host, NativeBle + BleSecurityPolicy loop; chip-
                     independent main (board owns pins/console, returns BT and
                     TIMG0); built once per chip feature (C2/C3/C5/C6/C61/H2/S3)
  stm32f411/         STM32F411 firmware: embassy-stm32 + embassy-executor,
                     USB OTG FS HID (PA11/PA12), HSI→PLL 48 MHz, 5 ms loop
  rp2040/            RP2040 firmware: embassy-rp + embassy-executor, USB
                     device HID, boot2 + custom memory.x, 5 ms loop
  rp2350/            RP2350 firmware: embassy-rp (rp235xa) + embassy-executor,
                     USB device HID via librekey-usb, IMAGE_DEF + custom
                     memory.x, hardware TRNG, 5 ms loop
  esp32p4/           ESP32-P4 USB-HID firmware: esp-hal 1.3 + esp-rtos,
                     Usb::new_fs(GPIO26/27) + esp-hal embassy-usb OTG driver +
                     librekey-usb::next, hardware RNG, 5 ms loop
vendor/              Minimal USB-driver API shims for embassy-stm32 /
                     embassy-rp / embassy-nrf crates.io releases (see
                     vendor/README.md)
docs/                Architecture, porting guide, CH32V203 / CH32V208 /
                     CH32V307 / ESP32 BLE family / STM32F411 / RP2040 /
                     nRF52840 notes, design, development progress, roadmap;
                     schematics/ holds KDL schematic sources rendered to
                     SVG/PNG
```

## What the core implements

| Area | Support |
| --- | --- |
| Transport | CTAPHID over 64-byte HID reports: INIT, PING, WINK, CBOR, CANCEL, ERROR, KEEPALIVE. MSG (CTAP1/U2F) and LOCK are not implemented and are answered with `ERR_INVALID_CMD`. A CANCEL on the broadcast CID cancels the pending request of that transport; a CANCEL is never answered itself |
| CTAP2 | `authenticatorGetInfo`, `authenticatorMakeCredential`, `authenticatorGetAssertion`, `authenticatorGetNextAssertion`, `authenticatorClientPIN` (protocols 2 and 1), `authenticatorReset`, `authenticatorLargeBlobs` (0x0C), `authenticatorConfig` (0x0D, `toggleAlwaysUv` / `setMinPINLength`) |
| Credentials | ES256 (`-7`) with P-256 / SHA-256, `excludeList` / `allowList`. Discoverable (resident) credentials occupy one of 8 resident table slots in the flash snapshot. Non-discoverable credentials are stateless: private key, RP hash, credProtect level and credBlob are AES-256-CBC encrypted and HMAC-SHA256 authenticated into a 145-byte credential ID with the device key, so they consume no slots and do not touch flash on registration. All assertions report the authenticator's global signature counter. |
| Extensions | `credProtect` levels 1–3, `hmac-secret` (PIN protocol 1/2, one or two 32-byte salts), `credBlob` (≤32 bytes), `largeBlobKey`, `minPinLength` (only for RP IDs whitelisted by `setMinPINLength`) |
| PIN | 8 retries, `getPINRetries`, `getKeyAgreement`, `setPIN`, `changePIN`, `getPINToken`, `getPinUvAuthTokenUsingPinWithPermissions` (0x09; permission bits mc/ga/cm/be/lbw/acfg, RP-ID binding, 30 s idle timeout, permissions reduced to `lbw` after UP), protocol 1 (AES-256-CBC) and protocol 2 (HKDF + AES-256-CBC, `pinUvAuthProtocols = [2, 1]`). `getPINToken` and 0x09 accept a request without `pinUvAuthParam`, as CTAP 2.1 specifies. `getInfo` advertises `pinUvAuthToken` in clientPIN mode. Three consecutive wrong PINs answer `CTAP2_ERR_PIN_AUTH_BLOCKED` until power cycle |
| Reset | Touch-confirmed `authenticatorReset`. On boards without a display it is refused with `CTAP2_ERR_NOT_ALLOWED` once 10 s have passed since power-up |
| Attestation | `packed` self-attestation (ES256 signed by the credential key; no device-unique batch certificate yet) |
| Large blobs | Serialized large-blob array persisted in state (max 1024 bytes, chunked get/set with integrity check), `getInfo` option `largeBlobs=true` in clientPIN mode (false in internal-PIN mode, where no `pinUvAuthToken` can be obtained) |
| Storage | Atomic snapshot commits (power loss safe), versioned LKS v7 snapshot (legacy LKS v6 and v5 accepted on load), 2288-byte max snapshot (3314 bytes where the large-blob array is embedded, i.e. on storage without a dedicated blob region such as the STM32F411), two 4 KiB banks + 4 KiB hot-record log (CH32V203: 7.5 KiB compact geometry) |
| User presence | Non-blocking poll with CTAPHID keepalives every 100 ms and a 30 s timeout |

The reset window, the PIN lockout, the optional `pinUvAuthParam`, the
`pinUvAuthToken` option and the broadcast-CANCEL rule were added on 2026-12-18.
They are verified by the host test suite only: none has been exercised against
a real WebAuthn client (see `docs/improvement-plan.md`).

Not implemented yet: device-unique attestation certificates (basic/packed
`x5c`), enterprise attestation (`enableEnterpriseAttestation` returns
`INVALID_PARAMETER`), built-in-UV PIN token subcommands (0x06/0x07 return
`UNSUPPORTED_OPTION`), and individually-attested credential IDs / ephemeral
secrets (optional CTAP 2.1 refinements). See `docs/roadmap.md`.

## Try it on the host

Requires a stable Rust toolchain. The tree was last measured with Rust 1.100.1,
the version CI installs; there is no `rust-toolchain.toml`, so a local build may
use another release.

```sh
# Protocol core unit tests (CBOR, crypto, state serialization)
cargo test -p librekey-core --features memory-storage

# End-to-end CTAPHID + CTAP2 flow tests against the virtual authenticator
cargo test -p librekey-host

# Flash credential-store tests (host fake flash with NOR semantics)
cargo test -p librekey-store
cargo test -p librekey-ble
cargo test -p librekey-nfc
cargo test -p librekey-pn532
cargo test -p librekey-host --test nfc

# Whole workspace host tests (exclude the RISC-V-only ESP32 firmware: its
# esp-hal enables critical-section/restore-state-u32, clashing with ch32-hal)
cargo test --workspace --offline --exclude librekey-fw-esp32
```

The user-facing desktop simulator lives in the sibling project
[`librepass`](../librepass) (reuses `librekey-core`; encrypted vault, WebAuthn
register/login, TCP + virtual HID transports). `librekey-host` in this
repository is only the test harness (`VirtualAuthenticator` + `HostPlatform`)
used by the integration tests.

## Schematics

Board wiring and the software/board architecture are defined as KDL v2 text
sources under [`docs/schematics/`](docs/schematics/) and rendered by the host
crate [`crates/librekey-schematic`](crates/librekey-schematic) (official `kdl`
crate; SVG, then PNG via headless Chrome). Run `just schematics` to regenerate.

| Source | Rendered |
| --- | --- |
| [`ch32v203-ref-schematic.kdl`](docs/schematics/ch32v203-ref-schematic.kdl) | [`PNG`](docs/schematics/ch32v203-ref-schematic.png) · [`SVG`](docs/schematics/ch32v203-ref-schematic.svg) |
| [`esp32c3-devkit-schematic.kdl`](docs/schematics/esp32c3-devkit-schematic.kdl) | [`PNG`](docs/schematics/esp32c3-devkit-schematic.png) · [`SVG`](docs/schematics/esp32c3-devkit-schematic.svg) |
| [`architecture-overview.kdl`](docs/schematics/architecture-overview.kdl) | [`PNG`](docs/schematics/architecture-overview.png) · [`SVG`](docs/schematics/architecture-overview.svg) |
| [`ch32v307-pn532-schematic.kdl`](docs/schematics/ch32v307-pn532-schematic.kdl) | [`PNG`](docs/schematics/ch32v307-pn532-schematic.png) · [`SVG`](docs/schematics/ch32v307-pn532-schematic.svg) |

Seven built-in themes (`paper`, `blueprint`, `dark`, `mono`, `pinout`, `sketch`, `pixel`) are selected per document
with `style="…"` or from the CLI with `--style` / `--themes`. The documentation diagrams
in `docs/schematics/*.kdl` use `style="pixel"` (8-bit style); previews of the architecture
diagram in every theme live in `docs/schematics/styles/`.

KDL node reference, palette and CLI: [`docs/schematics/README.md`](docs/schematics/README.md).

## Recipes (`justfile`)

Everyday build / test / package / flash tasks are wrapped in a
[`justfile`](justfile) (`just` 1.x; run `just` to list recipes):

| Recipe | What it does |
| --- | --- |
| `just doctor` | Check the installed Rust targets (`riscv32imc`, `riscv32imac`, `riscv32imafc`, `thumbv7em`, `thumbv6m`, `thumbv8m.main`, `xtensa-esp32s3` via `cargo +esp`) and flashing/packaging tools (`probe-rs`, `wlink`, `espflash`) |
| `just test` | Host tests (`cargo test --workspace --exclude librekey-fw-esp32`; add `CARGO_FLAGS=--offline` to go offline) |
| `just build` / `build-ch32` / `build-esp32` / `build-esp32c3` | Build CH32V203 + ESP32-C3 release firmware ELFs (or one of them) |
| `just build-esp32-all` / `build-esp32c2` / `build-esp32c5` / `build-esp32c6` / `build-esp32c61` / `build-esp32h2` / `build-esp32s3` | Build every ESP32 BLE chip firmware, or one chip alone (chip/target/board feature come from `boards/*.kdl`; S3 needs `espup install` and builds with `cargo +esp -Zbuild-std=core,alloc`) |
| `just boards` / `board-check` / `board-field <profile> <field>` | List KDL board profiles, validate all `boards/*.kdl`, or print one field (e.g. `flash.mode`) |
| `just check-esp32-all` | `cargo check` the ESP32 chip layer for all seven chips (six RISC-V + Xtensa S3) |
| `just build-esp32p4` | Build the ESP32-P4 USB-HID firmware (`riscv32imafc-unknown-none-elf`) |
| `just build-all` / `build-stm32` / `build-rp` / `build-rp2350` | Build all fifteen firmwares, or the ARM STM32F411 / RP2040 / RP2350 firmware alone |
| `just size` | Show ELF section sizes (uses `llvm-size` when available) |
| `just package` | Build all firmwares and bundle `dist/librekey-<version>-<rev>.tar.gz` |
| `just flash-ch32` | Flash CH32V203 with `probe-rs` (`--chip CH32V203RBT6`), then reset |
| `just flash-ch32-wlink` | Flash CH32V203 with the ch32-rs `wlink` CLI (WCH-LinkE) |
| `just flash-esp32 [port]` | Flash ESP32-C3 with `espflash` using the selected KDL profile's `flash.mode` (`dio` for luatos-core-esp32c3) and `firmware/esp32/partitions.csv`, then monitor; auto-selects the single `/dev/cu.wchusbserial*` CH343 port, and `MONITOR=0` skips the monitor |
| `just flash-esp32-chip <chip> [port]` | Flash + monitor another ESP32 BLE chip (`esp32c2/c5/c6/c61/h2/s3`) with the matching `--chip`, passing `--flash-mode` only when that chip's KDL profile sets a non-default mode |
| `just flash-stm32` | Flash STM32F411 with `probe-rs` over ST-Link/SWD (`--chip STM32F411CEUx`), then reset |
| `just flash-rp` | Flash RP2040 with `probe-rs` over SWD (`--chip RP2040`), then reset |
| `just monitor-esp32 [port]` | Attach the ESP32 serial monitor |
| `just schematics` | Render `docs/schematics/*.kdl` to SVG + PNG (`librekey-schematic`; PNG needs headless Chrome/Chromium) |
| `just schematics-styles` | Render the architecture overview in all themes (plus CH32 pinout/sketch/pixel previews) to `docs/schematics/styles/` |
| `just clean` / `clean-dist` | Remove `target/` + `dist/`, or only `dist/` |

Environment overrides: `CARGO_FLAGS="--offline"` is appended to every cargo
call; `BAUD=921600` sets the ESP32 flashing baud rate; `ESP32C3_BOARD=esp32c3-devkit`
(and `ESP32C2_BOARD`, `ESP32C5_BOARD`, `ESP32C6_BOARD`, `ESP32C61_BOARD`,
`ESP32H2_BOARD`, `ESP32S3_BOARD`) selects a KDL board profile for builds, flashing and packaging
(defaults: `luatos-core-esp32c3` for C3, `<chip>-devkit` otherwise).

`just package` produces `dist/librekey-<version>-<rev>/` with:

* `librekey-ch32v203.elf`, `librekey-ch32v203.bin` (flat flash image),
  `librekey-ch32v203.hex` (Intel HEX);
* `librekey-esp32{2,3,5,6,61,h2,s3}.elf` and `librekey-esp32p4.elf` (one ELF
  per ESP32 chip), plus `librekey-<chip>-merged.bin` (bootloader + partition
  table + app, flash at `0x0`) for each chip when `espflash` is installed
  (ESP32-P4 uses `firmware/esp32p4/partitions.csv`);
* `partitions.csv`, `README.md`, `docs/{architecture,ch32v203,esp32}.md`, plus
  the STM32F411 / RP2040 docs and ELFs, `BUILD-INFO.txt` (commit, Rust version,
  file sizes, section tables) and `SHA256SUMS`;
* the same directory packed as `dist/librekey-<version>-<rev>.tar.gz`.

## Build the CH32V203 firmware

Prerequisites: Rust stable, the `riscv32imc-unknown-none-elf` target
(`rustup target add riscv32imc-unknown-none-elf`), and `probe-rs` for flashing.

```sh
# From the workspace root:
cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf
# Output: target/riscv32imc-unknown-none-elf/release/librekey-ch32v203
# (123,312 bytes of flash in a clean build: 80 bytes under the code-region budget)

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
| Code region | 0x00000000..0x0001E200 (123 392 B, 120.5 KiB) |
| Credential store | 0x0801E200..0x08020000 (7.5 KiB: 2 banks × 14 pages + 2 hot-log pages of 256 B) |
| USB | PA11 (D−), PA12 (D+), HID usage page 0xF1D0 usage 0x01, 64-byte IN/OUT reports |
| Button (UP) | PA0, active high, internal pull-down |
| LED | PC13, active low (blinks while waiting for touch / during WINK) |
| Noise input | PA1 (floating ADC input, mixed into the entropy pool at boot) |

Details and caveats (including why the 64 KiB C8T6 variant is not supported
yet, and the placeholder USB VID/PID and AAGUID) are in `docs/ch32v203.md`.

## Build the ESP32 BLE firmware

The ESP32 BLE family (RISC-V C2/C3/C5/C6/C61/H2 plus Xtensa LX7 S3) has
BLE 5.x and uses BLE as the host transport: the host transport is
FIDO2 over BLE, exposed as a native GATT service (`0xFFFD`) by `esp-radio`'s
BLE controller + `trouble-host`; USB Serial/JTAG (C3/C5/C6/C61/H2) or UART0
(C2, and mirrored on C3 TX GPIO21 / RX GPIO20 for the LuatOS CORE-ESP32-C3
CH343 USB-UART bridge) is a console for logs; BLE pairing uses Just Works
(no PIN/passkey prompt, headless board). Hardware wiring (including the
LuatOS CORE-ESP32-C3 `flash.mode "dio"`, since GPIO12/13 are LEDs rather than
flash IO) comes from the KDL profile in `boards/luatos-core-esp32c3.kdl`; the
`esp32c3-devkit` profile has no LEDs and leaves the flash mode at the chip
default. On the LuatOS CORE-ESP32-C3 board
those pins drive the active-high status LEDs: D4 (GPIO12) is a 1 Hz heartbeat,
D5 (GPIO13) is off when idle, blinks at 2 Hz while advertising, is solid when
a BLE host is connected, and blinks at 5 Hz during a pairing prompt.
BOOT confirms touch prompts and opens the 60 s BLE discovery window when idle
(GPIO9; GPIO28 on ESP32-C5).

Prerequisites: Rust stable,
`rustup target add riscv32imc-unknown-none-elf riscv32imac-unknown-none-elf`,
[`espflash`](https://github.com/esp-rs/espflash), and for ESP32-S3 the
Espressif Xtensa Rust toolchain (`cargo install espup --locked && espup install
--targets esp32s3`; the justfile sources `~/export-esp.sh` and passes
`-Zbuild-std=core,alloc` automatically).

```sh
# ESP32-C3 (default chip feature; RV32IMC)
cargo build -p librekey-fw-esp32 --release --target riscv32imc-unknown-none-elf \
    --no-default-features --features esp32c3

# ESP32-C2 (RV32IMC) — UART0 console, no USB Serial/JTAG
cargo build -p librekey-fw-esp32 --release --target riscv32imc-unknown-none-elf \
    --no-default-features --features esp32c2

# ESP32-C5 / C6 / C61 / H2 (RV32IMAC)
cargo build -p librekey-fw-esp32 --release --target riscv32imac-unknown-none-elf \
    --no-default-features --features esp32c6

# ESP32-S3 (Xtensa LX7; needs espup toolchain + build-std, just handles both)
just build-esp32s3
# or manually:
# source "$HOME/export-esp.sh"
# cargo +esp build -p librekey-fw-esp32 --release --target xtensa-esp32s3-none-elf \
#     --no-default-features --features esp32s3,board-esp32s3-devkit -Zbuild-std=core,alloc

# Or use the justfile (resolves chip/target/board feature from boards/*.kdl)
just board-check                         # validate all KDL board profiles
just board-field luatos-core-esp32c3 flash.mode  # -> dio
just build-esp32-all
just flash-esp32                         # C3, --flash-mode from KDL (dio)
just flash-esp32-chip esp32c6            # any other ESP32 BLE chip (including esp32s3)

# Select the official C3 devkit profile (no status LEDs, default flash mode)
ESP32C3_BOARD=esp32c3-devkit just build-esp32c3
```

Stack: `esp-hal` 1.3 + `esp-radio` 1.0.0-rc.0 (`ble`) + `esp-rtos` 0.5 +
`embassy-executor` 0.10 + `trouble-host` 0.8 (`security`). Chip matrix,
per-chip wiring and console pins, GATT table, FIDO frame bridge, shared
partition layout (fits 2/4/8 MiB flash), resource usage, ESP32-S3 Xtensa
toolchain notes,
known limitations (headless Just Works pairing, no keypad/OLED) and the
bring-up checklist are in [`docs/esp32.md`](docs/esp32.md). BLE bonds and the
local IRK persist in the flash bond log and advertise via RPA.
The input-confirmation, on-device PIN, BLE transport and multi-transport
routing design is in `docs/design-input-pin-ble.md`; implementation status,
test counts, firmware sizes and next steps are tracked in
`docs/development-progress.md`. The improvement work that followed the
2026-12-18 review, with its acceptance status, is tracked in
[`docs/improvement-plan.md`](docs/improvement-plan.md).

## Security notes

* Private keys never leave the device. Resident (discoverable) credentials are
  stored in internal flash (8 slots total, plaintext in the state snapshot).
  Non-discoverable credentials are stateless: their key material is encrypted
  and authenticated into the credential ID with the device key, which itself
  lives in the state snapshot — so confidentiality of both still depends on
  flash read-out protection (see `docs/security-limitations.md`). Reset wipes
  the device key and all state, invalidating old stateless credential IDs. Runtime key material (credential
  private keys, PIN hash, PIN tokens, session keys) is wiped on drop with
  volatile zeroization, and the SHA-256 DRBG ratchets its key after every
  output block.
* The CH32V203 / CH32V208 / STM32F411 / RP2040 have **no hardware TRNG**.
  Their keys come from a SHA-256 DRBG (`librekey-core::crypto::Drbg`) seeded
  once at boot from the factory UID plus 32 board bytes, with no later
  reseed. On CH32V208, STM32F411 and RP2040 those bytes come from
  `gather_timing_jitter`, which reads a timer around deterministic code: by
  code reading it is not a source of boot-to-boot entropy, so the seed is
  effectively the chip UID (this was not measured on hardware). Only the
  CH32V203 reference board mixes in ADC noise. The CH32V307, nRF52840, RP2350
  and ESP32 ports use the hardware RNG. The four DRBG-only boards must not
  hold high-value accounts until a real entropy source is added; see
  `docs/security-limitations.md`.
* The flash state snapshot (including the device key and resident private
  keys) is protected only by a per-page CRC32: there is no snapshot MAC or
  rollback counter, so read-out and replay/rollback attacks are not mitigated
  at the software level. Stateless credential IDs are individually
  authenticated with HMAC-SHA256, so forged or modified IDs are rejected. See
  `docs/security-limitations.md` for the full list of known gaps.
* ESP32 RISC-V BLE: traffic only passes the GATT layer on an encrypted +
  bonded link (`permissions(encrypted)` plus `SecurityLevel::encrypted()` and
  `is_bonded_peer()`), pairing is LE Secure Connections Just Works
  (`NoInputNoOutput`, no PIN/passkey prompt; no MITM authentication). Bonds
  persist in the last 4 KiB of the `storage` partition and the local IRK
  enables RPA advertising — see `docs/esp32.md`.
* Flash writes are not yet protected against read-out or fault injection, and
  there is no secure boot. Do not ship this for high-value accounts as-is
  (details and hardening plan: `docs/security-limitations.md`).

## Build the ESP32-P4 firmware (USB HID)

The ESP32-P4 is a dual-core RV32IMAFC with USB 2.0 OTG but no BLE radio, so
it uses the shared USB HID CTAPHID transport (`librekey-usb::next`, backed by
`embassy-usb` 0.7 and `esp-hal` 1.3's USB OTG device driver). Board wiring
comes from `boards/esp32p4-devkit.kdl`: dedicated USB_FS D−/D+ = GPIO26/27,
confirm/BOOT button GPIO35 active low, status LED GPIO2 active high (LED and
button pins are board dependent — edit the KDL profile for another board).
The credential store lives in the 24 KiB `storage` partition defined by
`firmware/esp32p4/partitions.csv` (custom type 0x40, subtype 0x00).

Prerequisites: Rust stable,
`rustup target add riscv32imafc-unknown-none-elf`, and `espflash`.

```sh
cargo build -p librekey-fw-esp32p4 --release --target riscv32imafc-unknown-none-elf
espflash flash --chip esp32p4 --partition-table firmware/esp32p4/partitions.csv \
    target/riscv32imafc-unknown-none-elf/release/librekey-esp32p4
```

See `docs/esp32.md` for the architecture and bring-up notes.

## License

MIT OR Apache-2.0. The licence texts are in [LICENSE-MIT](LICENSE-MIT) and
[LICENSE-APACHE-2.0](LICENSE-APACHE-2.0).
