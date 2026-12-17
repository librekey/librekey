# Porting LibreKey to another chip

The protocol core (`librekey-core`) is `no_std`, allocation-free and has no
chip dependencies. A new MCU port (RISC-V or ARM; see the STM32F411 and
RP2040 ports for ARM examples) needs four things:

1. a `Storage` implementation (power-loss safe snapshot storage),
2. a `Platform` implementation (random bytes + non-blocking user presence),
3. a `Router` (or equivalent) transport feeding 64-byte CTAPHID reports to
   `Router::on_report(TransportId::Usb, &report, now_ms)` and sending
   `Router::next_packet(TransportId::Usb, &mut out)` reports,
4. a tiny main loop that calls `Router::tick(now_ms)` periodically.

## 1. Storage

Implement `librekey_core::storage::Storage`:

```rust
trait Storage {
    fn capacity(&self) -> usize;            // >= MAX_STATE_LEN (3314)
    fn state_len(&mut self) -> usize;
    fn begin_commit(&mut self, total_len: usize) -> Result<(), StorageError>;
    fn write_page(&mut self, index: usize, page: &[u8; 256]) -> Result<(), StorageError>;
    fn finish_commit(&mut self) -> Result<(), StorageError>;
    fn abort_commit(&mut self);
    fn read_state(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, StorageError>;
    fn wipe(&mut self) -> Result<(), StorageError>;
}
```

Requirements:

* After any power loss, `read_state` must return either the previous complete
  snapshot or the new complete snapshot — never a mixture.
* Pages are 256 bytes; the last page is zero padded. The core's snapshots are
  at most `MAX_STATE_LEN = 3314` bytes.
* Optional hot-metadata log: override `supports_hot() -> true` and implement
  `write_hot(&[u8; 12])`, `read_hot(&mut [u8; 12])`, `clear_hot()` to append
  epoch-tagged sign-counter / PIN-retry records without rewriting the snapshot
  (see `librekey-store::FlashStore`; the 12-byte record layout is in
  `librekey-core::storage`). Stores that only support full snapshots keep the
  defaults (no hot support).

Reuse on NOR flashes: depend on `crates/librekey-store`
(`FlashStore<F: PageFlash>`, already used by CH32V203 with 256-byte pages,
ESP32/RP2040 with 4 KiB sector erase and STM32F4 with 128 KiB sector
erase) and implement `PageFlash` for the new flash driver:

```rust
trait PageFlash {
    fn read(&mut self, offset: usize, out: &mut [u8]);
    fn program(&mut self, offset: usize, data: &[u8; 256]) -> Result<(), StorageError>;
    fn erase(&mut self, offset: usize) -> Result<(), StorageError>;
    // Optional overrides for coarser or non-contiguous flash:
    // Optional geometry / erase granularity:
    const BANK_PAGES: usize = 16; // override for tighter flash (CH32V203: 14)
    const HOT_PAGES: usize = 16;  // override for tighter flash (CH32V203: 2)
    const LARGE_BLOB_BANK_PAGES: usize = 16; // 0 = no dedicated blob region (embedded v6)
    fn bank_offset(&self, bank: usize) -> usize { bank * Self::BANK_PAGES * 256 }
    fn hot_offset(&self) -> usize { BANKS * Self::BANK_PAGES * 256 }
    fn erase_size(&self) -> usize { 256 }
}
```

Constants to adapt: `BANK_PAGES` (16 default, 14 on CH32V203),
`HOT_PAGES` (16 default, 2 on CH32V203), `LARGE_BLOB_BANK_PAGES` (16 default,
0 on CH32V203/STM32F411), `STORE_BYTES` (20 KiB default, 7.5 KiB on CH32V203,
12 KiB logical on STM32F411), `FLASH_BYTES` (chip flash size), `is_erased()`
(erased word pattern: `0xFFFFFFFF`, `0xE339E339` for CH32V203) and the store
offset inside flash. The store logic is host-testable with a fake flash; port
its unit tests too.

`BANK_PAGES * 240` is the snapshot capacity: with a dedicated blob region it
must be ≥ `MAX_STATE_SNAPSHOT_LEN` (2288), otherwise ≥ `MAX_STATE_LEN`
(3314). Two banks are required for atomic bank switching, plus `HOT_PAGES`
erase-unit-isolated pages for the hot metadata log. `LARGE_BLOB_BANK_PAGES`
> 0 adds two ping-pong blob banks after the hot region (each at least 5 pages
so 1024 bytes + framing fit, and each isolated in its own erase units);
setting it to 0 keeps the large-blob array embedded in the v6 snapshot. Erase granularity
is handled by the two optional methods:

* `erase(offset)` must erase the whole erase unit containing `offset`, and
  `erase_size()` reports that unit (4 KiB sector on ESP32/RP2040, 128 KiB
  sector on STM32F4). `FlashStore` steps by `erase_size()` when clearing a
  bank so each unit is erased exactly once; the default 256 B matches
  page-erase parts like CH32V203.
* Banks must never share an erase unit with each other or with firmware code.
  If the MCU's erase unit is larger than one 4 KiB bank (STM32F4's 128 KiB
  sectors), override `bank_offset(bank)` to place bank 0 and bank 1 at the
  start of two separate sectors and reserve both sectors in the linker script
  (`code region ≠ store region`). Contiguous banks are fine when one bank is
  exactly one sector (RP2040) or smaller than a sector (ESP32 RISC-V family).

Examples: `chips/stm32f4/src/hw.rs` (`bank_offset = bank * 128 KiB`,
`erase_size = 128 KiB`) and `chips/rp/src/hw.rs` (contiguous, `erase_size =
4 KiB`).

## 2. Board crate and Platform

