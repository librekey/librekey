# Improvement plan and progress log

Work that follows the quality review of 2026-12-18. This file is the task
list, the acceptance contract and the record of what has actually been
verified. It describes the state of the tree, not of any release.

Baseline: commit `d926aea` (59 commits, all dated 2026-12-17), toolchain
`stable 1.100.1`, host macOS aarch64.

## Rules

* **Status values:** `[ ]` todo, `[~]` in progress, `[x]` accepted, `[!]`
  blocked or deferred. An item becomes `[x]` only after the reviewer, not the
  implementer, has checked its acceptance criteria against a build made from a
  clean export of the working tree.
* **Every accepted code item** leaves the tree with `cargo fmt --all --check`,
  host clippy (`-D warnings`) and the host test suite green, and brings its own
  tests.
* **File ownership** keeps parallel work from colliding:

  | Stream | Owns |
  | --- | --- |
  | A, protocol core | `crates/**`; for the size item A12 also `firmware/ch32v203/**` and `boards/ch32v203-ref/**` |
  | B, docs and ports | `README.md`, `docs/*` (except this file), `LICENSE*`, `rust-toolchain.toml`, `.github/`, `scripts/`, `chips/`, `boards/`, `firmware/` (except the A12 paths above) |

  Neither stream edits `vendor/`.

* **Trustworthy builds.** The review found `target/` holding stale artifacts:
  an incremental build linked pre-commit objects and produced a CH32V203 image
  574 bytes smaller than a real one, and in-place builds failed inside stale
  `build.rs` binaries. `target/` was therefore wiped on 2026-12-18. Size
  budgets and "it builds" claims are only accepted from a clean export with a
  fresh `CARGO_TARGET_DIR`.

## Baseline (2026-12-18, measured before any change)

| Check | Result |
| --- | --- |
| `cargo fmt --all --check` | clean |
| Host clippy, `-D warnings` | clean |
| KDL board profiles | 17 OK |
| Host tests | 252 passed |
| Clean build, 15 firmware variants | 14 link; CH32V203 fails with `.data` overflowing FLASH by 8 bytes (image 123,394 B, budget 123,392 B) |
| Firmware clippy, `-D warnings`, 10 cross targets | 2 pass, 8 fail |
| CI | never executed: the repository has no remote |
| Real WebAuthn client | never tested; only ESP32-C3 was flashed, boot log only |

## Items

Priority: **P0** blocks a trustworthy build, **P1** interoperability or
security, **P2** robustness, **P3** hygiene.

### Stream A: protocol core

