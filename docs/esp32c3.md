# ESP32-C3 port — native BLE authenticator

LibreKey's second hardware port (and the first **BLE-only** one): a passkey
authenticator for the Espressif **ESP32-C3** using `esp-hal` 1.3 +
`esp-radio`'s BLE controller + [`trouble-host`](https://github.com/embassy-rs/trouble)
for the host-side BLE stack (GATT server, SMP with LE Secure Connections and
bonding).

The ESP32-C3 is a single-core RV32IMC MCU (160 MHz, 400 KiB SRAM, 384 KiB
ROM) with Wi-Fi 4 + **Bluetooth LE 5.0** and a fixed-function **USB
Serial/JTAG** controller. It has **no USB-OTG**, so a USB-HID CTAPHID
transport is impossible on this chip; the host transport is BLE (CTAP2 over
BLE), and the USB port is only a console for logs and pairing codes.

The firmware and chip layer are written as **ESP32-C family** code: only the
chip feature (`esp32c3`), the target triple and the pin map are C3-specific.
ESP32-C2 / C6 / C61 reuse the same crates with a different chip feature (see
[Other ESP32-C chips](#other-esp32-c-chips)); only **ESP32-C3** is compiled
and verified in this repository so far.

## Stack

| Layer | Choice |
| --- | --- |
| HAL | `esp-hal` 1.3.0 (`unstable`) |
| BLE controller (HCI + ROM blobs) | `esp-radio` 1.0.0-rc.0 (`ble`, `unstable`), `BleConnector::new(peripherals.BT, cfg)` |
| RTOS / timers | `esp-rtos` 0.5.0 (`esp-radio`, `embassy`), `esp_rtos::start(timg0.timer0)` |
| Executor / time | `embassy-executor` 0.10, `embassy-time` 0.5.1, `embassy-futures` 0.1.2, `embassy-sync` 0.8.0 |
| BLE host (GATT + SMP) | `trouble-host` 0.8.0 (`security`, `default-packet-pool-mtu-255`) |
| Allocator | `esp-alloc` 0.12.0, 64 KiB heap for trouble packet pools / crypto |
| Panic / prints | `esp-backtrace` 0.21 (`println`, `panic-handler`), `esp-println` 0.19 (`jtag-serial`) |
| Target | `riscv32imc-unknown-none-elf` |

Version notes that matter when updating:

* `trouble-host` 0.8 uses `embassy-sync` **0.8** and `embassy-time` 0.5; the
  `embassy-sync` channels in our code must be the same 0.8 version that
  trouble's GATT macros expect (`CriticalSectionRawMutex`).
* `esp-bootloader-esp-idf` 0.7's `partitions` module needs `unstable-hal`, and
  its chip feature (`esp32c3`) must be enabled in both the chip crate and the
  firmware.
* The linker script belongs to `esp-bootloader-esp-idf` (rendered into its
  `OUT_DIR`); `firmware/esp32c3/build.rs` only adds `-Tlinkall.x` for the
  firmware binary. Host builds do not use it.
* `esp-hal` pulls `critical-section` with `restore-state-u32`; `ch32-hal`
  expects a different restore-state feature, so host tests must exclude the
  ESP firmware:

  ```sh
  cargo test --workspace --offline --exclude librekey-fw-esp32c3
  ```

## Repository layout (ESP32-C3)

```
crates/
  librekey-store/    Shared two-bank snapshot flash store (no_std, host-tested).
                     Extracted from chips/ch32v203/src/store.rs; used by both
                     CH32V203 (256 B pages) and ESP32-C3 (4 KiB sectors).
  librekey-ble/      Adds `fido`: FIDO over BLE frame assembler/splitter and
                     the `CtapBleBridge` (FIDO frames <-> internal CTAPHID
                     reports), plus `BleBackend::pairing_passkey`.
chips/
  esp32c3/           librekey-esp32c3:
                     store.rs   re-exports librekey-store with C3 geometry
                                (SECTOR_SIZE 4096, STORE_BYTES 16 KiB)
                     hw.rs      Entropy (hardware RNG) + HwFlash (FlashRegion
                                -> PageFlash, 4 KiB sector erase)
                     ble.rs     FidoService/FidoServer GATT + NativeBle
                                (BleBackend) + trouble-host runner task
boards/
  esp32c3-devkit/    librekey-board-esp32c3-devkit (see Repository layout
                     in README): Esp32c3DevkitBoard, BootButton (GPIO9),
                     Console (USB Serial/JTAG + prompt_passkey),
                     BoardEntropy, BoardParts; BoardInfo metadata
firmware/
  esp32c3/           librekey-esp32c3 binary:
                     partitions.csv  nvs / phy_init / factory 2 MiB / storage
                     main.rs         board bring-up, BLE controller setup,
                                     Router + NativeBle + policy loop
```

## Architecture

```
                    ┌──────────── librekey-core (unchanged) ────────────┐
                    │  Router (TransportId::Ble)  ──  CTAP2 engine      │
                    └───────▲──────────────────────────────┬────────────┘
       CTAPHID reports (64 B)│                              │ CTAPHID reports (64 B)
                    RX_REPORTS (embassy channel)   TX_REPORTS (embassy channel)
                    ┌───────┴──────────────────────────────▼────────────┐
                    │ chips/esp32c3/ble.rs  (async, trouble-host task)  │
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
  `pairing_passkey` / `unbind_all` raise the corresponding `Signal`s consumed
  by the BLE task.
* `ble::run(controller, resources, address)` builds the trouble-host stack
  (`KeyboardOnly` IO capabilities, static random address) and joins the stack
  runner with `peripheral_task`. `peripheral_task` waits for the discovery
  request, advertises (`0xFFFD` 16-bit service UUID + name `LibreKey-C3`) as
  connectable undirected, accepts a connection, attaches the GATT server and
  runs `connected_loop` until disconnect or unbind.
* No changes to `librekey-core`: the bridge keeps the `Router`'s
  `TransportId::Ble` CTAPHID path untouched.

## GATT service (FIDO CTAP2 over BLE)

Service `0000fffd-0000-1000-8000-00805f9b34fb` (`0xFFFD`):

| Characteristic | UUID | Properties | Permissions | Value |
| --- | --- | --- | --- | --- |
| `fidoControlPoint` | `f1d0fff1-deaa-ecee-b42f-c9ba7ed623bb` | write, write without response | authenticated | `[u8; 512]` |
| `fidoStatus` | `f1d0fff2-deaa-ecee-b42f-c9ba7ed623bb` | notify | authenticated | `[u8; 64]` (notification payload buffer; chunk size = min(ATT MTU − 3, 512)) |
| `fidoControlPointLength` | `f1d0fff3-deaa-ecee-b42f-c9ba7ed623bb` | read | open | `[0x00, 0x02]` = 512 (u16 LE) |
| `fidoServiceRevisionBitfield` | `f1d0fff4-deaa-ecee-b42f-c9ba7ed623bb` | read, write | read open, write authenticated | `0x20` (FIDO2) |

* GATT table: `attribute_table_size = 32`, `connections_max = 1`,
  `L2CAP_CHANNELS_MAX = 2` (ATT + SMP), `CONNECTIONS_MAX = 1`.
* `control_point` and `status` are protected with
  `permissions(authenticated)`; in addition the write path checks
  `link_security()` (`SecurityLevel::encrypted() && authenticated()`) before
  forwarding anything, so unencrypted or Just-Works links never reach the
  application layer.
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

> **Known issue (pre-existing, not changed here):** `librekey-core`'s
> `CtapHidLink` uses the *opposite* bit convention from the CTAPHID spec
> (initial command packets carry the bare command value, continuation
> packets carry `0x80 | seq`; the spec sets bit 7 on the initial command and
> clears it on continuations). `CtapBleBridge` adapts to the core's internal
> convention. This does not affect BLE hosts (they never see CTAPHID), but it
> may break USB-HID interoperability with real OS/browser hosts — worth a
> separate fix/decision.

## Security and pairing

* Pairing uses **LE Secure Connections** from trouble-host's SMP with
  `IoCapabilities::KeyboardOnly` → **Passkey Entry**: the host displays a
  6-digit code, the device keyboard (here: the USB serial console) enters it.
* No just-works fallback: trouble is configured with `KeyboardOnly`, and the
  `BleSecurityPolicy` answers `Reject` when the capability does not match.
* Passkey Entry flow on this headless board:
  1. Host initiates pairing; trouble emits `PassKeyInput`.
  2. The BLE task sends `BleControl::PairingPasskeyInput` to the main loop;
     the policy answers `PairingIo::KeyboardOnly`.
  3. The firmware prints `LibreKey: enter 6-digit pairing passkey:` on the
     USB serial console (GPIO19/18, 115200 8N1) and reads 6 digits + Enter
     (backspace supported). 30 s timeout → `PairingIo::Reject` →
     `pass_key_cancel()`.
  4. `ble.pairing_passkey(code)` delivers the code (`PairingIo`
     `pairing_passkey` default method added to `BleBackend`).
* Numeric Comparison (`PassKeyConfirm`/`PassKeyDisplay`) is only possible if
  the backend answers `DisplayYesNo`; this board has no display, so the
  policy rejects it. `BleSecurityPolicy::new(PairingIo::KeyboardOnly)`.
* `reset` / `unbind_all` (`UNBIND` signal) clears trouble-host's in-RAM bond
  table and drops the current connection; the stack then returns to waiting
  for the next discovery window.
* Advertising is **off by default**: a press of the BOOT button (GPIO9, active
  low) while idle opens a 60 s discovery window (`policy.open_discoverable`);
  connection or timeout stops advertising. During a CTAP2 touch prompt, a
  GPIO9 press is `UserEvent::Confirm` (edge triggered).

### Known security/functional limitations (ESP32-C3 bring-up)

1. **Bonds are RAM-only.** trouble-host 0.8 exposes bond storage only in
   memory (`with_bond_information` / `add_bond_information` /
   `remove_bond_information`); no persistent `BondStore` trait exists yet.
   Every reset/reflash/brown-out loses bonds and requires re-pairing.
   Persisting `BondInformation` into the `storage` partition (next to the
   credential store) is follow-up work.
2. **Address privacy.** The stack uses a static random address generated from
   the hardware RNG (`address[0] |= 0xC0`) per boot, not a Resolvable Private
   Address (RPA) with IRK rotation. Design §5.5 asks for RPA; trouble-host's
   RPA support is follow-up work.
3. **No local PIN keypad / display.** The board runs in `clientPIN` mode
   (`uv_mode = false`, default): user verification is the host-entered PIN
   over CTAP2, user presence is the BOOT button, internal-PIN prompts get no
   answer. Pairing codes are typed on the serial console. Numeric Comparison,
   OLED/keypad UI (`librekey-ui`) and a status LED (GPIO8 on DevKitM-1 is a
   WS2812 needing an RMT driver) are not wired.
4. **No on-hardware validation in this repo yet.** The firmware compiles and
   links; flashing/scan/pair/WebAuthn flows still need to be verified on a
   real ESP32-C3 devkit (see checklist below).
5. `esp-radio` is `1.0.0-rc.0`; APIs may change. `trouble-host` security is
   opt-in via the `security` feature (enabled).

## Board wiring (ESP32-C3-DevKitM-1 style, 4 MiB flash)

| Peripheral | ESP32-C3 pin | Use |
| --- | --- | --- |
| USB Serial/JTAG D+ / D− | GPIO19 / GPIO18 | Console (logs, Passkey Entry code input), 115200 8N1 |
| BOOT button | GPIO9 (active low, internal pull-up) | Touch confirm (`Confirm`), idle press opens 60 s discovery window |
| BLE antenna | on-board | FIDO2 over BLE |

No external parts are required.

## Flash layout (`firmware/esp32c3/partitions.csv`)

ESP-IDF partition table (4 MiB flash, offset `0x8000` as expected by the
2nd-stage bootloader):

| Name | Type / subtype | Offset | Size | Purpose |
| --- | --- | --- | --- | --- |
| `nvs` | data / nvs | 0x9000 | 0x4000 | unused |
| `phy_init` | data / phy | 0xd000 | 0x1000 | RF calibration |
| `factory` | app / factory | 0x10000 | 0x200000 (2 MiB) | firmware |
| `storage` | custom `0x40`/`0x00` | next free (0x210000) | 0x4000 (16 KiB) | credential store |

The credential store uses the shared `librekey-store` two-bank format: 2 banks
× 32 pages × 256 B = 16 KiB; each bank is two 4 KiB sectors, so `HwFlash`
erases the inactive bank's sector pair per page-erase request (only the
inactive bank is ever erased, so the active snapshot stays intact).

## Build and flash

Prerequisites: Rust stable + `rustup target add riscv32imc-unknown-none-elf`,
and [`espflash`](https://github.com/esp-rs/espflash) (`cargo install espflash`)
for flashing/monitoring.

```sh
# Build (from the workspace root)
cargo build -p librekey-fw-esp32c3 --release --target riscv32imc-unknown-none-elf
# Output: target/riscv32imc-unknown-none-elf/release/librekey-esp32c3

# Flash app + this project's partition table, then monitor the console
espflash flash --monitor --partition-table firmware/esp32c3/partitions.csv \
    target/riscv32imc-unknown-none-elf/release/librekey-esp32c3

# Or via the justfile (see README "Recipes"):
just flash-esp32            # build + espflash flash --monitor (auto port)
just flash-esp32 /dev/tty.usbmodem1101   # explicit port; BAUD=921600 overrides speed
just package                # also writes librekey-esp32c3-merged.bin when espflash is installed
```

`cargo build` through the `espflash` wrapper (`cargo espflash flash --monitor`)
also works if `.cargo/config.toml` runner is configured; the plain command
above needs no runner config.

Console after boot:

```
LibreKey ESP32-C3 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.
```

Press BOOT → `LibreKey: discovery window open for 60 s` → BLE advertising
starts (`BLE advertising`). Pair from the host (e.g. `bluetoothctl` or a
FIDO2 BLE client); the console prompts for the 6-digit passkey shown by the
host.

### Host-side build/tests

```sh
# Protocol/core/BLE/store tests (93 tests as of this milestone)
cargo test --workspace --offline --exclude librekey-fw-esp32c3
# CH32V203 firmware regression
cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf --offline
# ESP32-C3 chip crate check
cargo check -p librekey-esp32c3 --target riscv32imc-unknown-none-elf
```

`librekey-fw-esp32c3` must be excluded from host tests: its `esp-hal`
dependency enables `critical-section/restore-state-u32`, which conflicts with
`ch32-hal`'s feature on the host target, and the firmware is `no_main` RISC-V
only.

## Resource usage (ESP32-C3, release)

`cargo build -p librekey-fw-esp32c3 --release --target riscv32imc-unknown-none-elf`:

| Section | Size (B) |
| --- | --- |
| `.text` | 407 682 |
| `.rodata` | 58 616 |
| `.rwtext` | 5 772 |
| `.data` | 8 096 |
| `.bss` | 101 732 |
| Total (llvm-size -A) | **936 363** |

The factory partition is 2 MiB, so there is ample room; most of `.text` is
the precompiled Wi-Fi/BLE ROM blobs linked by `esp-radio`. Static RAM
(`.bss` ~99 KiB) includes the 64 KiB heap (`esp_alloc`), trouble-host
`HostResources` (packet pools, connections, L2CAP channels) and the BLE
controller state; ESP32-C3 has 400 KiB SRAM.

## Hardware bring-up checklist

1. Flash with the command above; confirm the console banner appears over USB
   Serial/JTAG (115200).
2. Press BOOT; a BLE scanner should see `LibreKey-C3` advertising service
   `0xFFFD`.
3. Pair from a host: confirm the console asks for the 6-digit passkey, enter
   the code shown on the host, and that the link reaches encrypted +
   authenticated (`BLE host connected (bonded, encrypted)`).
4. Use a FIDO2-over-BLE client to call `authenticatorGetInfo` (expect
   `versions: ["FIDO_2_0"]`, `pinUvAuthProtocols: [2, 1]`, `maxMsgSize: 1024`),
   then `makeCredential` (touch BOOT to confirm) and `getAssertion`.
5. Verify `authenticatorReset` / unbind clears bonds and the next connection
   must re-pair.
6. Check timing/keepalive behaviour during the 30 s touch prompt and the
   100 ms `KEEPALIVE` notifications.

## Other ESP32-C chips

The chip layer is parameterized by the Espressif chip feature rather than
hard-coded to C3:

* `chips/esp32c3/Cargo.toml` — add the chip feature (e.g. `esp32c2`,
  `esp32c6`, `esp32c5`) to the `esp32c3 = [...]` list / rename the feature;
  `esp-hal`, `esp-radio`, `esp-rtos`, `esp-alloc`, `esp-backtrace`,
  `esp-println`, `esp-bootloader-esp-idf` all take per-chip features.
* `firmware/esp32c3/Cargo.toml` — enable the same chip feature on the
  firmware deps and on `librekey-esp32c3`.
* Pick the target triple: `riscv32imc-unknown-none-elf` for C2/C3,
  `riscv32imac-unknown-none-elf` for C6/C5/C61.
* Adjust `boards/esp32c3-devkit` (BOOT pin, console) and `firmware/esp32c3/src/main.rs` for the USB Serial/JTAG
  pins (C3: GPIO9 / GPIO19,GPIO18; C6 has USB Serial/JTAG on GPIO12/13 and
  BOOT on GPIO9; C2 has UART0 console instead of USB Serial/JTAG).
* Flash/partition sizes differ (C2 has 4 MiB max, C6 4–8 MiB); keep the
  `storage` partition at least `STORE_BYTES` (16 KiB) and aligned to 4 KiB.
* BLE controller (`esp-radio::ble::controller::BleConnector`) and trouble-host
  are chip-independent; the `stack-memory`/packet-pool sizing should be
  re-checked per chip.

Only ESP32-C3 has been compiled here; other variants should be validated the
same way (`cargo build` + bring-up checklist).