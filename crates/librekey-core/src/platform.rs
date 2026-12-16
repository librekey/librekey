//! Platform seam: everything a chip port must provide to the protocol core.

/// Result of polling the user-presence sensor (button / touch pad).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Nothing happened yet.
    Idle,
    /// The user confirmed the operation (button pressed).
    Present,
    /// The user explicitly declined (long press / cancel button).
    Canceled,
}

/// Hardware services required by [`crate::Authenticator`].
///
/// Deliberately tiny: a random source and user presence. Storage is a separate
/// trait ([`crate::storage::Storage`]) because flash is chip specific.
pub trait Platform {
    /// Fill `out` with cryptographically strong random bytes.
    ///
    /// Called for credential IDs, ECDSA private keys, PIN tokens and the
    /// clientPIN key agreement key.
    fn fill_random(&mut self, out: &mut [u8]);

    /// Poll user presence. Must not block: the authenticator calls this from
    /// its `tick()` while it is also emitting CTAPHID keepalives.
    fn user_presence(&mut self) -> Presence;
}