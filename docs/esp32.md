# ESP32 port — native BLE authenticator family + ESP32-P4 USB HID

LibreKey's Espressif port family covers two architectures:

* **ESP32 BLE family** (RISC-V C2/C3/C5/C6/C61/H2 + Xtensa LX7 S3):
  `esp-hal` 1.3 + `esp-radio`'s BLE controller +
  [`trouble-host`](https://github.com/embassy-rs/trouble) (GATT server, SMP
  with LE Secure Connections and bonding). The RISC-V parts have no USB-OTG
  controller (only a fixed-function **USB Serial/JTAG** controller on
  C3/C5/C6/C61/H2, and none on C2), so the host transport is **BLE** (CTAP2
  over BLE); USB/UART is only a console for logs and pairing codes. ESP32-S3
  has USB-OTG too, but this BLE firmware only uses its USB Serial/JTAG
  console — a USB-HID S3 variant would be a separate port like ESP32-P4.
* **ESP32-P4 USB HID port**: dual-core RV32IMAFC with USB 2.0 OTG and
  **no BLE radio**, so it uses the shared USB HID CTAPHID transport
  (`librekey-usb::next` on `embassy-usb` 0.7 + `esp-hal` 1.3 USB OTG driver)
  and a dedicated `storage` flash partition.

## Supported chips

One chip crate (`chips/esp32`), one board crate (`boards/esp32-devkit`), one
firmware crate (`firmware/esp32`); the chip is selected by a Cargo feature
(exactly one must be enabled, default `esp32c3`).

| Feature | Chip | Core / target | SRAM | BLE | Reference devkit flash | Console | BOOT | BLE name |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| `esp32c2` | ESP32-C2 (ESP8684) | RV32IMC · `riscv32imc-unknown-none-elf` | 272 KiB | 5.0 | 4 MiB | UART0 TX GPIO20 / RX GPIO19 | GPIO9 | `LibreKey-C2` |
| `esp32c3` (default) | ESP32-C3 | RV32IMC · `riscv32imc-unknown-none-elf` | 400 KiB | 5.0 | 4 MiB | USB Serial/JTAG D+ GPIO19 / D− GPIO18 **and** UART0 TX GPIO21 / RX GPIO20 | GPIO9 | `LibreKey-C3` |
| `esp32c5` | ESP32-C5 | RV32IMAC · `riscv32imac-unknown-none-elf` | 400 KiB | 5.0 | 4 MiB | USB Serial/JTAG D+ GPIO14 / D− GPIO13 | GPIO28 | `LibreKey-C5` |
| `esp32c6` | ESP32-C6 | RV32IMAC · `riscv32imac-unknown-none-elf` | 512 KiB | 5.3 | 8 MiB | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | `LibreKey-C6` |
| `esp32c61` | ESP32-C61 | RV32IMAC · `riscv32imac-unknown-none-elf` | 400 KiB | 5.0 | 4 MiB | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | `LibreKey-C61` |
| `esp32h2` | ESP32-H2 | RV32IMAC · `riscv32imac-unknown-none-elf` | 320 KiB | 5.0 | 4 MiB | USB Serial/JTAG D+ GPIO27 / D− GPIO26 | GPIO9 | `LibreKey-H2` |
| `esp32s3` | ESP32-S3 | Xtensa LX7 · `xtensa-esp32s3-none-elf` | 512 KiB | 5.0 | 8 MiB | USB Serial/JTAG D+ GPIO20 / D− GPIO19 | GPIO0 | `LibreKey-S3` |

Notes:

