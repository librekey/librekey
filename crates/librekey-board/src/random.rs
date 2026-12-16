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
