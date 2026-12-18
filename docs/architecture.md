# LibreKey architecture

LibreKey is split into three layers so the protocol code is written once and
each chip port only supplies the hardware seams. The core and the board layer
are ISA-agnostic (`no_std`, bare-metal `target_os = "none"`); fifteen firmware
targets exist across three ISAs: RISC-V (CH32V203, CH32V208, CH32V307, ESP32
C2/C3/C5/C6/C61/H2 and ESP32-P4), Xtensa (ESP32-S3) and ARM Cortex-M
(STM32F411, RP2040, RP2350, nRF52840).

```
+--------------------------------------------------------------+
|                        firmware                              |
|  chip init, clocks, USB HID glue, ticker, button/LED         |
|  composition: Authenticator<FlashStore<HwFlash>, Platform>   |
+----------------------+---------------------------------------+
                       | uses
+----------------------v---------------------------------------+
|                     chip crate                               |
|  FlashStore<F: PageFlash> (generic store logic)              |
|  HwFlash (ch32-hal flash), Entropy (UID + jitter -> DRBG)    |
+----------------------+---------------------------------------+
                       | implements traits from
+----------------------v---------------------------------------+
|                    librekey-core (no_std, no alloc)          |
|  authenticator.rs   CTAPHID channel/FIFO state machine       |
|  ctap2/*            CTAP2 command handlers                   |
|  cbor.rs            CBOR writer/reader                       |
|  crypto.rs          SHA-256, HMAC, HKDF, AES-256-CBC,        |
|                     P-256 ECDSA/ECDH, DRBG                   |
|  state.rs           persisted state snapshot (LKS + version) |
|  storage.rs         Storage trait + MemoryStorage (host)     |
|  platform.rs        Platform trait (RNG + presence)          |
+--------------------------------------------------------------+
```

> Extension design (input confirmation, built-in PIN, BLE transport,
> multi-transport routing): see [`design-input-pin-ble.md`](design-input-pin-ble.md).

## Seams between core and hardware

### `storage::Storage`

Snapshot semantics:

* `begin_commit(total_len)`, `write_page(index, page)` (256-byte pages, last
  zero padded), `finish_commit()` — atomic replacement of the previous
  snapshot.
* `read_state(offset, out)`, `state_len()`, `capacity()`.
* `supports_hot()`, `write_hot(&[u8; 12])`, `read_hot(&mut [u8; 12])`,
  `clear_hot()` — optional hot-metadata log (12-byte record: global sign
  counter, PIN retries, snapshot epoch; default no-op/`false` for stores that
  only support full snapshots).
* `supports_large_blobs()`, `commit_large_blob(&[u8])`, `read_large_blob(&mut [u8])`
  — optional dedicated region for the CTAP large-blob array (default
  `false`/unsupported for flash geometries without a spare erase unit).
* `wipe()` — factory reset (including the hot log and large-blob region).

The core serializes the credential state (epoch, device key, PIN hash/retries,
up to `MAX_CREDENTIALS` = 8 stored discoverable credentials, sequence counter)
into a v7 snapshot of at most `MAX_STATE_SNAPSHOT_LEN = 2288` bytes. The
large-blob array lives in a separate `LargeBlob` value outside `State`: when
`Storage::supports_large_blobs()` is true the v7 snapshot omits it and it is
committed through the dedicated two-bank region; otherwise the legacy v6
layout (`LKS\x06`, body + `large_blob_len u16 | large_blob`, max
`MAX_STATE_LEN = 3314`) is still written. The loader accepts v7, v6 and the
older `LKS5` header (identical body layout to v6); loading a v6/v5 snapshot on
split-capable storage migrates the blob on the next full commit (blob first,
then v7 snapshot). Cold state changes go through `State::commit` via
`Authenticator::commit_state_changes` (transactional: on commit failure the
in-memory state reloads from flash, including the large-blob array). Frequent small changes (global sign
counter, PIN retries) append a 12-byte hot record through `persist_hot()`
instead of rewriting the snapshot; the record is tagged with the snapshot
`epoch`, folded into a full commit when the hot log fills, and stale epochs
are ignored on boot. A failed `State::load` sets `state_corrupt`, locking all
CTAP2 commands except `getInfo` and `reset` with `PROCESSING` instead of
silently falling back to a fresh state. The snapshot is covered only by the
store's per-page CRC32 — there is no MAC, encryption or monotonic rollback
counter yet (see `docs/security-limitations.md`). `FlashStore` in
`crates/librekey-store` implements these semantics on a two-bank append log
plus hot log (shared by all flash-backed chips; `chips/ch32v203/src/store.rs`,
`chips/esp32/src/store.rs`, `chips/stm32f4/src/store.rs` and
`chips/rp/src/store.rs` are thin geometry shims). Default geometry is 20 KiB:
two 16-page snapshot banks (4 KiB each), a 16-page hot log (4 KiB) and two
16-page large-blob banks (4 KiB each). `PageFlash::BANK_PAGES`, `HOT_PAGES`
and `LARGE_BLOB_BANK_PAGES` let a chip override the geometry; setting
`LARGE_BLOB_BANK_PAGES = 0` disables the dedicated region and keeps the blob
embedded in v6. CH32V203 uses 14-page banks + 2 hot pages = 7.5 KiB embedded
(its code region cannot absorb the extra split path), STM32F411 keeps the
12 KiB embedded layout because all three spare 128 KiB sectors are already
used, and RP2040/RP2350/ESP32 use the 20 KiB split layout. See
`docs/ch32v203.md` for the on-flash format.