| ID | Pr | Item | Acceptance criteria | Status |
| --- | --- | --- | --- | --- |
| A1 | P1 | clientPIN `getPinToken` (0x05) and `getPinUvAuthTokenUsingPinWithPermissions` (0x09) require a `pinUvAuthParam`; CTAP 2.1 puts none on these requests. Make it optional and verify it only when present. | Both subcommands succeed with and without the parameter. A present but wrong parameter returns `PIN_AUTH_INVALID` (0x33) and consumes no retry. | [x] |
| A2 | P1 | `getInfo` does not advertise `pinUvAuthToken`, so platforms fall back to 0x05 tokens that cannot authorize largeBlobs or authenticatorConfig. Advertise it in clientPIN mode. | `getInfo` options contain `pinUvAuthToken: true` in clientPIN mode and not in internal-PIN mode. A largeBlobs write is accepted with a 0x09 token carrying `lbw`. | [x] |
| A3 | P1 | `authenticatorReset` has no power-up window. CTAP 2.1 section 6.6 requires display-less authenticators to answer `NOT_ALLOWED` (0x30) once 10 s have passed since power-up. | New `Platform::has_display()` (default `false`; true for the keypad/OLED platform). Display-less: reset at 9.9 s starts the touch prompt, at 10.1 s returns 0x30 with no prompt. With a display: allowed at any time. Local factory reset unchanged. | [x] |
| A4 | P1 | `CTAP2_ERR_PIN_AUTH_BLOCKED` (0x34) is never returned. CTAP 2.1 requires it after 3 consecutive PIN mismatches, until power cycle, so host malware cannot exhaust the retries without the user. | Third consecutive wrong `pinHashEnc` (across changePIN, 0x05 and 0x09) returns 0x34. Further PIN proofs return 0x34 without decrementing retries. A new `Authenticator` over the same storage starts with the streak cleared and the retries preserved. One correct PIN clears the streak. | [x] |
| A5 | P1 | A CTAPHID CANCEL on the broadcast CID is answered with `INVALID_CHANNEL`, and never cancels anything. The spec forbids replying to CANCEL; several platforms send it on the broadcast CID. | CANCEL is never answered on the HID transport. On the request's own CID it cancels that request; on the broadcast CID it cancels the pending request of the same transport; on any other unknown CID it is ignored. The cancelled request answers `KEEPALIVE_CANCEL` (0x2D). BLE and NFC behaviour unchanged. | [x] |
| A6 | P2 | CTAPHID INIT capability byte is `0x04`: it hides WINK support and does not set `NMSG` although MSG is rejected. | Capability byte is `0x0D` (`WINK \| CBOR \| NMSG`). | [x] |
| A7 | P2 | clientPIN 0x09 rejects undefined permission bits; the spec says to ignore them. | `permissions = 0x41` is accepted as `mc`. `cm` (0x04) still returns `UNAUTHORIZED_PERMISSION` (0x40). | [x] |
| A8 | P2 | A non-boolean extension value (`"hmac-secret": 1`) is left unread and desynchronizes the extension map. | Every extension value is consumed. A simple non-boolean returns `CBOR_UNEXPECTED_TYPE` (0x11); a non-simple value makes the extension absent. Later extensions are still honoured. | [x] |
| A9 | P1 | The crypto layer has one external test vector (HKDF RFC 5869 case 1). | Tests with published vectors for SHA-256, HMAC-SHA-256 (RFC 4231), AES-256-CBC (SP 800-38A F.2.5, F.2.6), HKDF (RFC 5869 A.1 to A.3) and ECDSA P-256/SHA-256 (RFC 6979 A.2.5), plus an ECDH and CTAP protocol-2 KDF value computed with OpenSSL or Python, with the command recorded in a comment. | [x] |
| A10 | P1 | CTAP2 integration tests only run on in-memory storage; the core and the real flash store are never exercised together. | An integration test in `librekey-host` runs makeCredential, getAssertion and PIN flows on `FlashStore` over a NOR-semantics fake, including a reboot. | [x] |
| A11 | P2 | When both snapshot banks are invalid, the store reports "empty" and the device silently boots with no PIN and a new device key. | Non-blank snapshot banks with no complete record and at least one CRC-failing page put the engine into `is_state_corrupt()`: `getInfo` works, other CTAP2 commands return `PROCESSING`, reset recovers. An interrupted first commit (valid CRCs, incomplete record) still counts as a fresh device. | [x] |
| A12 | P0 | The CH32V203 firmware overflows its code region by 2 bytes. | A clean build links all 15 variants and `scripts/check_ch32_size.py` passes with a stated margin for CH32V203, CH32V208 and both CH32V307 builds. | [x] Margin on CH32V203 is 80 bytes |

### Stream B: documentation, tooling, ports

