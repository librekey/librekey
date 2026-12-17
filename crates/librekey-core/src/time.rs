//! Division-free (for 64-bit) tick/millisecond helpers.
//!
//! On RV32 at `opt-level = "z"` a `u64 / 1000` lowers to a call to the ~1 KiB
//! `__udivdi3` helper from `compiler_builtins`. Splitting the dividend into
//! 32-bit halves keeps the exact quotient/remainder using RV32M's hardware
//! `divu`, recovering roughly 1 KiB of flash on the CH32V203 build.

/// Exact `(n / d, n % d)` for `1 <= d <= 0xffff` using only 32-bit division.
#[inline(never)]
pub fn div_mod_u64_u32(n: u64, d: u32) -> (u64, u32) {
    debug_assert!((1..=0xffff).contains(&d));
    let hi = (n >> 32) as u32;
    let lo = n as u32;
    let q_hi = (hi / d) as u64;
    let r_hi = hi % d;
    let a = (r_hi << 16) | (lo >> 16);
    let q_a = a / d;
    let r_a = a % d;
    let b = (r_a << 16) | (lo & 0xffff);
    let q_b = b / d;
    let rem = b % d;
    ((q_hi << 32) | ((q_a as u64) << 16) | q_b as u64, rem)
}

/// Convert `ticks` to milliseconds with `ticks_per_ms` ticks per millisecond.
///
/// `ticks_per_ms` must be in `1..=0xffff` (1000 for the 1 MHz embassy-time
/// timebase used by every LibreKey firmware). The quotient is identical to
/// `ticks / ticks_per_ms` for the full `u64` range.
#[inline]
pub fn ticks_to_ms(ticks: u64, ticks_per_ms: u32) -> u64 {
    div_mod_u64_u32(ticks, ticks_per_ms).0
}

/// Convert `ticks` at an arbitrary embassy-time `tick_hz` into milliseconds.
///
/// When `tick_hz` is a multiple of 1000 with at most 65 ticks/ms (the 1 MHz
/// timebase used by every LibreKey firmware except the nRF52 RTC1 at
/// 32 768 Hz), this forwards to [`ticks_to_ms`] and emits no 64-bit runtime
/// division. The fallback branch is constant-folded away by LLVM when
/// `tick_hz` is a compile-time constant.
#[inline]
pub fn ticks_to_ms_hz(ticks: u64, tick_hz: u64) -> u64 {
    debug_assert!(tick_hz > 0);
    let ticks_per_ms = tick_hz / 1_000;
    if tick_hz.is_multiple_of(1_000) && ticks_per_ms <= 0xffff {
        ticks_to_ms(ticks, ticks_per_ms as u32)
    } else {
        // Avoid overflow for high tick rates: whole seconds + fraction.
        (ticks / tick_hz) * 1_000 + ((ticks % tick_hz) * 1_000) / tick_hz
    }
}

/// True while `(now_ms / period_ms)` is even (blink "off" half-cycle).
#[inline]
pub fn blink_even(now_ms: u64, period_ms: u32) -> bool {
    div_mod_u64_u32(now_ms, period_ms).0 & 1 == 0
}

#[cfg(test)]
mod tests {
    use super::{blink_even, div_mod_u64_u32, ticks_to_ms, ticks_to_ms_hz};

    #[test]
    fn ticks_to_ms_hz_matches_definition() {
        for &hz in &[1_000u64, 16_000, 1_000_000, 32_768, 32_000_000] {
            for &t in &[
                0u64,
                1,
                999,
                1_000,
                u32::MAX as u64,
                (u32::MAX as u64) << 32,
                0x1234_5678_9abc_def0,
            ] {
                let got = ticks_to_ms_hz(t, hz);
                let want = (t / hz) * 1_000 + ((t % hz) * 1_000) / hz;
                assert_eq!(got, want, "hz={hz} ticks={t:#x}");
            }
        }
        // Common multiples-of-1000 timebase equals ticks / ticks_per_ms.
        for &t in &[0u64, 1, 999, 1_000, 1_001, u64::MAX] {
            assert_eq!(ticks_to_ms_hz(t, 1_000_000), t / 1_000);
            assert_eq!(ticks_to_ms_hz(t, 16_000), t / 16);
        }
    }

    #[test]
    fn ticks_to_ms_matches_u64_division() {
        for &t in &[
            0u64,
            999,
            1000,
            1001,
            123_456_789,
            u32::MAX as u64,
            (u32::MAX as u64) << 32,
            0x1234_5678_9abc_def0,
            u64::MAX,
        ] {
            assert_eq!(ticks_to_ms(t, 1000), t / 1000, "ticks={t:#x}");
        }
        for &rate in &[1u32, 16, 80, 120, 400, 1000, 0xffff] {
            for &t in &[0u64, 1, 999, u32::MAX as u64, u64::MAX] {
                let (q, r) = div_mod_u64_u32(t, rate);
                assert_eq!(q, t / rate as u64, "rate={rate} ticks={t:#x}");
                assert_eq!(r, (t % rate as u64) as u32, "rate={rate} ticks={t:#x}");
                assert_eq!(
                    blink_even(t, rate),
                    (t / rate as u64).is_multiple_of(2),
                    "rate={rate} ticks={t:#x}"
                );
            }
        }
    }
}