`PageFlash` (the hardware seam under `FlashStore`) is ISA-agnostic and models
two flash-family differences explicitly:

* `erase_size() -> usize` — erase granularity (256 B on CH32V203, 4 KiB on
  ESP32/RP2040, 128 KiB on STM32F4). `FlashStore` steps by this size when
  clearing a bank, so every erase unit is erased exactly once.
* `bank_offset(bank) -> usize` — where each bank lives in the store address
  space (default contiguous by `BANK_PAGES * 256`); STM32F4 overrides it to
  put bank 0 and bank 1 at the start of two separate 128 KiB sectors, because
  two banks may never share an erase unit (erasing the inactive bank must not
  touch the active snapshot). `hot_offset()` and `large_blob_bank_offset(bank)` place the hot log and the
  two large-blob banks in their own erase units; `BANK_PAGES`, `HOT_PAGES` and
  `LARGE_BLOB_BANK_PAGES` may be overridden per chip.

### Board layer (`librekey-board` + `boards/*`)

Hardware-specific code is split into three layers so a new board is mostly
wiring, not new logic:

1. **chip** (`chips/<chip>`) — MCU services and metadata: flash driver,
   entropy source, hardware transports, `CHIP_NAME`.
2. **storage** — a `librekey_core::storage::Storage` (usually
   `FlashStore<HwFlash<..>>` from `librekey-store`), described by
   `StorageInfo { kind, capacity }`.
3. **peripherals** (`crates/librekey-board/src/peripherals`) — human-interface
   hardware behind small traits:
   * input: `Buttons { confirm(), cancel() }`, `KeyMatrix { scan() -> u16 }`
     (12-bit key mask, `bit = row * 3 + col`);
   * display: `Display { flush(&DisplayBuffer) -> Result<(), ()> }` (+
     `NullDisplay`), 128×64 monochrome LCD/OLED;
   * `Led { set(bool) }` (+ `NoLed`), `Fingerprint { poll(now_ms) }` (+
     `NoFingerprint`, events `None/Detected/Confirmed/Rejected`);
   * `RandomSource { fill_random() }`.

`crates/librekey-board` is hardware-independent and host-tested. It defines:

* `BoardInfo { name, chip: ChipInfo, transports: Transports, peripherals:
  PeripheralsInfo, storage: StorageInfo }` — static metadata (display kind,
  keypad/buttons/led/fingerprint/console flags, `usb_hid`/`ble` transports,
  hardware-RNG flag, flash size, storage kind/capacity);
* reusable **board platforms** implementing `core::platform::Rng`,
  `PromptSink` (output/rendering), `UserInput` (polling semantic events) and
  `UiPlatform: PromptSink + UserInput` (transport/time metadata) — together
  forming the blanket `Platform` bound:
  * `ButtonPlatform<R, B, F = NoFingerprint>` — headless boards: single
    confirm button (short press = Confirm, optional fingerprint), idle press
    sets a discovery request, PIN prompts are not answered;
  * `KeypadOledPlatform<R, B, K, D, L, F = NoFingerprint>` — full boards:
    4×3 keypad + buttons + 128×64 display + LED (+ optional fingerprint),
    including owned prompt copy, PIN entry/cancel, settings menu (`Change PIN`,
    `Unpair BLE`, `Factory reset` with confirmation, `Back`), toasts, screen
    renderer and LED patterns
    (`Off/Solid/SlowBlink 400 ms/FastBlink 120 ms`, WINK 80 ms). Rendering
    peripherals, framebuffer, redraw generation and retry state live in a
    separate `UiRenderer<D, L>` so keypad/button input polling stays independent
    of display code. The loop calls
    `set_time(now)` before `Router::tick`/`on_report` and `present(now, wink)`
    once per iteration; `present` flushes the display only when the UI
    generation changed (1 s retry after a failed flush).