* All seven chips are compiled and linked for `release` in this repository
  (see
  [Resource usage](#resource-usage-release)); on-hardware validation is still
  a per-chip bring-up task.
* **ESP32-C5** is the only variant whose BOOT button is **GPIO28** (every
  other chip uses GPIO9). Its console is on GPIO14/13, so it cannot share a
  C3 devkit image.
* **ESP32-C3** drives both its USB Serial/JTAG controller and UART0
  (TX GPIO21 / RX GPIO20) at 115200 8N1: the official devkit uses USB, while
  the LuatOS CORE-ESP32-C3 classic board routes a CH343 USB-UART bridge to
  UART0. Output is mirrored to both. USB writes are flushed after every line
  with a 50 ms timeout so the 64-byte FIFO never holds back short log lines
  and an absent USB host does not stall the loop. LuatOS CORE-ESP32-C3 has no
  flash wiring on GPIO12/13, so that board profile sets `flash.mode "dio"`
  in `boards/luatos-core-esp32c3.kdl`; `just flash-esp32`, `just
  flash-esp32-chip esp32c3` and `scripts/package.sh` query the profile for the
  flash mode (QIO boot-loops on that board).
* **ESP32-C2** has no USB Serial/JTAG; the console is UART0 on GPIO20 (TX) /
  GPIO19 (RX) at 115200 8N1 (an external USB-UART bridge is needed on a bare
  module; C2 devkits include one). `esp-println/jtag-serial` is therefore not
  enabled for `esp32c2`.
* `esp-hal`, `esp-radio`, `esp-rtos`, `esp-alloc`, `esp-backtrace`,
  `esp-println` and `esp-bootloader-esp-idf` all take the same chip feature;
  see `chips/esp32/Cargo.toml`, `boards/esp32-devkit/Cargo.toml` and
  `firmware/esp32/Cargo.toml`.
* **ESP32-S3** is the Xtensa LX7 member of the same chip/board/firmware stack.
  Its board profile is `boards/esp32s3-devkit.kdl` (8 MiB flash, BLE,
  USB Serial/JTAG console on GPIO20/19, BOOT GPIO0 active low, no LED). It
  builds with the esp-rs Xtensa toolchain (`espup install --targets esp32s3`,
  `cargo +esp`, `-Zbuild-std=core,alloc`); the justfile sources
  `~/export-esp.sh` and adds `build-std` automatically. The default profile has
  no LED because the ESP32-S3-DevKitC RGB LED pin differs between v1.0
  (GPIO48) and v1.1 (GPIO38).
* Not covered by the BLE stack: **ESP32-H4** (preview part, `riscv32imafc`
  plus a USB OTG FS peripheral) and the older Xtensa ESP32/S2. **ESP32-P4**
  is supported by its own USB-HID port described below (`chips/esp32p4`,
  `boards/esp32p4-devkit`, `firmware/esp32p4`, target `riscv32imafc-unknown-none-elf`).

## Board profiles (KDL)

Hardware wiring is described by KDL v2 profiles in [`boards/*.kdl`](../boards)
and parsed by `crates/librekey-board-config` (host crate + CLI, schema version
1). The files are the single source of truth shared by the board crate's
`build.rs`, the `justfile`, `scripts/package.sh` and host tools such as
LibrePass.

Current profiles:

| Profile | Chip | Flash | Console | BOOT | LEDs | Notes |
| --- | --- | --- | --- | --- | --- | --- |
| `luatos-core-esp32c3` (C3 default) | `esp32c3` | 4 MiB, `dio` | USB Serial/JTAG GPIO19/18 + UART0 GPIO21/20 | GPIO9, active low | D4 GPIO12 heartbeat + D5 GPIO13 BLE status, active high | Just Works pairing, 20 KiB + 4 KiB storage |
| `esp32c3-devkit` | `esp32c3` | 4 MiB, default mode | USB Serial/JTAG GPIO19/18 + UART0 GPIO21/20 | GPIO9 | none | optional via `ESP32C3_BOARD=esp32c3-devkit` |
| `esp32c2-devkit` | `esp32c2` | 4 MiB | UART0 GPIO20/19 | GPIO9 | none | C2 has no USB Serial/JTAG |
| `esp32c5-devkit` | `esp32c5` | 4 MiB | USB Serial/JTAG GPIO14/13 | GPIO28 | none | |
| `esp32c6-devkit` | `esp32c6` | 8 MiB | USB Serial/JTAG GPIO13/12 | GPIO9 | none | |
| `esp32c61-devkit` | `esp32c61` | 4 MiB | USB Serial/JTAG GPIO13/12 | GPIO9 | none | |
| `esp32h2-devkit` | `esp32h2` | 4 MiB | USB Serial/JTAG GPIO27/26 | GPIO9 | none | |
| `esp32s3-devkit` (ESP32-S3 default) | `esp32s3` | 8 MiB | USB Serial/JTAG GPIO20/19 | GPIO0 | none | Xtensa LX7; DevKitC RGB LED pin varies by revision (GPIO48/38), so no LED by default |
| `ch32v203-ref` (CH32V203 default) | `ch32v203` | 128 KiB | none (USB HID only) | confirm PA0 + cancel PA2, active high | status PC13, active low | 4×3 keypad PC0..PC3 × PC4..PC6, SSD1306 I2C1 PB8/PB9, ADC noise PA1, 7.5 KiB embedded storage |
| `stm32f411-blackpill` (STM32F411 default) | `stm32f411` | 512 KiB | none (USB HID only) | confirm PA0, active high | status PC13, active low | 12 KiB embedded storage |
| `rp2040-pico` (RP2040 default) | `rp2040` | 2 MiB | none (USB HID only) | confirm GPIO15, active low | status GPIO25, active high | 20 KiB storage |
| `rp2350-pico` (RP2350 default) | `rp2350` | 4 MiB | none (USB HID only) | confirm GPIO15, active low | status GPIO25, active high | 20 KiB storage, hardware TRNG |
| `esp32p4-devkit` (ESP32-P4 default) | `esp32p4` | 16 MiB | none (USB HID only) | confirm GPIO35, active low | status GPIO2, active high | 20 KiB storage in 24 KiB custom partition, hardware RNG, USB FS GPIO26/27 |

A profile declares `name`, `chip`, `target`, `flash { size; mode }`,
`transports { ble; usb-hid }`, `console` (`usb-serial-jtag { dp; dm }` and/or
`uart0 { tx; rx; baud }`), `button`, optional `led` entries with roles,
`peripherals`, `storage` and `pairing { io }`. `librekey-board-config`
validates the schema strictly: unknown nodes/fields are rejected, chip and
target must match, GPIOs must not conflict, ESP32-C3 LEDs on GPIO12/13 require
`flash.mode "dio"`, console support must match the chip (C2 UART0 only, C3
USB + UART0, others USB only), and the current firmware only accepts
`pairing.io "just-works"` (headless, no PIN).

Selection and code generation:

* Chip feature (`esp32c2/c3/c5/c6/c61/h2/s3`) selects the MCU (and target).
* At most one `board-*` Cargo feature selects the profile (`board-<profile-id>`,
  e.g. `board-luatos-core-esp32c3` or `board-esp32c3-devkit`). With no
  `board-*` feature the chip default is used (`luatos-core-esp32c3` for C3,
  `<chip>-devkit` otherwise). Enabling a board feature for another chip is a
  build error.
* Every board crate's `build.rs` selects its KDL profile and generates
  `OUT_DIR/board_gen.rs`. ESP32 emits `BOARD_ID`, `BOARD_NAME`, `CHIP_NAME`,
  `FLASH_BYTES`, `BOARD_FLASH_MODE`, `BOARD_BOOT_PIN`/`BOARD_BOOT_ACTIVE_LOW`,
  LED/console/storage/pairing constants, `READY_BANNER`, `BOARD_INFO` and the
  macros used by `Esp32DevkitBoard::new` (`board_console!`, `board_boot_pin!`,
  `board_leds!`). CH32V203/STM32F411/RP2040 emit `BOARD_ID`, `BOARD_NAME`,
  `CHIP_NAME`, `FLASH_BYTES`, flash/pairing/storage constants,
  `BOARD_CONFIRM_ACTIVE_LOW`/`BOARD_LED_ACTIVE_HIGH` (plus cancel/keypad
  constants), `BOARD_INFO` and `#[macro_export]` pin macros
  (`board_flash_pin!`, `board_confirm_pin!`, optional `board_cancel_pin!`,
  `board_led_pin!`, and for CH32V203 `board_adc_pin!`, `board_noise_pin!`,
  `board_keypad_pins!`, `board_oled_pins!`) expanded by the firmware `main`.
* Host tools query the same files:

```sh
just boards                                      # list profiles
just board-check                                 # validate all boards/*.kdl
just board-field luatos-core-esp32c3 flash.mode  # -> dio
cargo run -q -p librekey-board-config -- field esp32c3-devkit chip
ESP32C3_BOARD=esp32c3-devkit just build-esp32c3  # build the C3 devkit profile
```

To support a new board, add `boards/<id>.kdl`, add a `board-<id>` feature to
`boards/esp32-devkit/Cargo.toml` and `firmware/esp32/Cargo.toml` (forwarding
to the board crate), and run `just board-check`. Profiles without LEDs
compile `StatusLeds::none()` as no-ops.

## Stack

| Layer | Choice |
| --- | --- |
| HAL | `esp-hal` 1.3.0 (`unstable`) |
| BLE controller (HCI + ROM blobs) | `esp-radio` 1.0.0-rc.0 (`ble`, `unstable`), `BleConnector::new(peripherals.BT, cfg)` |
| RTOS / timers | `esp-rtos` 0.5.0 (`esp-radio`, `embassy`), `esp_rtos::start(timg0.timer0)` |
| Executor / time | `embassy-executor` 0.10, `embassy-time` 0.5.1, `embassy-futures` 0.1.2, `embassy-sync` 0.8.0 |
| BLE host (GATT + SMP) | `trouble-host` 0.8.0 (`security`, `default-packet-pool-mtu-255`) |
| Allocator | `esp-alloc` 0.12.0, 64 KiB heap for trouble packet pools / crypto |
| Panic / prints | `esp-backtrace` 0.21 (`println`, `panic-handler`), `esp-println` 0.19 (`jtag-serial` on C3/C5/C6/C61/H2; default UART on C2) |
| Target | `riscv32imc-unknown-none-elf` (C2/C3), `riscv32imac-unknown-none-elf` (C5/C6/C61/H2), `xtensa-esp32s3-none-elf` (ESP32-S3, built with `cargo +esp -Zbuild-std=core,alloc`) |

Version notes that matter when updating:

* `trouble-host` 0.8 uses `embassy-sync` **0.8** and `embassy-time` 0.5; the
  `embassy-sync` channels in our code must be the same 0.8 version that
  trouble's GATT macros expect (`CriticalSectionRawMutex`).
* `esp-bootloader-esp-idf` 0.7's `partitions` module needs `unstable-hal`, and
  its chip feature must match the firmware's chip feature.
* The linker script belongs to `esp-bootloader-esp-idf` (rendered into its
  `OUT_DIR`); `firmware/esp32/build.rs` only adds `-Tlinkall.x` for the
  firmware binary. Host builds do not use it.
* `esp-hal` pulls `critical-section` with `restore-state-u32`; `ch32-hal`
  expects a different restore-state feature, so host tests must exclude the
  ESP firmware:

  ```sh
  cargo test --workspace --offline --exclude librekey-fw-esp32
  ```

* **ESP32-C5/C61 linker quirk:** esp-hal marks the flash-driver cache-suspend
  path `.rwtext.checked`, and with the workspace `opt-level = "z"` LLVM
  leaves `core::mem::drop::<CacheGuard>` as an out-of-line `.text` call on
  these two chips, which the checked linker fragment rejects
  (`prohibited cross reference from '.rwtext.checked' to ... in '.text'`).
  `Cargo.toml` therefore builds `esp-hal` at `opt-level = 2`
  (`[profile.release.package.esp-hal]`); keep that override.
* **ESP32-C2 BLE clock:** C2's `BleLpClkConfig` has no `Xtal` constant (it
  takes a computed divider); `firmware/esp32/src/main.rs` leaves
  `clock.ble_lp_clk` unset on C2, and esp-hal derives the crystal divider
  automatically. C3/C5/C6/C61/H2 set `BleLpClkConfig::Xtal` explicitly.

## Repository layout (ESP32 family)

```
crates/
  librekey-store/    Shared two-bank snapshot flash store (no_std, host-tested).
                     Used by CH32V203 (256 B pages) and every ESP32 chip
                     (4 KiB sectors).
  librekey-ble/      Adds `fido`: FIDO over BLE frame assembler/splitter and
                     the `CtapBleBridge` (FIDO frames <-> internal CTAPHID
                     reports), plus the legacy `BleBackend::pairing_passkey`, the security
                     policy and `bond_log`: a host-tested, append-only bond +
                     local-IRK record log for one 4 KiB flash sector.
chips/
  esp32/             librekey-esp32 (features: esp32c2/c3/c5/c6/c61/h2):
                     lib.rs     CHIP_NAME per chip + compile-time guard that
                                exactly one chip feature is enabled
                     store.rs   re-exports librekey-store with the shared
                                geometry (SECTOR_SIZE 4096, STORE_BYTES 20 KiB, two large-blob banks)
                     hw.rs      Entropy (hardware RNG) + HwFlash (shared
                                FlashRegion -> PageFlash + BondFlash, 4 KiB
                                sector erase; two views: store base 0 and
                                bond-log base STORE_BYTES)
                     ble.rs     FidoService/FidoServer GATT + NativeBle
                                (BleBackend) + trouble-host runner task +
                                DEVICE_NAME per chip
boards/
  *.kdl              KDL v2 board profiles (schema-version 1): chip, target,
                     flash size/mode, transports, console pins, BOOT button,
                     LEDs/roles, peripherals, storage, pairing IO. Parsed by
                     crates/librekey-board-config and shared with justfile,
                     package.sh and host tools.
  esp32-devkit/      librekey-board-esp32-devkit (chip features + board-*
                     features): build.rs generates OUT_DIR/board_gen.rs from
                     the selected KDL profile (BOARD_ID, BOARD_INFO, flash
                     mode, READY_BANNER, pin macros). Esp32DevkitBoard::new
                     owns FLASH, reads the partition table, locates `storage`,
                     builds the ButtonPlatform (profile BOOT pin/polarity),
                     Console (profile transports), StatusLeds (profile LEDs or
                     none) and returns BoardHandles { bt, timg0 } so firmware
                     main is chip-independent.
firmware/
  esp32/             librekey-fw-esp32 binary `librekey-esp32` (built +
                     copied per chip by justfile):
                     partitions.csv  nvs / phy_init / factory 1.8125 MiB /
                                     storage (fits 2 MiB, 4 MiB and 8 MiB flash)
                     main.rs         chip-agnostic: HAL init, board bring-up,
                                     BLE controller setup, Router + NativeBle
                                     + policy loop
```

## Architecture

```
                    ┌──────────── librekey-core (unchanged) ────────────┐
                    │  Router (TransportId::Ble)  ──  CTAP2 engine      │
                    └───────▲──────────────────────────────┬────────────┘
       CTAPHID reports (64 B)│                              │ CTAPHID reports (64 B)
                    RX_REPORTS (embassy channel)   TX_REPORTS (embassy channel)
                    ┌───────┴──────────────────────────────▼────────────┐
                    │ chips/esp32/ble.rs  (async, trouble-host task)    │
                    │  FidoFrameAssembler -> CtapBleBridge              │
                    │  CtapBleBridge -> FidoFrameSplitter -> notify     │
                    │  FidoService GATT (0xFFFD), SMP event handling    │
                    └───────────────────────▲──────────────────────────┘
                                            │ ATT write / notify
                                       BLE link (LE Secure Connections)
```

* `NativeBle` implements `librekey_ble::BleBackend` synchronously for the
  firmware's 10 ms `Router` loop: `send_report` pushes to `TX_REPORTS`
  (capacity 16), `poll_report` pops from `RX_REPORTS` (capacity 4),
  `poll_control` pops from `CONTROLS`; `set_discoverable` / `pairing_io` /
  `unbind_all` raises the corresponding `Signal` (the passkey signal is kept
  for boards that opt into Passkey Entry; these ESP32 builds use Just Works)
  by the BLE task.
* `ble::run(controller, resources, address)` builds the trouble-host stack
  (`KeyboardOnly` IO capabilities, static random address) and joins the stack
  runner with `peripheral_task`. `peripheral_task` waits for the discovery
  request, advertises (`0xFFFD` 16-bit service UUID + the chip's
  `DEVICE_NAME`, e.g. `LibreKey-C3`) as connectable undirected, accepts a
  connection, attaches the GATT server and runs `connected_loop` until
  disconnect or unbind.
* No changes to `librekey-core`: the bridge keeps the `Router`'s
  `TransportId::Ble` CTAPHID path untouched.

## GATT service (FIDO CTAP2 over BLE)

Service `0000fffd-0000-1000-8000-00805f9b34fb` (`0xFFFD`):

| Characteristic | UUID | Properties | Permissions | Value |
| --- | --- | --- | --- | --- |
| `fidoControlPoint` | `f1d0fff1-deaa-ecee-b42f-c9ba7ed623bb` | write, write without response | encrypted | `[u8; 512]` |
| `fidoStatus` | `f1d0fff2-deaa-ecee-b42f-c9ba7ed623bb` | notify | encrypted | `[u8; 64]` (notification payload buffer; chunk size = min(ATT MTU − 3, 512)) |
| `fidoControlPointLength` | `f1d0fff3-deaa-ecee-b42f-c9ba7ed623bb` | read | open | `[0x00, 0x02]` = 512 (u16 LE) |
| `fidoServiceRevisionBitfield` | `f1d0fff4-deaa-ecee-b42f-c9ba7ed623bb` | read, write | read open, write encrypted | `0x20` (FIDO2) |

* GATT table: `attribute_table_size = 32`, `connections_max = 1`,
  `L2CAP_CHANNELS_MAX = 2` (ATT + SMP), `CONNECTIONS_MAX = 1`.
* `control_point` and `status` are protected with
  `permissions(encrypted)`; in addition the write path checks
  `link_security()` (`SecurityLevel::encrypted()`) and `is_bonded_peer()`
  before forwarding anything, so unencrypted or non-bonded links never reach
  the application layer. The link is encrypted by LE Secure Connections but
  is **not MITM-authenticated** (Just Works, because these headless boards
  have no display/keypad).
* On connection, if the link is not encrypted the firmware calls
  `raw.request_security()` to trigger pairing.

### Wire format: FIDO over BLE frames, not CTAPHID reports

On the BLE link the host speaks the FIDO CTAP2-over-BLE framing
(`librekey-ble::fido`):

* Initial fragment: `CMD (bit 7 set) | HLEN | LLEN | data` (total message
  length big-endian) — commands `PING 0x81`, `KEEPALIVE 0x82`, `MSG 0x83`,
  `CANCEL 0xBE`, `ERROR 0xBF`; continuation: `SEQ (0x00..0x7F, high bit 0) |
  data`.
* `FidoFrameAssembler` reassembles host writes (rejects bad sequence/length
  and resets); `FidoFrameSplitter` fragments responses to
  `min(ATT_MTU − 3, 512)` bytes per notification.

`CtapBleBridge` adapts this to the existing `Router` without touching core:

1. On every new connection `link_up()` runs a **synthetic CTAPHID INIT**
   through the router (broadcast CID `0xFFFFFFFF`) and remembers the `CID`
   the router allocates. The INIT report is injected into `RX_REPORTS`
   alongside `BleControl::Connected`.
2. Host `MSG` → CTAPHID `CBOR` (`0x10`) reports (one message up to 1024 B =
   up to 18 reports) sent to the router.
3. Host `CANCEL` → CTAPHID `CANCEL` (`0x11`); host `PING` is echoed locally
   as a FIDO `PING` frame without involving the router.
4. Router `KEEPALIVE` (`0x3B`, payload `1` processing / `2` up-needed) → FIDO
   `KEEPALIVE` (`0x82`); router `ERROR` (`0x3F`) → FIDO `ERROR` (`0xBF`)
   (CTAPHID `MSG_CANCELED 0x2D` is mapped to a `MSG` frame carrying the single
   CTAP error byte `0x2D`).
5. `reset()` clears the bridge state on disconnect.

> **CTAPHID framing:** `librekey-core` follows the CTAPHID spec (initial packet
> command byte has bit 7 set, continuation packets carry the 7-bit sequence
> number, `INIT` payload is the 8-byte nonce). `CtapBleBridge` uses the same
> framing end to end, so the 64-byte reports passed between the bridge and
> `Router` are spec-shaped.

## Security and pairing

* Pairing uses **LE Secure Connections** from trouble-host's SMP with
  `IoCapabilities::NoInputNoOutput` → **Just Works**: no display and no
  keypad, so there is **no PIN / 6-digit passkey prompt**. The host only
  confirms pairing. The resulting link is encrypted and bonded but not
  MITM-authenticated.
* Security trade-off: Just Works protects against passive eavesdropping but
  not against an active MITM during the initial pairing. A future
  display/keypad board can switch back to Numeric Comparison / Passkey
  Entry (`PairingIo::DisplayYesNo` / `KeyboardOnly`); the policy and console
  passkey input code remain available for that.
* Passkey Entry (legacy, not used by these firmware builds):
  1. Host initiates pairing; trouble would emit `PassKeyInput`.
  2. The BLE task sends `BleControl::PairingPasskeyInput` to the main loop;
     the policy answers `PairingIo::KeyboardOnly` (a locked-out / `Reject`
     policy answer skips the prompt and cancels pairing immediately).
  3. The firmware prints `LibreKey: enter 6-digit pairing passkey:` on the
     serial console and returns a `PasskeyEntry` state machine to the 10 ms
     device loop; each tick polls the console non-blockingly (6 digits,
     Enter, backspace, 30 s timeout) instead of awaiting input inside the
     loop, so BLE reports, CTAPHID traffic, LED updates and discovery
     timing continue while the user types.
  4. `ble.pairing_passkey(code)` delivers the code; timeout/closed console
     cancels via `ble.pairing_io(PairingIo::Reject)`.
* Numeric Comparison (`PassKeyConfirm`/`PassKeyDisplay`) is only possible if
  the backend answers `DisplayYesNo`; these boards have no display, so the
  policy rejects it. The GATT control point is writable once the link is
  encrypted and bonded; no pin/authenticated level is required.
* **Persistent bonds + privacy:** the last 4 KiB sector of the `storage`
  partition is an append-only `BleBondLog` (`librekey-ble::bond_log`). Each
  352-byte record holds a CRC32-protected snapshot: the local IRK plus up to
  8 bonds (`address/kind`, LTK, optional peer IRK, security level, bonded
  flag), tagged with a sequence number. 11 records fit in one sector; when
  full the sector is erased and the latest snapshot rewritten at slot 0.
  * First boot with an empty log generates a hardware-RNG local IRK (non-zero),
    persists it, and builds the stack with `enable_privacy(irk)` so
    advertising uses rotating RPAs (trouble-host default 15 min) instead of a
    fresh static random address per boot.
  * On boot the persisted bonds are loaded into trouble-host's bond table
    (`HostResources<..., 1, 8>` — capacity matched to the 8-slot store) and
    `BleControl::BondsLoaded { count }` restores the policy slot bitmap.
  * `PairingComplete` saves the new bond (matching an existing peer replaces
    it; a ninth peer evicts the oldest), reconciles the stack table with the
    persisted list, and reports the real slot index in
    `BleControl::PairingComplete { slot }`. A flash write failure emits
    `BleControl::BondStoreFailed` (`LibreKey: BLE bond save failed` on the
    console) while keeping the RAM bond for the current session.
  * `GattConnectionEvent::BondLost` (peer re-pairing) does not emit
    `Disconnected`; the old entry is replaced once pairing completes.
  * `reset` / `unbind_all` (`UNBIND` signal) clears the stack bond table,
    the persistent bond sector and the policy bitmap; this also works while
    advertising is off (idle wait selects on `UNBIND`). The link is dropped
    and the stack returns to waiting for the next discovery window.
* Advertising is **off by default**: a press of the BOOT button (active low)
  while idle opens a 60 s discovery window (`policy.open_discoverable`);
  connection or timeout stops advertising. During a CTAP2 touch prompt, a
  BOOT press is `UserEvent::Confirm` (edge triggered). BOOT is GPIO9 on
  C2/C3/C6/C61/H2 and **GPIO28 on C5**.

### Known security/functional limitations

1. **Bond storage is plaintext.** The bond sector holds peer LTKs/IRKs and
   the local IRK in plaintext with a CRC32 only (no encryption/MAC), like the
   credential snapshot; flash read-out protection/encryption is still future
   work. A power loss during the once-per-11-saves sector erase loses all
   bonds (they fall back to re-pairing); torn appends fall back to the
   previous valid record.
2. **RPA / resolving list timing.** Advertising uses an RPA generated from the
   persisted IRK and rotated by trouble-host (15 min). The controller's
   resolving list is synced only while advertising, scanning and connecting
   are idle; with a discovery window open continuously, newly added/removed
   peer IRKs are applied after the window closes or a connection is active.
3. **No local PIN keypad / display.** The boards run in `clientPIN` mode
   (`uv_mode = false`, default): user verification is the host-entered PIN
   over CTAP2, user presence is the BOOT button, internal-PIN prompts get no
   answer. Pairing codes are typed on the serial console. Numeric Comparison
   and OLED/keypad UI (`librekey-ui`) are not wired. C3 drives the two LuatOS
   active-high status LEDs (D4 GPIO12 heartbeat, D5 GPIO13 BLE state); the
   ESP32-C3/C6/C61/H2/C5 DevKit RGB LEDs are WS2812 parts needing an RMT
   driver and remain unused.
4. **No on-hardware validation in this repo yet.** All six firmwares compile
   and link; flashing/scan/pair/WebAuthn flows still need to be verified on
   real devkits (see checklist below).
5. `esp-radio` is `1.0.0-rc.0`; APIs may change. `trouble-host` security is
   opt-in via the `security` feature (enabled).

## Board wiring

Reference devkits (only these pins are used; no external parts required
except a USB-UART bridge on bare C2 modules):

| Chip | Console | BOOT / confirm | BLE antenna | Status LED / RGB |
| --- | --- | --- | --- | --- |
| ESP32-C2 | UART0 TX GPIO20 / RX GPIO19 | GPIO9 (active low, pull-up) | on-chip | none (RGB GPIO8 WS2812 unused) |
| ESP32-C3 | USB Serial/JTAG D+ GPIO19 / D− GPIO18 **+** UART0 TX GPIO21 / RX GPIO20 | GPIO9 | on-chip | **D4 GPIO12 + D5 GPIO13, active high** (LuatOS CORE-ESP32-C3); RGB GPIO8 unused |
| ESP32-C5 | USB Serial/JTAG D+ GPIO14 / D− GPIO13 | **GPIO28** | on-chip | none (RGB GPIO27 WS2812 unused) |
| ESP32-C6 | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | on-chip | none (RGB GPIO8 WS2812 unused) |
| ESP32-C61 | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | on-chip | none (RGB GPIO8 WS2812 unused) |
| ESP32-H2 | USB Serial/JTAG D+ GPIO27 / D− GPIO26 | GPIO9 | on-chip | none (RGB GPIO8 WS2812 unused) |
| ESP32-S3 | USB Serial/JTAG D+ GPIO20 / D− GPIO19 | GPIO0 | on-chip | none (DevKitC RGB GPIO48/38 differs by board revision) |

ESP32-C3 status LEDs (LuatOS CORE-ESP32-C3, both active high):

| LED | GPIO | Meaning |
| --- | --- | --- |
| D4 | GPIO12 | 1 Hz heartbeat: firmware is running |
| D5 | GPIO13 | off = idle; 2 Hz blink = advertising / 60 s discovery window; solid = BLE host connected; 5 Hz blink = pairing prompt in progress |

Console serial settings: 115200 8N1. USB Serial/JTAG also carries the ROM
bootloader/espflash link; UART0 (C2, and the C3 mirror for LuatOS boards) is
a plain UART. Every console line is flushed on USB Serial/JTAG, and C3 output
is mirrored to UART0, so `just flash-esp32` (monitor) or a CH343 serial tool
on the LuatOS board both show the banner and pairing prompts.

## Flash layout (`firmware/esp32/partitions.csv`)

One ESP-IDF partition table works for every chip and fits 2 MiB, 4 MiB and
8 MiB flash modules:

| Name | Type / subtype | Offset | Size | Purpose |
| --- | --- | --- | --- | --- |
| `nvs` | data / nvs | 0x9000 | 0x4000 | unused |
| `phy_init` | data / phy | 0xd000 | 0x1000 | RF calibration |
| `factory` | app / factory | 0x10000 | 0x1D0000 (1.8125 MiB) | firmware |
| `storage` | custom `0x40`/`0x00` | next free (0x1E0000) | 0x6000 (24 KiB, fully used) | credential store (20 KiB) + BLE bond log (4 KiB) |

The credential store uses the shared `librekey-store` format: 2 snapshot banks
× 16 pages × 256 B = 4 KiB each, a 16-page (4 KiB) hot log, and 2 large-blob
banks × 16 pages = 4 KiB each, 20 KiB total; each bank, the hot log and the
blob banks are exactly one 4 KiB sector, so `HwFlash` erases the target
sector per page-erase request (only the inactive bank/region is ever erased,
so the active state stays intact). The remaining 4 KiB sector (offset 20 KiB)
is the BLE bond log (see above). The board places one `FlashRegion` in a
`RefCell` and hands the store and the BLE stack two `HwFlash` views with
disjoint base offsets (0 and 20 KiB), so both share the same partition without
touching each other's sectors. The board init requires the partition to be at
least 24 KiB. The largest image (C5/C61) is ~700 KiB,
well inside the 1.8125 MiB `factory` slot.

## Build and flash

Prerequisites:

```sh
rustup target add riscv32imc-unknown-none-elf riscv32imac-unknown-none-elf
cargo install espflash
```

Per-chip build commands (from the workspace root). Without a `board-*`
feature the chip default profile is used (`luatos-core-esp32c3` for C3,
`<chip>-devkit` for the rest); pass `board-<id>` to pick another profile:

```sh
# ESP32-C2 (RV32IMC, UART0 console, esp32c2-devkit profile)
cargo build -p librekey-fw-esp32 --release --target riscv32imc-unknown-none-elf \
    --no-default-features --features esp32c2,board-esp32c2-devkit
# ESP32-C3 (RV32IMC, default profile luatos-core-esp32c3: DIO flash, LEDs)
cargo build -p librekey-fw-esp32 --release --target riscv32imc-unknown-none-elf \
    --no-default-features --features esp32c3,board-luatos-core-esp32c3
# ESP32-C3 official devkit profile (no LEDs, default flash mode)
cargo build -p librekey-fw-esp32 --release --target riscv32imc-unknown-none-elf \
    --no-default-features --features esp32c3,board-esp32c3-devkit
# ESP32-C5 / C6 / C61 / H2 (RV32IMAC, USB Serial/JTAG)
cargo build -p librekey-fw-esp32 --release --target riscv32imac-unknown-none-elf \
    --no-default-features --features esp32c6,board-esp32c6-devkit
# ESP32-S3 (Xtensa LX7; requires `espup install --targets esp32s3`)
source "$HOME/export-esp.sh"
cargo +esp build -p librekey-fw-esp32 --release --target xtensa-esp32s3-none-elf \
    --no-default-features --features esp32s3,board-esp32s3-devkit -Zbuild-std=core,alloc
```

Cargo always writes `target/<target>/release/librekey-esp32`; the justfile
builds a chip and copies it to a chip-named artifact:

| Recipe | Output |
| --- | --- |
| `just build-esp32` / `build-esp32c3` | `target/riscv32imc-unknown-none-elf/release/librekey-esp32c3` |
| `just build-esp32c2` | `target/riscv32imc-unknown-none-elf/release/librekey-esp32c2` |
| `just build-esp32c5` | `target/riscv32imac-unknown-none-elf/release/librekey-esp32c5` |
| `just build-esp32c6` | `target/riscv32imac-unknown-none-elf/release/librekey-esp32c6` |
| `just build-esp32c61` | `target/riscv32imac-unknown-none-elf/release/librekey-esp32c61` |
| `just build-esp32h2` | `target/riscv32imac-unknown-none-elf/release/librekey-esp32h2` |
| `just build-esp32s3` | `target/xtensa-esp32s3-none-elf/release/librekey-esp32s3` |
| `just build-esp32-all` | all seven (six RISC-V + ESP32-S3) |

Flashing with `espflash` needs `--chip <chip>` matching the image and the
shared partition table:

```sh
# ESP32-C3 via justfile: --flash-mode is read from the selected KDL profile
# (dio for luatos-core-esp32c3); if the port is omitted and exactly one
# /dev/cu.wchusbserial* (LuatOS CH343) exists it is used.
just flash-esp32
just flash-esp32 /dev/cu.wchusbserialXXXX
MONITOR=0 just flash-esp32        # flash only, skip the monitor (CI/automation)
# any other chip: just flash-esp32-chip <chip> [port]
just flash-esp32-chip esp32c6
just flash-esp32-chip esp32c5 /dev/tty.usbmodem1101

# Plain espflash equivalent (ESP32-C3: --flash-mode dio is required for LuatOS)
espflash flash --monitor --chip esp32c3 --flash-mode dio \
    --partition-table firmware/esp32/partitions.csv \
    target/riscv32imc-unknown-none-elf/release/librekey-esp32c3

# Other chips (default flash mode)
espflash flash --monitor --chip esp32c6 --partition-table firmware/esp32/partitions.csv \
    target/riscv32imac-unknown-none-elf/release/librekey-esp32c6
```

`just package` builds all chips and, when `espflash` is installed, writes a
merged image `librekey-<chip>-merged.bin` for each chip (bootloader +
partitions + app), reading each chip's `flash.mode` from its KDL profile
(`ESP32C3_BOARD=esp32c3-devkit` switches that lookup too), alongside the ELFs
and `docs/esp32.md`.

Console after boot (banner is per chip, e.g.):

```
LibreKey ESP32-C6 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.
```

Press BOOT → `LibreKey: discovery window open for 60 s` → BLE advertising
starts (`BLE advertising`). Pair from the host (e.g. `bluetoothctl` or a
FIDO2 BLE client); these headless builds use Just Works, so there is no
passkey/PIN prompt — just accept the pairing on the host.

### Host-side build/tests

```sh
# Protocol/core/BLE/store/board tests (ESP firmware excluded, see above)
cargo test --workspace --offline --exclude librekey-fw-esp32
# ESP32 chip layer for all six variants
just check-esp32-all
# CH32V203 firmware regression
cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf --offline
```

`librekey-fw-esp32` must be excluded from host tests: its `esp-hal`
dependency enables `critical-section/restore-state-u32`, which conflicts with
`ch32-hal`'s feature on the host target, and the firmware is `no_main` RISC-V
only.


## ESP32-P4 USB HID port

| Item | Value |
| --- | --- |
| Chip / target | ESP32-P4 (dual-core RV32IMAFC, 768 KiB SRAM, USB 2.0 OTG FS/HS, hardware RNG, no BLE/Wi-Fi) · `riscv32imafc-unknown-none-elf` |
| Chip crate | `chips/esp32p4` — 4 KiB flash-sector store geometry, `HwFlash<FlashRegion>`, `Entropy` over `esp-hal::rng::Rng`, USB PID `0x0005`, product `LibreKey Passkey (ESP32-P4)` |
| Board crate | `boards/esp32p4-devkit` — KDL-generated `BOARD_INFO`/pin macros; finds the 24 KiB `storage` partition (custom type `0x40`, subtype `0x00`) via `esp-bootloader-esp-idf` + `esp-hal::flash::Flash`, `ButtonPlatform`, status LED; hands `USB_FS` + GPIO26/27 to firmware |
| Firmware | `firmware/esp32p4` — `esp-hal` 1.3 + `esp-rtos` 0.5 (`#[esp_hal::main]`, `TimerGroup`), `Usb::new_fs(USB_FS, GPIO27, GPIO26)` (D+ = GPIO27, D− = GPIO26), `esp_hal::usb::otg::embassy_usb_device::Driver`, `librekey-usb::next::run_ctaphid`, `esp_bootloader_esp_idf::esp_app_desc!()`, `linkall.x` |
| Partition table | `firmware/esp32p4/partitions.csv` — 24 KiB `storage` partition at the end, 2 MiB app region (`0x1D0000`), fits 2/4/8/16 MiB flash |
| USB stack | `esp-hal` 1.3's OTG driver implements `embassy-usb-driver` 0.3, so `librekey-usb` has a `usb-next` feature enabling `librekey-usb::next` built on `embassy-usb` 0.7; legacy CH32/STM32/RP ports keep the pinned `embassy-usb` 0.6 git revision |
| Status LED | lit while the engine is waiting for user presence (`Activity != Idle`) or on WINK |

Default board profile (`boards/esp32p4-devkit.kdl`): confirm/BOOT on GPIO35
(active low, common on ESP32-P4 devkits), status LED on GPIO2 (active high —
adjust the KDL profile if your board differs), no console, pairing `none`,
20 KiB credential store + 4 KiB spare sector. The dedicated USB FS pins are
GPIO26 (D−) / GPIO27 (D+); there is no USB Serial/JTAG console on the P4.

```sh
cargo build -p librekey-fw-esp32p4 --release --target riscv32imafc-unknown-none-elf
espflash flash --chip esp32p4 --partition-table firmware/esp32p4/partitions.csv \
    target/riscv32imafc-unknown-none-elf/release/librekey-esp32p4
```

## Resource usage (release)

Built with the workspace release profile (`opt-level = "z"`, LTO, `strip =
true`, `esp-hal` at `opt-level = 2`). Sections are in bytes from
`llvm-size -A`; `.bss` includes the 64 KiB heap, trouble-host `HostResources`
and the BLE controller state.

| Chip | ELF file | `.text` | `.rodata` | `.rwtext*` | `.data` | `.bss` |
| --- | --- | --- | --- | --- | --- | --- |
| ESP32-C2 | 559 220 | 397 422 | 59 056 | 29 132 | 7 592 | 103 232 |
| ESP32-C3 | 581 584 | 416 690 | 58 416 | 34 484 | 7 896 | 104 104 |
| ESP32-C5 | 725 020 | 535 284 | 59 760 | 34 860 | 8 264 | 103 732 |
| ESP32-C6 | 708 980 | 521 026 | 59 408 | 32 140 | 7 468 | 103 892 |
| ESP32-C61 | 718 968 | 525 642 | 59 344 | 32 932 | 7 624 | 103 704 |
| ESP32-H2 | 695 220 | 515 738 | 58 784 | 26 952 | 7 372 | 103 728 |
| ESP32-S3 | 682 552 | 459 350 | 60 128 | 38 232 | 9 136 | 112 292 |

Most of `.text` is the precompiled Wi-Fi/BLE ROM blobs linked by `esp-radio`.
Every image fits the 1.8125 MiB `factory` partition with wide margin. Static
RAM (~101 KiB on the RISC-V parts, ~110 KiB on ESP32-S3) fits all chips,
including the smallest SRAM parts: ESP32-C2 (272 KiB) and ESP32-H2 (320 KiB);
the linker script for each chip rejects an overflow at build time.

## Hardware bring-up checklist

For each chip (replace `<chip>` and the BOOT GPIO from the table above):

1. Flash with the command above; C3 always uses `--flash-mode dio` (LuatOS
   CORE-ESP32-C3 boot-loops in QIO). Confirm the console banner appears
   (USB Serial/JTAG on C5/C6/C61/H2/S3; both USB Serial/JTAG and UART0
   GPIO21/20 on C3, so the LuatOS CH343 port shows it too; UART0 GPIO20/19 on
   C2; 115200 8N1). On the LuatOS C3 board confirm D4 blinks at 1 Hz
   (heartbeat) and D5 stays off until the discovery window is opened.
2. Press BOOT; D5 starts blinking at 2 Hz and a BLE scanner should see the
   chip's name (`LibreKey-C3`, `LibreKey-C2`, `LibreKey-C5`, `LibreKey-C6`,
   `LibreKey-C61`, `LibreKey-H2`, `LibreKey-S3`) advertising service `0xFFFD`.
