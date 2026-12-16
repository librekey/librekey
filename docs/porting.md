# Porting LibreKey to another chip

The protocol core (`librekey-core`) is `no_std`, allocation-free and has no
chip dependencies. A new RISC-V (or any other) MCU port needs four things:

1. a `Storage` implementation (power-loss safe snapshot storage),
2. a `Platform` implementation (random bytes + non-blocking user presence),
3. a USB HID transport feeding 64-byte CTAPHID reports to
   `Authenticator::handle_packet()` and sending `next_packet()` reports,
4. a tiny main loop that calls `tick()` periodically.

## 1. Storage

Implement `librekey_core::storage::Storage`:

```rust
trait Storage {
    fn capacity(&self) -> usize;            // >= 4096 (MAX_STATE_LEN)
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
  at most 4096 bytes.

Reuse on NOR flashes: depend on `crates/librekey-store`
(`FlashStore<F: PageFlash>`, already used by CH32V203 with 256-byte pages and
ESP32-C3 with 4 KiB sector erase) and implement `PageFlash` for the new flash
driver:

```rust
trait PageFlash {
    fn read(&mut self, offset: usize, out: &mut [u8]);
    fn program(&mut self, offset: usize, data: &[u8; 256]) -> Result<(), StorageError>;
    fn erase(&mut self, offset: usize) -> Result<(), StorageError>;
}
```

Constants to adapt: `BANK_PAGES` (16), `STORE_BYTES` (8 KiB), `FLASH_BYTES`
(chip flash size), `is_erased()` (erased word pattern: `0xFFFFFFFF`,
`0xE339E339` for CH32V203), and the store offset inside flash. The store
logic is host-testable with a fake flash; port its unit tests too.

`BANK_PAGES * 240` is the snapshot capacity and must be ≥ `MAX_STATE_LEN`
(3328); one bank must be aligned to the flash erase unit (4 KiB on ESP32-C3,
so keep `BANK_PAGES` a multiple of 16). Two banks are required for atomic bank
switching.

## 2. Board crate and Platform

`librekey-core` now talks to hardware through `Platform`
(`fill_random`, `set_prompt`, `poll_user`). Do **not** implement the prompt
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
* Feed each received 64-byte report to `auth.handle_packet(&report, now_ms)`
  and immediately drain responses:

```rust
while auth.next_packet(&mut out) {
    hid_writer.write(&out).await; // 64-byte report
}
```

If your USB stack's read future is not cancel-safe, read in a dedicated task
and pass packets through a small channel (as the CH32V203 firmware does with
`embassy-sync`).

## 4. Main loop

```rust
loop {
    select(recv_packet(), ticker_5ms.next()).await;
    match packet { Some(p) => auth.handle_packet(&p, now_ms()), None => auth.tick(now_ms()) }
    drain_tx().await;
}
```

* `tick()` polls user presence, sends `KEEPALIVE(UP_NEEDED)` every 100 ms
  and times out after 30 s. Use a millisecond timestamp from boot.
* LED feedback: `auth.activity(now_ms)` returns `Idle`, `WaitingForUser` or
  `Wink`; `auth.is_waiting_for_user()` is also available.

## 5. Firmware size and linker layout

Keep the credential store out of the linker's code region. The CH32V203
firmware renders `memory.x` in `build.rs` with the code region shortened by
8 KiB; `chips/ch32v203` computes `STORE_OFFSET = FLASH_BYTES - STORE_BYTES`.
For a new chip:

1. Set `FLASH_BYTES` for the variant (feature-gated).
2. Reserve the last `STORE_BYTES` of flash in the linker script.
3. Verify the image fits: the current feature set is ~93 KiB of code with
   `opt-level = "z"`, LTO, `panic = "abort"`.

## 6. Checklist for a new chip

- [ ] `cargo test -p librekey-core --features memory-storage` passes (host).
- [ ] Store logic unit tests pass against your fake flash.
- [ ] A `boards/<name>` crate implements `Board` + peripheral drivers and its
      `BOARD_INFO` test passes (`cargo test --workspace --offline --exclude
      librekey-fw-esp32c3`).
- [ ] Firmware builds for the new target and fits the linker region.
- [ ] getInfo / makeCredential / getAssertion work over real USB.
- [ ] State survives power cycles; reset wipes it.
- [ ] Button edge detection and LED feedback behave as expected.
- [ ] Document pins, clocking, flash layout and limitations in `docs/<chip>.md`.