`librekey-core` now talks to hardware through two traits:
`Rng` (`fill_random`), `PromptSink` (`set_prompt`), `UserInput`
(`poll_user`) and `UiPlatform: PromptSink + UserInput` (`transport_mask`,
`set_time`); a type implementing `Rng + UiPlatform` satisfies the combined
`Platform` bound. Do **not** implement the prompt
state machine from scratch: `crates/librekey-board` provides two generic
platforms on top of small peripheral traits, and a new port is expected to be a
thin `boards/<name>` crate that wires pins and drivers:

* `ButtonPlatform<R, B, F = NoFingerprint>` — single confirm button (optional
  fingerprint), no display/keypad; idle press sets `take_discovery_request()`.
* `KeypadOledPlatform<R, B, K, D, L, F = NoFingerprint>` — 4×3 keypad +
  confirm/cancel buttons + 128×64 display + LED (+ optional fingerprint);
  includes PIN entry, settings menu, toasts and rendering.
* Peripheral traits (`librekey_board::peripherals`): `Buttons { confirm,
  cancel }`, `KeyMatrix { scan() -> u16 }` (bit = row*3+col), `Display
  { flush(&DisplayBuffer) -> Result<(), ()> }`, `Led { set(bool) }`,
  `Fingerprint { poll(now_ms) -> FingerprintEvent }`; plus `RandomSource
  { fill_random(&mut [u8]) }` (wrap your chip `Entropy` in a newtype; orphan
  rules forbid implementing it for the chip struct in the board crate).
* `Board` trait: `type Storage`, `type Platform`, `info() -> &'static
  BoardInfo`, `into_router() -> (Storage, Platform)`. `BOARD_INFO` advertises
  `ChipInfo { name, hardware_rng, flash_bytes }`, `Transports { usb_hid, ble }`,
  `PeripheralsInfo { display: DisplayKind, keypad, buttons, led, fingerprint,
  console }` and `StorageInfo { kind, capacity }`.
* `fill_random`: seed a `librekey_core::crypto::Drbg` from every entropy
  source you have (hardware TRNG if present; otherwise UID, ADC noise,
  jitter — see `chips/ch32v203/src/hw.rs::Entropy`). Reseed periodically if
  you can.
* Main loop contract: call `platform.set_time(now_ms)` before `Router::tick`
  / `Router::on_report` (keypad debounce, 1.5 s confirm long-press and toast
  expiry use the platform clock), and `platform.present(now_ms, wink)` once
  per iteration to drive the LED pattern and flush changed display pages.

## 3. USB HID transport

* HID report descriptor: FIDO usage page `0xF1D0`, usage `0x01`, 64-byte
  input and output reports (descriptor in `chips/ch32v203/src/hw.rs::usb`).
* Endpoints: one interrupt IN and one interrupt OUT, 64-byte max packet,
  interval 1–10 ms.
* Feed each received 64-byte report to `router.on_report(TransportId::Usb, &report, now_ms)`
  and immediately drain responses:

```rust
while router.next_packet(TransportId::Usb, &mut out) {
    hid_writer.write(&out).await; // 64-byte report
}
```

`Router::new(storage, platform)` allocates only the CTAPHID links advertised by
`platform.transport_mask()` (USB-only boards skip the BLE link buffers).

If your USB stack's read future is not cancel-safe, read in a dedicated task
and pass packets through a small channel (as the CH32V203 firmware does with
`embassy-sync`).

## 4. Main loop

```rust
loop {
    select(recv_packet(), ticker_5ms.next()).await;
    match packet {
        Some(p) => router.on_report(TransportId::Usb, &p, now_ms()),
        None => router.tick(now_ms()),
    }
    drain_tx().await;
}
```

* `Router::tick()` polls user presence, sends `KEEPALIVE(UP_NEEDED)` every 100 ms
  and times out after 30 s. Use a millisecond timestamp from boot.
* LED feedback: `router.engine().activity(now_ms)` returns `Idle`,
  `WaitingForUser` or `Wink`; `router.engine().is_waiting_for_user()` is also
  available.

## 5. Firmware size and linker layout

Keep the credential store out of the linker's code region. The CH32V203 and
RP2040 `build.rs` files render `memory.x` with the code region shortened by
20 KiB default (`RP2040` also reserves the 256-byte `BOOT2` region and links
`link-rp.x`); STM32F411 reserves flash sectors 5/6/7 (384 KiB) and links a
128 KiB `FLASH` region (sectors 0..4). For a new chip:

1. Set `FLASH_BYTES` for the variant (feature-gated).
2. Reserve the store sectors in the linker script (and remember any boot
   header / second-stage loader regions).
3. Verify the image fits: the current feature set is ~87–93 KiB of code with
   `opt-level = "z"`, LTO, `panic = "abort"` on both RISC-V and ARM.
4. Add the Rust target (`rustup target add thumbv7em-none-eabihf` for
   Cortex-M4F, `thumbv6m-none-eabi` for Cortex-M0+) and respect the crate's
   `#[cfg(target_arch = "arm")]` / `target_os = "none"` gating so host tests
   still build the board crates as metadata stubs.

## 6. Checklist for a new chip

- [ ] `cargo test -p librekey-core --features memory-storage` passes (host).
- [ ] Store logic unit tests pass against your fake flash.
- [ ] A `boards/<name>` crate implements `Board` + peripheral drivers and its
      `BOARD_INFO` test passes (`cargo test --workspace --offline --exclude
      librekey-fw-esp32`).
- [ ] Firmware builds for the new target and fits the linker region.
- [ ] getInfo / makeCredential / getAssertion work over real USB.
- [ ] State survives power cycles; reset wipes it.
- [ ] Button edge detection and LED feedback behave as expected.
- [ ] Document pins, clocking, flash layout and limitations in `docs/<chip>.md`.