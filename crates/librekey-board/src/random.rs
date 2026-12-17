//! Randomness source supplied by the chip / board.

/// Cryptographically strong random byte source.
///
/// Implemented by the chip crate's entropy service (hardware RNG or a seeded
/// SHA-256 DRBG) and consumed by the board platforms to satisfy
/// [`librekey_core::platform::Platform::fill_random`].
pub trait RandomSource {
    /// Fill `out` with random bytes.
    fn fill_random(&mut self, out: &mut [u8]);
}

/// Mix timer-sampling jitter into `out` as boot-time entropy for boards
/// whose MCU has no hardware TRNG. `tick` reads the free-running timer; the
/// busy work between samples shifts the sampling point so consecutive reads
/// differ. The output is combined with a factory UID/flash ID by the chip's
/// `Entropy` to seed its SHA-256 DRBG.
#[inline(never)]
pub fn gather_timing_jitter(out: &mut [u8], seed: u64, mut tick: impl FnMut() -> u64) {
    let mut acc = seed;
    for (i, slot) in out.iter_mut().enumerate() {
        let mut mix: u64 = 0;
        for k in 0..8u64 {
            let t = tick();
            // Vary the amount of work so the timer sampling point drifts.
            let mut z = k.wrapping_mul(31).wrapping_add(i as u64 * 17 + 3);
            let iters = (i as u64 * 7 + k * 3 + 1) % 61;
            for _ in 0..iters {
                z = z.wrapping_mul(6364136223846793005).wrapping_add(t);
                core::hint::black_box(z);
            }
            mix ^= t.rotate_left((k * 7) as u32 % 64) ^ z;
        }
        acc = acc.wrapping_mul(6364136223846793005).wrapping_add(mix);
        *slot = (acc >> 32) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::gather_timing_jitter;

    #[test]
    fn jitter_depends_on_seed_and_ticks() {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        let mut n = 0u64;
        gather_timing_jitter(&mut a, 0x1234, || {
            n = n.wrapping_add(7);
            n
        });
        n = 0;
        gather_timing_jitter(&mut b, 0x1234, || {
            n = n.wrapping_add(7);
            n
        });
        assert_eq!(a, b);
        assert!(a.iter().any(|&v| v != 0));
        let mut c = [0u8; 32];
        n = 0;
        gather_timing_jitter(&mut c, 0x4321, || {
            n = n.wrapping_add(7);
            n
        });
        assert_ne!(a, c);
    }
}
