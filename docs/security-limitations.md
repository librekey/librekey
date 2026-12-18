# Security limitations and hardening roadmap

This document records the security properties LibreKey does **not** yet provide,
so that firmware, board and documentation work stays honest about the current
trust model. Items marked "Done" are already implemented in code.

## 1. Flash state snapshot: integrity, rollback and confidentiality

**Current state**

* The snapshot (`state.rs`, header `LKS` + format version byte, currently v7;
  legacy v6/v5 snapshots and the dedicated large-blob region are accepted and
  migrated on the next commit) is stored in plaintext. Resident
  credential private keys, the device key (which wraps non-discoverable
  credential IDs), the PIN hash (`SHA-256(pin)[..16]`) and all metadata are
  directly readable from flash. Non-discoverable credentials are not in the
  snapshot, but their credential IDs are only confidential as long as the
  device key is protected by flash read-out protection.
* The store layer (`librekey-store`) protects each 256-byte page with a
  **CRC-32 only**. This detects accidental corruption and torn writes, not
  intentional modification: anyone able to write flash can forge a snapshot.
* There is no anti-rollback counter. Replaying an older snapshot (copied from
  the other bank or from a backup) can restore consumed PIN retries, resurrect
  deleted credentials or undo `authenticatorReset`.
* **Done**: a failed durable PIN-retry decrement fails closed (`pin_retries`
  is forced to 0 in RAM, command returns `PROCESSING`) instead of letting a
  reboot restore the old retry budget; pending registrations and assertion sets
  wipe their key material on every drop path (`Drop` impls).
* **Done**: `State::load` failures no longer silently fall back to a fresh
  state. `Authenticator::new` sets `state_corrupt`, only `getInfo` and
  `authenticatorReset` (plus the local factory reset) are accepted, and all
  other CTAP2 commands return `PROCESSING` until an explicit reset wipes the
  state. The hot metadata record has its own per-page CRC32 and is ignored
  when its snapshot epoch does not match.

**Why not fixed in software alone**

A MAC key or rollback counter stored in the same unprotected flash gives no
security: an attacker who can read/write flash can also read the key and
rewrite the counter. Meaningful protection needs one of:

1. Chip-level flash read-out protection (RDP / flash encryption / secure boot)
   enabled in the production provisioning flow; and
2. a device-bound secret or monotonic counter outside the snapshot area
   (OTP fuse, secure element, or a dedicated flash page with write protection).

**Hardening plan**

* Provision-time: enable read-out protection on all targets (STM32 RDP level 2,
  ESP32 flash encryption + secure boot v2, CH32/RP where available), document
  the trade-off for field updates.
* Reserve a device-secret / rollback region in a separate erase unit; derive a
  snapshot HMAC key from it and include a monotonically increasing generation
  number in the MAC coverage.
* Encrypt the credential table and PIN hash at rest with a key derived from the
  device secret.
* Done: `State::load` failures no longer fall back silently — a corrupt
  snapshot locks the authenticator to `getInfo`/`reset` until explicitly
  cleared (surface the tamper state to the user UI as a follow-up).

## 2. Entropy source on non-ESP32 chips

* CH32V203, CH32V208, STM32F411 and RP2040 have **no hardware TRNG**. Their
  DRBG is seeded once, at boot (`chips/*/hw.rs::Entropy`), from the factory
  UID (public), the flash size and 32 bytes gathered by the board:
  * CH32V203 reference board: ADC noise on the floating pin PA1 interleaved
    with timer samples (`boards/ch32v203-ref/src/lib.rs::gather_boot_jitter`).
    How much entropy the ADC noise contributes has never been measured.
  * CH32V208, STM32F411 and RP2040 (the RP2040 also mixes in the flash's
    unique ID and JEDEC ID, both readable from the outside):
    `librekey_board::gather_timing_jitter`, which reads a timer around
    deterministic arithmetic. Reading the code, nothing in it varies from one
    boot to the next, so the seed is in effect the public UID. This is the
    result of reading the code, not of a measurement on hardware.
  Nothing is mixed in later: `Entropy::reseed` exists in all four chip crates
  but no firmware calls it. The same code path produces credential keys and
  PIN tokens. **Until a real entropy source has been measured on hardware,
  these four boards must not hold high-value accounts.** The CH32V307,
  nRF52840, RP2350 and ESP32 ports use a hardware RNG.
* **Done**: `Drbg` now ratchets its key after every 32-byte block
  (`SHA256(key || block || label)`) for backtracking resistance and wipes its
  state on drop; runtime secrets are zeroized on drop/replace.