3. Pair from a host (Just Works, no PIN): accept the host pairing prompt and
   confirm the link reaches encrypted + bonded
   (`BLE host connected (bonded, encrypted)`).
4. Use a FIDO2-over-BLE client to call `authenticatorGetInfo` (expect
   `versions: ["FIDO_2_0"]`, `pinUvAuthProtocols: [2, 1]`, `maxMsgSize: 1024`),
   then `makeCredential` (touch BOOT to confirm) and `getAssertion`.
5. Verify bonds persist across a reboot (console prints
   `BLE bonds restored`; reconnecting without pairing reaches
   `BLE host connected (bonded, encrypted)`), and that `authenticatorReset` /
   unbind clears the bond sector even while idle so the next connection must
   re-pair.
6. Check timing/keepalive behaviour during the 30 s touch prompt and the
   100 ms `KEEPALIVE` notifications.
7. Chip-specific checks: C5 — BOOT is GPIO28 and console is GPIO14/13;
   C2 — UART0 console on GPIO20/19 with an external USB-UART bridge, no USB
   Serial/JTAG; C6 — 8 MiB flash module (partition table still starts at
   0x8000/0x10000); H2 — BLE-only (no Wi-Fi) controller path; S3 — Xtensa
   LX7, USB Serial/JTAG on GPIO20/19, BOOT GPIO0, built with `just
   build-esp32s3` / `flash-esp32-chip esp32s3`.