* `Board` trait: `type Storage`, `type Platform`, `info() -> &'static
  BoardInfo`, `into_router() -> (Storage, Platform)`.

Concrete boards (`boards/*`) only wire pins and drivers. Every board crate now
decouples chip and board with KDL v2 profiles (`boards/*.kdl`) parsed by
`crates/librekey-board-config`: a chip feature selects the MCU, an optional
`board-*` feature selects the profile (defaults: `luatos-core-esp32c3` for C3,
`<chip>-devkit` otherwise for ESP32 — including `esp32s3-devkit`, `ch32v203-ref` / `ch32v208-devkit` /
`ch32v307-devkit` / `stm32f411-blackpill` / `rp2040-pico` / `rp2350-pico` /
`esp32p4-devkit` / `nrf52840-dongle` for the USB boards), the shared driver in
`librekey-board-config` (`build_script_for_chip` / `build_script_for_chip_features`, called by each
board's one-line `build.rs`) generates `board_gen.rs` (`BOARD_INFO`, flash/pairing/storage constants,
banner, pin-wiring macros), and the `justfile`/`scripts/package.sh`/host tools query the same
files via the CLI. USB boards also share `crates/librekey-usb`
(`UsbIdentity`, `TransportBuffers`, `run_ctaphid`), so the eight firmwares only
supply pins, drivers and the post-init hook. ESP32-P4's `esp-hal` 1.3 USB OTG
driver implements `embassy-usb-driver` 0.3, so `librekey-usb` also exposes
`next` (feature `usb-next`, `embassy-usb` 0.7). Both wrappers expand the same
macros: `usb_config!` (device descriptor fields), `declare_transport_buffers!`,
`ctaphid_hid_config!` (only the 0.7 `interface_name` field differs) and
`ctaphid_run!`/`ctaphid_loop!` (builder, HID function, packet queue, 5 ms tick,
response drain). Neither embassy-usb version maintains its own glue copy.

| Board crate | Chip crate | Wires | Board platform | Firmware |
| --- | --- | --- | --- | --- |
| `librekey-board-ch32v203-ref` | `librekey-ch32v203` (`ch32-hal`) | 128 KiB internal flash (7.5 KiB compact credential store at the top: 14-page banks + 2 hot pages), ADC-noise-seeded `Entropy`, 4×3 keypad PC0..PC3 × PC4..PC6, buttons PA0/PA2, SSD1306 OLED I2C1 PB8/PB9, LED PC13 | `KeypadOledPlatform` | `firmware/ch32v203` adds USB HID |
| `librekey-board-esp32-devkit` | `librekey-esp32` (`esp-hal` 1.3, feature `esp32c2/c3/c5/c6/c61/h2/s3` + `board-*` profiles) | 20 KiB store in the 24 KiB `storage` flash partition (`FlashRegion`, + 4 KiB BLE bond log), hardware RNG; wiring generated from `boards/*.kdl`: BOOT pin/polarity, console, optional status LEDs, flash mode, `BOARD_INFO`/`READY_BANNER` | `ButtonPlatform` | `firmware/esp32` adds native BLE; `Esp32DevkitBoard::new(peripherals)` returns `BT`/`TIMG0` so main is chip-independent |
| `librekey-board-stm32f411-blackpill` | `librekey-stm32f4` (`embassy-stm32` 0.6) | 12 KiB logical embedded store at the start of flash sectors 5/6/7 (two 128 KiB bank sectors + one 128 KiB hot-log sector; no spare sector for a dedicated large-blob region), UID+jitter DRBG (`Entropy`), KEY button PA0, LED PC13 | `ButtonPlatform` | `firmware/stm32f411` adds USB OTG FS HID (PA11/PA12) |
| `librekey-board-rp2040-pico` | `librekey-rp` (`embassy-rp` 0.10) | 20 KiB store in the top of the 2 MiB QSPI flash (five 4 KiB sectors: two banks + hot log + two large-blob banks), flash-UID+JEDEC+jitter DRBG (`Entropy`), confirm button GPIO15, LED GPIO25 | `ButtonPlatform` | `firmware/rp2040` adds USB device HID |
| `librekey-board-rp2350-pico` | `librekey-rp2350` (`embassy-rp` 0.10, `rp235xa`) | 20 KiB store in the top of the 4 MiB QSPI flash on the Pico 2 (five 4 KiB sectors), hardware TRNG (`Entropy`), KDL-generated `BOARD_INFO`/pins, confirm button GPIO15, LED GPIO25 | `ButtonPlatform` | `firmware/rp2350` adds USB device HID via `librekey-usb`; IMAGE_DEF block + aligned vector table for the RP2350 bootrom |
| `librekey-board-esp32p4-devkit` | `librekey-esp32p4` (`esp-hal` 1.3, dual-core RV32IMAFC) | 20 KiB store in a 24 KiB `storage` flash partition (custom `0x40/0x00`), hardware RNG, KDL-generated `BOARD_INFO`/pins, confirm button GPIO35 (active low), status LED GPIO2; returns `USB_FS` + GPIO26/27 | `ButtonPlatform` | `firmware/esp32p4` adds USB HID via `Usb::new_fs` + esp-hal OTG driver + `librekey-usb::next` |
| `librekey-board-ch32v208-devkit` | `librekey-ch32v208` (`ch32-hal`, RV32IMC) | 7.5 KiB compact store in the top of 128 KiB flash (14-page banks + 2 hot pages), UID+boot-jitter DRBG (`Entropy`), KDL-generated `BOARD_INFO`/pins, confirm PA0 (active high), status LED PC13 (active low) | `ButtonPlatform` | `firmware/ch32v208` adds USB HID via `librekey-usb` (usbd); USB-only, BLE radio not driven yet; see `docs/ch32v208.md` |
| `librekey-board-ch32v307-devkit` | `librekey-ch32v307` (`ch32-hal`, RV32IMAFC) | 20 KiB store in the top of the 236 KiB zero-wait `USR_1` block (16-page banks/hot/large-blob), hardware TRNG (`Entropy`, no software fallback), confirm PA0, LED PE11 (active low) | `ButtonPlatform` | `firmware/ch32v307` adds USB OTG FS HID via `librekey-usb`; see `docs/ch32v307.md` |
| `librekey-board-nrf52840-dongle` | `librekey-nrf52840` (`embassy-nrf` 0.11 vendored, Cortex-M4F) | 20 KiB store in the top of 1 MiB flash (NVMC, 4 KiB erase sectors, 256 B logical pages), hardware RNG (`embassy_nrf::rng::Rng`), confirm SW1 P1.06 (active low), LED LD1 P0.06 (active low) | `ButtonPlatform` | `firmware/nrf52840` adds USB device HID via `librekey-usb`; ExternalXtal HFCLK, RTC1 time driver (32 768 Hz ticks); USB-only, BLE transport not wired yet; see `docs/nrf52840.md` |