* **Plan**: add an external TRNG (or a certified noise source on a dedicated
  ADC channel) for CH32V203-class boards; measure a real source on hardware
  before trusting it; mix fresh entropy continuously (periodic reseed from the
  main loop / interrupt timing, not only at boot); consider storing a random
  seed in OTP at provisioning time.
* **CH32V307**: the port has a hardware TRNG and, since 2026-12-18, no
  software fallback. A TRNG that fails 32 consecutive reads makes `fill` panic
  so the device stops answering instead of producing predictable keys. The
  fault path has not been exercised on hardware.

## 3. Credential storage model and flash wear

* **Done**: non-discoverable credentials are stateless. Private key, RP hash,
  credProtect level and credBlob are AES-256-CBC encrypted and HMAC-SHA256
  authenticated into a 145-byte credential ID (`cred_id.rs`); they no longer
  consume one of the `MAX_CREDENTIALS = 8` slots and registration does not
  rewrite flash once the device key exists. `allowList`/`excludeList`/assertions
  verify and decode wrapped IDs. `getInfo` reports the real free resident slot
  count and `maxCredentialIdLength = 145`.
* Only discoverable (resident) credentials occupy the 8-slot state table and
  store plaintext private keys in flash. `maxCredentialCountInList` /
  `MAX_CREDENTIALS = 8` still caps discoverable credentials; a single assertion
  request returns at most one stateless candidate (the first matching wrapped
  ID in `allowList`).
* **Done**: the global signature counter and PIN retries are decoupled from
  the full snapshot into an append-only hot-record log (12-byte record per
  256-byte page, epoch-tagged). Assertions and failed PIN attempts append one
  hot page instead of rewriting the 3.3 KiB snapshot / erasing a 128 KiB
  sector; only when the log fills (16 pages default, 2 on CH32V203) does the
  core fold it into a full snapshot commit and clear the hot region. Logins
  therefore no longer dominate flash wear, though a full fold still erases one
  bank sector periodically.
* **Plan**: store resident credentials encrypted with a key derived from the
  device secret once read-out protection is enabled.

## 4. Transport and pairing

* **Done**: the GATT write path requires `encrypted && is_bonded_peer()`,
  matching `BleSecurityPolicy::allows_ctaphid()`; pairing completion allocates
  real bond slots; bonds and the local IRK persist in the flash bond log
  (4 KiB sector, 11-slot append log with torn/CRC fallback); advertising uses
  RPA with a 15-minute rotation; `authenticatorReset` triggers
  `policy.on_reset()` to clear bonds and advertising.
* Remaining: headless ESP32 boards cannot list or remove individual bonds
  from a local menu (only reset / `UNBIND` clears them); bond log wear is
  concentrated in one erase sector.
* **Accepted trade-off**: STM32F411 full snapshot commits erase a 128 KiB
  sector synchronously, which stalls CPU flash fetches and therefore USB
  servicing for the erase duration (the command response is drained after the
  commit; the host may see a transient USB stall/disconnect). This follows
  from the F411CE sector layout plus the 89 KiB firmware image; see
  `docs/stm32f411.md`.
* **Accepted trade-off**: ESP32 boards are headless, so SMP uses
  `NoInputNoOutput` / Just Works. The link is encrypted and bonded but not
  MITM-authenticated (no PIN/passkey prompt); an active attacker during
  first-time pairing is not mitigated. Boards with display/keypad can use
  Numeric Comparison / Passkey Entry instead.
* **Plan**: bind `unpair` menu action to the persistent bond store when a UI
  board is added.

## 5. Internal-PIN (keypad/OLED) mode

* In internal-PIN mode `clientPIN` is rejected, so the host cannot obtain a
  `pinUvAuthToken`. `authenticatorConfig` and `largeBlobs` therefore cannot be
  authorized; **Done**: `getInfo` now advertises `authnrCfg=false` and
  `largeBlobs=false` in internal mode instead of claiming support.
* The board-level PIN entry enforces `minPINLength` (**Done**). Local menu PIN
  change reports policy errors through `change_pin_result` (**Done**).

## 6. Fault injection / side channels

* No fault-injection hardening: ECDSA signatures are not verified after
  signing, PIN hash comparison is constant-time but retry writes are not
  redundant, and there is no secure boot.
* **Plan**: verify signatures after signing, guard critical branches with
  redundant checks where the threat model requires it, enable secure boot on
  all targets.

## 7. Attestation identity

* `AAGUID` is a placeholder (`b"librekey passkey"`), identical on every unit;
  `packed` self-attestation has no device-unique certificate. Relying parties
  cannot distinguish units or verify provenance. Documented as not implemented
  in `README.md`.