| ID | Pr | Item | Acceptance criteria | Status |
| --- | --- | --- | --- | --- |
| B1 | P3 | No licence text although the manifest declares `MIT OR Apache-2.0`. | `LICENSE-MIT` and `LICENSE-APACHE-2.0` at the repository root; Apache text byte-identical to apache.org; README links both. | [x] MIT copyright line confirmed by the owner on 2026-12-18 |
| B2 | P3 | No toolchain pin; CI installs whatever `stable` is. | `rust-toolchain.toml` pins 1.100.1 with rustfmt and clippy; CI installs the same version; `cargo +esp` still works. | [!] CI installs 1.100.1 and `cargo +esp` works; the local pin file is deferred as D11 |
| B3 | P3 | CI lacks a `permissions` block, firmware clippy and any dependency audit. | Workflow sets `permissions: contents: read`, runs clippy for the firmware crates on every target and a RustSec audit. Audit result recorded here. | [!] `permissions` and the clippy step are done and verified; the audit step waits on the decision in D10 |
| B4 | P3 | 8 of 10 cross targets fail clippy `-D warnings`. | Firmware, chip and board crates pass clippy `-D warnings` on all 10 targets without editing `vendor/`. | [x] |
| B5 | P3 | README and several docs contradict the code (snapshot version, LOCK/MSG, firmware count, image size, licence placement, missing RP2350, broken links, CH32V208 missing from the no-TRNG list, jitter described as entropy). | Each listed statement matches the code; behaviour changes from stream A are documented; no hardware claim is added that was not measured. | [x] |
| B6 | P3 | `scripts/package.sh` aborts under macOS `/bin/bash` 3.2 with its documented minimal arguments (empty array with `set -u`). | `bash -n` passes and the empty-array expansions are guarded. | [x] |
| B7 | P2 | Stale comments claim per-call reseeding and a TRNG on STM32F411. | Comments match the code. | [x] |
| B8 | P2 | CH32V307 silently falls back to a UID-seeded DRBG when the TRNG keeps failing. | A persistent TRNG fault halts the device instead of producing predictable keys. Comment states the behaviour. | [x] |
| B9 | P3 | CH32V203 and STM32F411 share USB PID `0x0002`. | Every product has a distinct PID on VID `0x1209`; docs list the same values. | [x] |

### Deferred

These need hardware, a larger design decision, or both. They are not
scheduled in this round.

| Ref | Item | Why deferred | Status |
| --- | --- | --- | --- |
| D1 | Entropy: the "timing jitter" on CH32V208, STM32F411 and RP2040 reads deterministic code and yields no boot-to-boot entropy; the DRBG seed is then the public UID. No runtime reseed. | A real source (RP2040 ROSC, an independent oscillator, an external TRNG) must be measured on hardware before it is trusted. Until then these boards must not hold high-value accounts. | [!] |
| D2 | PN532 UART receive path polls one byte per 5 ms with no interrupt or DMA. | Needs the board to size a ring buffer and validate the HSU timing. | [!] |
| D3 | BLE: no pairing or idle timeout, one connection slot, stack errors stop advertising silently, `policy.rs` is not on the enforcement path and its IO capability disagrees with the stack. | Needs a decision on Just Works versus Passkey Entry and validation on the ESP32-C3. | [!] |
| D4 | USB clock comes from an untrimmed RC oscillator on STM32F411 and the CH32 parts. | Datasheet-level risk that only a real host can confirm; STM32F411 should use its crystal. | [!] |
| D5 | No watchdog; any panic halts the device until re-plug. | Per-HAL work, to be done together with bring-up. | [!] |
| D6 | Hot log has no sequence number; an interrupted erase after a fold can discard later retry decrements. An interrupted reset can roll back to the older snapshot. | Storage format change; schedule with D1 once devices exist in the field. | [!] |
| D7 | Secret hygiene: several ECDH, AES and PIN buffers are not zeroized on every path. | Small, mechanical, best done with a audit of each path. | [!] |
| D8 | About 150 K lines of vendored embassy crates carry in-tree patches; geometry constants are duplicated about 32 times; board crates are 67 to 81 % copies of each other. | Structural cleanup after the protocol work. | [!] |
| D9 | CI has never run because there is no remote. | Needs the owner to create the remote and push. | [!] |
| D10 | `cargo audit` on 2026-12-18: RUSTSEC-2026-0387 in `crypto-bigint` 0.5.5, "multiple timing variability issues in operations intended to be constant-time", fixed in 0.7.6. It reaches this project through `p256` 0.13 / `ecdsa` 0.16, the library under every signature and ECDH exchange. Seven further advisories are "unmaintained" warnings on transitive crates. | The fix is the newer RustCrypto line. `p256` 0.13 was pinned because 0.14 did not build for bare-metal `riscv32imc` without an allocator, so the move needs a build check on every target and a new CH32V203 size measurement. Until then no audit step can be green: the owner decides between an explicit, documented `--ignore` and leaving the audit out of CI. | [!] |
| D11 | Local toolchain pin. CI now installs 1.100.1 explicitly, but the repository has no `rust-toolchain.toml`. | Tried and reverted: a `channel = "1.100.1"` file makes rustup install a second 1.100.1 (1.3 GiB) next to `stable`, without the cross targets, and every cross build fails until `rustup target add` is run for that toolchain. That is a change to each developer's machine, so it needs the owner's go-ahead. | [!] |
| D12 | A `largeBlobKey` extension input whose value is not `true` should answer `INVALID_OPTION` (0x2C); the code treats it as "not requested". Found while implementing A8; it predates this round. | Small follow-up with a one-line test; not a security issue. | [!] |
| D13 | The CH32V203 image has 80 bytes of headroom. | Any further core or UI growth will overflow it again. The remaining savings are user-visible (UI strings, i18n tables) or change the credential-store geometry, so they are the owner's choice. CI now enforces the budget on every run once a remote exists (D9). | [!] |

