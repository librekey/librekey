//! Platform seams: everything a chip port must provide to the protocol core.
//!
//! Two orthogonal concerns are separate traits:
//!
//! * [`Rng`] — cryptographically strong random bytes;
//! * [`PromptSink`] — output side: the core calls
//!   [`PromptSink::set_prompt`] whenever it starts, changes or ends waiting
//!   for the user (`Prompt::None` when nothing is expected) so the board can
//!   render it;
//! * [`UserInput`] — input side: the core polls [`UserInput::poll_user`] from
//!   `tick()` while the board translates physical buttons / keypads into
//!   semantic [`UserEvent`]s;
//! * [`UiPlatform`] — combines both sides and adds transport/timing metadata.
//!
//! [`Platform`] is the combined bound the engine accepts (implemented
//! automatically for any type that implements `Rng + UiPlatform`).
//!
//! The core never touches display or keypad drivers, and the board never
//! needs to understand CTAP2 state. Storage is a separate trait
//! ([`crate::storage::Storage`]) because flash is chip specific.

/// Which transport a pending operation arrived on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransportId {
    Usb,
    Ble,
    /// Direct CTAP2 over NFC (ISO14443-4 / ISO7816-4 APDUs, no CTAPHID).
    Nfc,
    Other(u8),
}

/// CTAP operation shown in a confirmation prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    MakeCredential,
    GetAssertion,
    Reset,
}

/// Why the device is asking for a PIN entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinPurpose {
    /// First PIN ever (no PIN set yet): enter it twice.
    SetFirst,
    /// Second entry of the first-set flow; must match the first one.
    ConfirmNew,
    /// Verify the onboard PIN for a `uv: true` request.
    Verify,
    /// Local menu: verify the current PIN before changing it.
    ChangeOld,
    /// Local menu: enter the new PIN (first time).
    ChangeNew,
    /// Local menu: repeat the new PIN.
    ChangeNewConfirm,
}

impl PinPurpose {
    pub fn is_confirmation(self) -> bool {
        matches!(self, PinPurpose::ConfirmNew | PinPurpose::ChangeNewConfirm)
    }
}

/// Everything the platform needs to render the current user interaction.
#[derive(Debug, Clone, Copy)]
pub enum Prompt<'a> {
    /// Nothing is expected from the user.
    None,
    /// Physical confirmation (touch / confirm button). `rp_id` and `user_name`
    /// are for display / anti-phishing only and must never be persisted.
    Touch {
        operation: Operation,
        rp_id: Option<&'a str>,
        user_name: Option<&'a str>,
        transport: TransportId,
    },
    /// Onboard PIN entry (internal UV mode) or a PIN-pairing code.
    Pin {
        purpose: PinPurpose,
        retries_left: u8,
        min_len: u8,
        max_len: u8,
        transport: TransportId,
    },
}

/// Fixed-capacity PIN buffer. Zeroed on drop; never printed.
pub struct PinBuffer {
    buf: [u8; 63],
    len: u8,
}

impl PinBuffer {
    /// Copy `bytes` into a PIN buffer. Fails if longer than 63 bytes.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > 63 {
            return None;
        }
        let mut buf = [0u8; 63];
        buf[..bytes.len()].copy_from_slice(bytes);
        Some(Self {
            buf,
            len: bytes.len() as u8,
        })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len as usize]
    }

    pub fn len(&self) -> usize {
        self.len as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Number of Unicode code points (UTF-8 leading bytes) in the PIN.
    pub fn char_count(&self) -> u8 {
        self.as_bytes()
            .iter()
            .filter(|b| (*b & 0xC0) != 0x80)
            .count() as u8
    }
}

impl Clone for PinBuffer {
    fn clone(&self) -> Self {
        Self {
            buf: self.buf,
            len: self.len,
        }
    }
}

impl Drop for PinBuffer {
    fn drop(&mut self) {
        for b in self.buf.iter_mut() {
            // SAFETY: plain byte write kept from being optimized away.
            unsafe { core::ptr::write_volatile(b, 0) };
        }
        unsafe { core::ptr::write_volatile(&mut self.len, 0) };
    }
}

impl core::fmt::Debug for PinBuffer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "PinBuffer(<redacted>)")
    }
}

/// Result of an onboard PIN entry.
pub enum PinInput {
    Cancel,
    Entered(PinBuffer),
}

impl core::fmt::Debug for PinInput {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            PinInput::Cancel => write!(f, "Cancel"),
            PinInput::Entered(p) => write!(f, "Entered({p:?})"),
        }
    }
}

/// Semantic user events returned by [`Platform::poll_user`].
#[derive(Debug)]
pub enum UserEvent {
    None,
    /// Confirm the current touch prompt (edge triggered).
    Confirm,
    /// Explicitly refuse the current operation.
    Deny,
    /// Abort (cancel key).
    Cancel,
    /// Completed onboard PIN entry.
    Pin(PinInput),
}

/// Transport bitmask advertised in `authenticatorGetInfo` (key 0x09).
pub const TRANSPORT_USB: u8 = 0x01;
pub const TRANSPORT_BLE: u8 = 0x02;
/// Direct CTAP2 over NFC (ISO14443-4 / ISO7816-4 APDUs, no CTAPHID).
pub const TRANSPORT_NFC: u8 = 0x04;

/// Cryptographic randomness source required by [`crate::Authenticator`].
pub trait Rng {
    /// Fill `out` with cryptographically strong random bytes.
    ///
    /// Called for credential IDs, ECDSA private keys, PIN tokens and the
    /// clientPIN key agreement key.
    fn fill_random(&mut self, out: &mut [u8]);
}

/// Output side of the user interface: consume prompts and render them.
///
/// Kept separate from [`UserInput`] so GUI rendering code does not also own
/// input polling. The core calls [`PromptSink::set_prompt`] whenever the
/// wait state starts, changes or ends; implementations must copy anything
/// they need to display because the `Prompt` borrows are only valid for the
/// call.
pub trait PromptSink {
    fn set_prompt(&mut self, prompt: Prompt<'_>);
}

/// Input side of the user interface: translate physical input into semantic
/// user events.
pub trait UserInput {
    /// Non-blocking poll of semantic user input. Called from
    /// [`crate::Authenticator::tick`].
    fn poll_user(&mut self) -> UserEvent;
}

/// Combined user-interaction seam of a platform.
pub trait UiPlatform: PromptSink + UserInput {
    /// Bitmask of transports this board actually exposes
    /// ([`TRANSPORT_USB`] | [`TRANSPORT_BLE`] | [`TRANSPORT_NFC`]). Defaults to USB.
    fn transport_mask(&self) -> u8 {
        TRANSPORT_USB
    }

    /// Update the platform millisecond clock. Firmware transport loops call
    /// this before every `Router::tick` / `Router::on_report`; platforms
    /// that do not track time keep the default no-op.
    fn set_time(&mut self, _now_ms: u64) {}

    /// Whether the board has a display that can explain a factory reset.
    /// Without one, `authenticatorReset` is only accepted during the first
    /// [`crate::authenticator::RESET_WINDOW_MS`] after power-up (CTAP 2.1
    /// §6.6), so a page cannot talk the user into touching later.
    fn has_display(&self) -> bool {
        false
    }
}

/// Combined platform bound accepted by [`crate::Authenticator`].
pub trait Platform: Rng + UiPlatform {}
impl<T: Rng + UiPlatform + ?Sized> Platform for T {}