### Chip ports

| Crate | Chip | Transport | Notes |
| --- | --- | --- | --- |
| `chips/ch32v203` + `boards/ch32v203-ref` + `firmware/ch32v203` | WCH CH32V203RBT6 (RV32IMAC, 128 KiB flash) | USB HID (`embassy-usb` + `ch32-hal`) | board crate owns store + keypad/OLED/LED platform; firmware only adds USB HID; onboard PIN (`librekey-ui`), 7.5 KiB compact credential store (2 banks × 14 pages + 2 hot pages, embedded LKS v6 state) |
| `chips/ch32v208` + `boards/ch32v208-devkit` + `firmware/ch32v208` | WCH CH32V208RBT6 (RV32IMC, 128 KiB flash, 64 KiB SRAM, BLE radio) | USB HID (`librekey-usb` + `ch32-hal` `usbd`, PA11/PA12) | compact 7.5 KiB store, UID+boot-jitter DRBG (no hardware TRNG), `ButtonPlatform`, USB-only (BLE not driven — no Rust controller stack); see `docs/ch32v208.md` |
| `chips/ch32v307` + `boards/ch32v307-devkit` + `firmware/ch32v307` | WCH CH32V307VCT6 (RV32IMAFC, 480 KiB flash, 64 KiB SRAM) | USB OTG FS HID (`librekey-usb` + `ch32-hal` `otg_fs`, PA11/PA12) | 20 KiB store at top of 236 KiB `USR_1`, hardware TRNG (`ch32-hal::rng::Rng`, no software fallback), `ButtonPlatform`; see `docs/ch32v307.md` |
| `chips/nrf52840` + `boards/nrf52840-dongle` + `firmware/nrf52840` | Nordic nRF52840 (ARM Cortex-M4F, 1 MiB flash, 256 KiB SRAM, hardware RNG, BLE) | USB device HID (`librekey-usb` + vendored `embassy-nrf` USB driver), PCA10059 Dongle reference | 20 KiB store at top of flash (NVMC 4 KiB erase sectors), hardware RNG (`embassy_nrf::rng::Rng`), ExternalXtal HFCLK, `ButtonPlatform`, USB-only (BLE not wired — needs `nrf-sdc` + `trouble-host`); see `docs/nrf52840.md` |
| `chips/esp32` + `boards/esp32-devkit` + `firmware/esp32` | Espressif ESP32 BLE family: RISC-V C2 (RV32IMC, UART0 console), C3 (RV32IMC), C5/C6/C61/H2 (RV32IMAC), Xtensa LX7 S3 (`xtensa-esp32s3-none-elf`, USB Serial/JTAG GPIO20/19, BOOT GPIO0), BLE 5.x | BLE FIDO CTAP2 GATT service (`0xFFFD`) via `esp-radio` BLE controller + `trouble-host` 0.8; USB Serial/JTAG console (UART0 on C2; USB Serial/JTAG + UART0 mirror on C3) | one chip feature selects the HAL/bootloader/DMA/radio features and pin map; board crate owns partition lookup + store + per-chip BOOT platform + console and hands `BT`/`TIMG0` back to the chip-independent firmware; `NativeBle: BleBackend` + `BleSecurityPolicy`; shared `librekey-store`, hardware RNG; see `docs/esp32.md` |
| `chips/stm32f4` + `boards/stm32f411-blackpill` + `firmware/stm32f411` | ST STM32F411CE (ARM Cortex-M4F, 512 KiB flash, 128 KiB SRAM, USB OTG FS) | USB HID (`embassy-usb` + `embassy-stm32` OTG FS driver, PA11/PA12) | first ARM port; store banks in separate 128 KiB sectors 5/6 plus hot log in sector 7 (`bank_offset` + `erase_size`), UID+jitter DRBG (no hardware TRNG on F411), `ButtonPlatform`; see `docs/stm32f411.md` |
| `chips/rp` + `boards/rp2040-pico` + `firmware/rp2040` | Raspberry Pi RP2040 (ARM Cortex-M0+, 264 KiB SRAM, 2 MiB QSPI flash, USB device) | USB HID (`embassy-usb` + `embassy-rp` USB driver) | store in top 20 KiB of QSPI flash (4 KiB sectors: two banks + hot log + two large-blob banks), flash-UID+JEDEC+jitter DRBG (no hardware TRNG on RP2040), `ButtonPlatform`; see `docs/rp2040.md` |
| `chips/rp2350` + `boards/rp2350-pico` + `firmware/rp2350` | Raspberry Pi RP2350A (ARM Cortex-M33, 520 KiB SRAM, 4 MiB QSPI flash, USB device, hardware TRNG) | USB HID (`librekey-usb` + `embassy-usb` + `embassy-rp` USB driver) | store in top 20 KiB of 4 MiB QSPI flash, hardware TRNG (`embassy-rp::trng`), 512-byte-aligned vector table after the bootrom IMAGE_DEF `.start_block`, `ButtonPlatform`; Pico 2 profile selected from KDL |
| `chips/esp32p4` + `boards/esp32p4-devkit` + `firmware/esp32p4` | Espressif ESP32-P4 (dual-core RV32IMAFC, 768 KiB SRAM, USB 2.0 OTG, hardware RNG, no BLE radio) | USB HID (`librekey-usb::next` + `embassy-usb` 0.7 + `esp-hal` 1.3 USB OTG driver, GPIO26/27) | store in the 24 KiB `storage` flash partition (4 KiB sectors, 20 KiB + 4 KiB spare), hardware RNG (`esp-hal::rng::Rng`), `ButtonPlatform`, KDL-generated `BOARD_INFO`/pins; see `docs/esp32.md` |