## Notes for external consumers

`librekey-core` is also used by the sibling project `librepass`. Items A1 to
A5 change behaviour that a host or simulator may notice:

* A reset is refused with `CTAP2_ERR_NOT_ALLOWED` after 10 s unless the
  platform implements `Platform::has_display()` and returns `true`.
* Three consecutive wrong PINs lock PIN proofs until the `Authenticator` is
  recreated.
* CTAPHID CANCEL on the broadcast CID now cancels the pending request.

## Progress log

### 2026-12-18: review and reset

* Quality review completed (findings summarised by the items above).
* `target/` contained stale artifacts; `cargo clean` removed 57,861 files
  (6.4 GiB). A targeted clean of one crate had been tried first and was not
  enough: the next build hit a second stale object.
* Baseline rebuilt in place before any source change.
* Streams A and B started in parallel with the ownership table above.
* Stream B returned. Diff review by the acceptor, before the clean-run
  verification:
  * Licence texts present; `LICENSE-APACHE-2.0` is byte-identical to
    apache.org (11,358 bytes, SHA-256 `cfc7749b96f63bd3...`). The MIT
    copyright line is `Copyright (c) 2026 Liangdi` (the repository's git user
    name) and still needed the owner's confirmation (given later that day;
    see the commit entry).
  * CI: `permissions: contents: read`, toolchain 1.100.1 in both jobs, a
    clippy step per firmware matrix entry. No audit step: see D10.
  * `cargo audit` 0.23.0 against today's advisory database, 405 dependencies:
    1 vulnerability (D10) and 7 unmaintained warnings (`bare-metal`,
    `bitmaps`, `paste`, `proc-macro-error`, `proc-macro-error2`,
    `unsafe-libyaml`), all transitive.
  * CH32V307: the UID-seeded fallback DRBG is gone; 32 failed TRNG reads now
    panic, and `panic_halt` stops the device. Not exercised on hardware.
  * Firmware clippy with `-D warnings` passes on 15 of 16 targets. The
    remaining one, CH32V203, has two lints in files that belong to stream A
    (`boards/ch32v203-ref/src/lib.rs:71`, `firmware/ch32v203/src/main.rs:58`).
  * README and docs: every changed number was recomputed from the source
    (snapshot 2,288 B and 3,314 B, 20 KiB store on RP2040 and RP2350). The
    texts for A1 to A5 are marked "in progress" until stream A is accepted.
  * `rust-toolchain.toml` was added and removed again by stream B after it
    broke cross builds on this machine; recorded as D11.
* Stream A told about the two CH32V203 lints and the transient toolchain
  breakage.

### 2026-12-18: acceptance of round 1

Method: a copy of the working tree without `target/`, `.git` and `dist`,
built with a fresh `CARGO_TARGET_DIR` on rustc 1.100.1, after both streams
had stopped. The checks were run by the acceptor, not by the implementers.

| Check | Result |
| --- | --- |
| `cargo fmt --all -- --check` | clean |
| Host clippy, `-D warnings`, all targets | clean |
| KDL board profiles | 17 OK |
| Host tests | 269 passed, 0 failed (252 at baseline) |
| Firmware release builds | 15 of 15 link |
| Size budgets | CH32V203 123,312 / 123,392 B (+80); CH32V208 112,992 (+10,400); CH32V307 115,178 (+126,486); CH32V307 + PN532 122,360 (+119,304) |
| Firmware clippy, `-D warnings` | 10 cross targets plus ESP32-S3 on the `esp` toolchain, all pass |

What the acceptor checked beyond the commands:

* **Core changes (A1 to A8)** read line by line against the design above. One
  addition by the implementer is kept: a host CANCEL never cancels the
  board's own menu work. The new tests assert concrete status codes and
  state, not just success.
* **Vectors (A9):** all 32 embedded values were recomputed independently with
  the Python standard library, a pure-Python P-256 implementation and the
  system OpenSSL; the RFC 6979 constants were also looked up in the RFC text.
* **Store (A10, A11):** the integration test runs PIN, makeCredential,
  getAssertion, reboot and reset on the real `FlashStore`. A device whose two
  snapshot banks are damaged boots locked, writes nothing, and recovers by
  reset. An interrupted first commit with intact CRCs still boots empty.
* **Corrections made during acceptance:** this file gave wrong status codes
  for A1 and A7 (`PIN_AUTH_INVALID` is 0x33, `UNAUTHORIZED_PERMISSION` is
  0x40); a doc comment in `boards/ch32v203-ref/src/lib.rs` that had slipped
  onto a type alias was moved back to its struct; the re-run after that edit
  gave the same results.
* **CH32V203 margin:** 80 bytes. The implementer tried two more
  behaviour-neutral savings and reverted both; see D13.

Not verified by this round: anything on hardware, any real WebAuthn client,
the build of the sibling `librepass` project, and the CH32V307 TRNG fault
path. No commit had been made at this point; see the next entry.

### 2026-12-18: commit

The owner confirmed the MIT copyright line and asked for the work to be
committed, leaving the other decisions below open for now. The tree was
split by path so that the protocol changes can be read and reverted on
their own:

1. `824a2ef`, protocol core: stream A plus the CH32V203 size fix.
2. The commit after it: ports, CI, licences and documentation (stream B).

The first commit is a state `git bisect` can stop on. It was accepted on
its own before it was created, from `git archive` of `d926aea` plus those
paths, in a clean copy with a fresh target dir: fmt, host clippy, board
profiles and 269 host tests as above; 15 of 15 firmware variants link;
CH32V203 123,312 / 123,392 B and CH32V208 112,992 B unchanged; CH32V307
116,114 B and CH32V307 + PN532 123,288 B, both about 930 B larger than
after B8 removed the fallback DRBG. Firmware clippy fails on 7 of the 10
cross targets at this commit, as expected: the lint fixes and the CI step
that needs them are in the second commit. The second commit adds the files
accepted above plus documentation only.

### Decisions for the owner

1. The MIT copyright line reads `Copyright (c) 2026 Liangdi`. Confirmed on
   2026-12-18.
2. CI audit step: add `cargo audit` with an explicit, documented ignore for
   RUSTSEC-2026-0387 until D10 is done, or leave the audit out (current
   state). Open; left as it is on 2026-12-18.
3. Local `rust-toolchain.toml` (D11): yes or no. Open, left for now.
4. Create a remote and push, so that CI runs for the first time (D9). Open,
   left for now; the repository still has no remote.
5. Commit the working tree. Done on 2026-12-18; see the entry above.