RP2040 and RP2350 share their `embassy-rp` QSPI flash-to-`PageFlash` glue in
`chips/rp-common` (`HwFlash<FLASH_BYTES, STORE_OFFSET, SECTOR_SIZE>`); only the
entropy source and USB identity differ per chip.

ARM ports share the same `embassy-usb` git revision as CH32V203. The
crates.io `embassy-stm32` 0.6.0 / `embassy-rp` 0.10.0 / `embassy-nrf` 0.11.0
releases predate the driver-trait changes in that revision, so `vendor/` holds
those crates with a minimal USB-driver shim (see `vendor/README.md`).
`embassy-nrf`'s RTC1 time driver ticks at 32 768 Hz, so all `now_ms` helpers
convert ticks with ISA-independent u64 math instead of assuming 1 kHz.

`librekey-ble` holds the backend-agnostic BLE pieces: `BleBackend` seam,
`BleReportSplitter`/`Assembler`, `BleSecurityPolicy`, companion frame
protocol, and `fido` (FIDO-over-BLE frames + `CtapBleBridge` that adapts
FIDO frames to the router's internal 64-byte CTAPHID reports).
The ESP32 RISC-V chip layer is family-generic: `chips/esp32`,
`boards/esp32-devkit` and `firmware/esp32` take one mutually exclusive chip
feature (`esp32c2`/`esp32c3`/`esp32c5`/`esp32c6`/`esp32c61`/`esp32h2`/`esp32s3`,
default `esp32c3`), and all seven are compiled and linked in this repository
(ESP32-S3 via `cargo +esp -Zbuild-std=core,alloc` with the esp-rs Xtensa
toolchain).
ESP32-C5/C61 need `[profile.release.package.esp-hal] opt-level = 2` to keep
esp-hal's `.rwtext.checked` flash path linkable; see `docs/esp32.md`.

### `platform::Platform`

* `transport_mask() -> u8` — transports the board actually exposes
  (`TRANSPORT_USB` / `TRANSPORT_BLE`), reported by `authenticatorGetInfo`
  key 0x09. Boards without a keypad use `ButtonPlatform::with_transports`.
* `fill_random(&mut [u8])` — random bytes for credential IDs, P-256 private
  keys, PIN tokens and the clientPIN key-agreement key.
* `set_prompt(Prompt)` / `poll_user() -> UserEvent` — the core tells the
  platform what it is waiting for (touch/PIN) and polls semantic user input
  non-blockingly from `Authenticator::tick()`. The core emits CTAPHID
  `KEEPALIVE(UP_NEEDED)` every 100 ms while waiting and fails with
  `CTAP2_ERR_USER_ACTION_TIMEOUT` after 30 s.

## Transport layer: CTAPHID (`authenticator.rs`)

* 64-byte HID reports, spec framing: initialization packet
  `CID(4) | CMD|0x80 (1) | BCNT(2) | payload(57)`; continuation packets
  `CID(4) | seq (1, bit 7 clear) | payload(59)` (seq wraps at `0x7F`).
  Device responses use the same framing.
* `CTAPHID_INIT` takes an 8-byte nonce and answers `nonce(8) | CID(4) |
  protocol 2 | device version(3) | capabilities `0x0D` (WINK, CBOR, NMSG: no
  CTAP1/U2F)`.
* Up to 4 channels, broadcast channel `0xFFFFFFFF` for `INIT`, `PING`.
* `CTAPHID_CANCEL` itself gets no reply. On the request's own CID, or on the
  broadcast CID, it cancels the pending request of that transport, which then
  answers `0x2D`; on any other CID it is ignored.
* `MAX_MSG = 1024` bytes inbound, `MAX_TX = 1024` bytes outbound.
* Responses are serialized in `tx_buf` and popped as 64-byte reports with
  `next_packet()`; the caller must drain them before feeding another host
  packet.
* `Router` allocates a `CtapHidLink` only for the transports in
  `platform.transport_mask()` (USB-only boards no longer reserve the BLE
  link's buffers, and BLE-only boards no longer reserve USB's). Outputs for a
  transport without a link are dropped.
* The engine outbox is a small FIFO (3 × 1 KiB). `flush_outbox` walks it in
  order but skips messages whose link is currently busy, so a slow transport
  cannot block another transport's responses or reorder its own queue. A real
  response may reclaim a queued keepalive slot when the outbox is full; pure
  keepalives are dropped instead of displacing responses.
* Cross-channel state is owned: `getNextAssertion` only accepts the
  transport/channel that started the assertion sequence (a foreign request is
  rejected without consuming the set), and largeBlobs `set` fragments are
  bound to their originating channel. Both sequences expire after
  `ASSERTION_SEQUENCE_TIMEOUT_MS` (30 s idle).
* Pending CTAP2 operations (waiting for UP) are finished from `tick()`.

## CTAP2 layer (`ctap2/`)

Handlers write CBOR into `out[..]`; the dispatcher prepends the status byte
(`0x00` = OK) and wraps the result in a CTAPHID `CBOR` message. CTAP2 errors
are also returned as a CTAPHID `CBOR` response whose payload is the single
CTAP status byte — `CTAPHID_ERROR` is reserved for transport errors (and for
`CTAPHID_CANCEL`, which answers with `0x2D`).

| Command | File | Notes |
| --- | --- | --- |
| 0x01 `makeCredential` | `make_credential.rs` | ES256 only, `none` attestation, `excludeList`, `credProtect`, `rk`, `uv`/`pinUvAuthParam` |
| 0x02 `getAssertion` | `get_assertion.rs` | `allowList` or discoverable credentials in newest-first order, `up=false` silent assertions, credProtect enforcement |
| 0x08 `getNextAssertion` | `get_assertion.rs` | iterates the assertion set captured by `getAssertion` |
| 0x04 `getInfo` | `get_info.rs` | `versions=["FIDO_2_0"]`, `extensions=["credProtect"]`, `pinUvAuthProtocols=[2,1]`. Advertises `pinUvAuthToken` in clientPIN mode |
| 0x06 `clientPIN` | `client_pin.rs` | Protocols 2 (HKDF-SHA-256 + AES-256-CBC) and 1 (direct AES-256-CBC), 8 PIN retries. 0x05 and 0x09 take `pinUvAuthParam` as optional; three consecutive wrong PIN values answer `CTAP2_ERR_PIN_AUTH_BLOCKED` until the `Authenticator` is recreated |
| 0x07 `reset` | `authenticator.rs` | Requires UP, wipes storage and PIN. On a platform whose `has_display()` is `false`, refused with `CTAP2_ERR_NOT_ALLOWED` once 10 s have passed since power-up |

These behaviours were added on 2026-12-18 and are accepted on the host test
suite only; none has been exercised against a real WebAuthn client. The
acceptance record is `docs/improvement-plan.md`.

Credential model (current implementation):

* Discoverable (resident) credentials have a `32`-byte random credential ID
  and live in the state table (8 slots total): `StoredCredential` stores
  `cred_id`, `rp_id_hash`, `private_key`, `sign_count`, creation `seq`, flags
  (RK, credProtect level, credBlob) and the user entity fields plus an
  optional credBlob.
* Non-discoverable credentials are stateless (`crates/librekey-core/src/cred_id.rs`).
  Their credential ID is a 145-byte wrapper:
  `version(1) | nonce(16) | ciphertext(112) | tag(16)`. The plaintext holds
  `private_key(32) | rp_id_hash(32) | flags(1) | cred_blob_len(1) |
  cred_blob(32) | reserved(14)`, encrypted with AES-256-CBC under
  `HMAC-SHA256(device_key, "librekey-cred-enc-v1")` (IV = nonce) and
  authenticated with a 16-byte truncated HMAC-SHA256 over the first 129 bytes
  under `HMAC-SHA256(device_key, "librekey-cred-mac-v1")`. `device_key` is a
  random 32-byte secret generated on first use and persisted in the state
  snapshot. Registration of a stateless credential does not consume a slot and
  (after the device key exists) writes no flash; assertions match wrapped IDs
  from `allowList` (and `excludeList` decodes them too), rejecting bad tags
  and wrong RP hashes.
* `getInfo.maxCredentialIdLength` reports `MAX_CRED_ID_LEN = 145`.
* At most one stateless candidate is kept per assertion request (the first
  matching wrapped ID in `allowList`); resident matches are unaffected.
* All assertions bump the global signature counter. On stores with hot support
  (all flash chips) the counter and PIN retries are appended to the hot log
  (no full snapshot rewrite per login); the hot record is tagged with the
  snapshot epoch and folded into a full commit when the log fills.
  `authenticatorData.signCount` reads the live counter.

### State snapshot format (`state.rs`)

Header `"LKS"` + format version byte (currently `7`), all integers big-endian;
every full commit bumps `epoch`:

```
"LKS" + version 7 | epoch u32 | device_key 32 | pin_set u8 | pin_retries u8 | uv_mode u8 | next_seq u32 | cred_count u8
| min_pin_length u8 | pin_len_codepoints u8 | flags u8 | global_sign_count u32
| rp_count u8 | rp_hashes[32 x rp_count]
[pin_hash 16 B if pin_set]
cred_count x {
  cred_id 32 | rp_id_hash 32 | private_key 32 | sign_count u32 | seq u32 | flags u8
  user_id_len u8 | user_id | user_name_len u8 | user_name | user_display_len u8 | user_display
  cred_blob_len u8 | cred_blob
}
```

Legacy v6 (`"LKS\x06"`) and v5 (`"LKS5"`) append `large_blob_len u16 |
large_blob` and are used only when the storage has no dedicated large-blob
region. On split storage the blob is a standalone page record written
ping-pong into two banks (same `LK` page header + CRC32, magic/seq namespace
separate by region), so updating largeBlobs never rewrites credentials and
credential commits never carry the 1 KiB array.

Hot record (12 bytes, little-endian):
`global_sign_count u32 | pin_retries u8 | reserved [3] | epoch u32`.
`State::apply_hot` accepts it only when `epoch == snapshot.epoch` and
`pin_retries <= MAX_PIN_RETRIES`. On flash, each hot record occupies one
256-byte page (magic `LH` + version + payload + CRC32, appended in page order);
when no erased page remains `write_hot` returns `StorageError::Full` and the
core performs a full commit, then clears the hot region.

Format changes bump the version byte. The loader keeps an explicit path for
older headers: v6/v5 snapshots are accepted and migrated to v7 + dedicated
blob region on split storage (or rewritten as v6 on embedded storage) on the
next full commit, so a firmware update does not lock or wipe
credentials/PIN/blob merely because the header changed. A future layout
change must add its own decode/migration arm instead of reusing the new parser;
unknown headers remain `Corrupt` and lock the device until reset.

## Crypto choices

* `p256` 0.13.2 (`ecdsa`, `ecdh`, `arithmetic`), `sha2` 0.10.9, `hmac` 0.12.1,
  `aes` 0.8.4 with `default-features = false` — pure Rust, `no_std`, no
  allocator. `p256` 0.14 was avoided because it pulls the reworked
  `ecdsa 0.17` / `sha2 0.11` API.
* AES-256-CBC for clientPIN is implemented in `crypto.rs` on top of the `aes`
  block cipher with a zero IV as required by CTAP2.
* `Drbg`: SHA-256 in counter mode, `block = SHA256(key || counter_le)` with a
  byte-stream buffer so `fill()` calls are chunk-independent. After each
  block the key is ratcheted (`SHA256(key || block || label)`) for backtracking
  resistance; `reseed()` mixes in fresh input; `Drop` wipes key/block.
* Sensitive buffers (credential private keys, PIN hash, PIN tokens, key
  agreement scalar, session keys, decrypted PINs, DRBG state) are wiped with
  volatile writes via `crypto::zeroize` when dropped or replaced. Pending
  registration (`PendingMakeCredential`) and assertion sets (`AssertionSet`,
  which may hold a stateless credential's private key) implement `Drop`, so
  touch-cancel/deny/timeout/PIN-cancel/exhausted-sequence paths wipe them
  automatically instead of relying on manual cleanup at each call site.
* A failed durable PIN retry decrement (`write_hot` error) fails closed: the
  in-memory counter is forced to 0 (PIN blocked until reset) and the command
  reports `PROCESSING`, rather than leaving the old retry budget restorable by
  a reboot.
* `sign_der` uses RFC 6979 deterministic ECDSA via `p256::ecdsa::SigningKey`.

## Host test harness (`librekey-host`)

* `HostPlatform`: seeded DRBG + scripted user presence (`auto_present` or
  queued events pushed by tests). The user-facing desktop simulator is the
  sibling project `librepass`, which uses `librekey-core` directly.
* `tests/router.rs`: 8 tests for multi-transport routing (channel isolation,
  busy, cancelled origins, delayed responses, WINK, channel-scoped assertion
  sequences with expiry, link allocation from the transport mask, fair outbox
  draining under a busy link) plus idle platform poll.
* `tests/ui_pin.rs`: 10 tests for prompt/event UI behaviour and onboard PIN.
* `VirtualAuthenticator`: speaks CTAPHID over an in-memory 64-byte-report
  "USB cable" (`init`, `transact`, `send_message`/`pump`, `ctap2`,
  `get_info`, `storage_snapshot`), with a virtual clock advanced per pump.
* `tests/flows.rs`: 11 end-to-end tests covering getInfo, framing errors,
  makeCredential/getAssertion (including signature verification),
  resident credentials ordering, clientPIN protocol 1 and 2 (including PIN
  blocking), credProtect levels, state persistence across reboot, silent
  assertions, reset, and UP keepalive/cancel/timeout.
* `tests/ble_frames.rs`: 6 tests driving the real `Router` through
  `librekey-ble::fido` (`CtapBleBridge` + FIDO frame assembler/splitter):
  local PING echo, MSG `getInfo` round trip, large frame / large PING,
  unknown command error, empty MSG, reconnect with a fresh synthetic INIT.
* Flash store tests live in `crates/librekey-store/src/lib.rs` and use a
  fake flash that enforces NOR semantics (programming non-erased pages fails).

## Diagrams

Board wiring and the software/board layering above are maintained as KDL v2
sources in [`schematics/`](schematics/) and rendered with `just schematics`
(`crates/librekey-schematic`): `ch32v203-ref-schematic.png`,
`esp32c3-devkit-schematic.png` and `architecture-overview.png`. The renderer
ships seven visual themes (`paper`, `blueprint`, `dark`, `mono`, `pinout`, `sketch`, `pixel`), selectable via
`style="…"` in the KDL source or `--style`/`--themes` on the CLI; the docs diagrams are
rendered with `style="pixel"` (8-bit style) and theme previews are in `docs/schematics/styles/`.
