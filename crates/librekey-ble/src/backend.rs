//! The single seam between the CTAP2/BLE transport layer and BLE hardware.

use crate::REPORT_SIZE;

/// Error returned by a BLE backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BleError {
    /// A previous send is still in progress (or the link is down).
    Busy,
    /// No connection / link lost.
    Disconnected,
    /// Malformed frame or GATT chunk.
    Frame,
    /// Operation not supported by this backend.
    Unsupported,
}

/// IO capability used for LE Secure Connections pairing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PairingIo {
    /// Refuse the pairing request.
    Reject,
    /// Device has a display + confirm button: Numeric Comparison.
    DisplayYesNo,
    /// Device has a keypad only: Passkey Entry (host shows 6 digits).
    KeyboardOnly,
}

/// Asynchronous control events surfaced by the BLE backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BleControl {
    None,
    /// Advertisement state changed.
    Advertising(bool),
    /// Persistent bonds were restored from flash at startup.
    BondsLoaded {
        count: u8,
    },
    /// Link established; `bonded`/`encrypted` reflect the SMP state.
    Connected {
        bonded: bool,
        encrypted: bool,
    },
    Disconnected,
    /// Host displays a 6-digit passkey; the device keypad must enter it.
    PairingPasskeyInput {
        retries: u8,
    },
    /// Device displays a 6-digit code; the user confirms / rejects.
    PairingNumericCompare {
        code: u32,
    },
    PairingFailed(u8),
    PairingComplete {
        slot: u8,
    },
    /// Writing the bond store to flash failed (the bond only lives in RAM).
    BondStoreFailed,
}

/// Transport-independent BLE backend.
///
/// * `ble-companion`: implemented by the main-MCU driver that exchanges
///   [`crate::frame`] frames with a companion BLE MCU over UART/SPI.
/// * `ble-native`: implemented by the chip crate on top of the on-chip BLE
///   stack (GATT service callbacks, ATT MTU, SMP events, advertising).
///
/// Both give the same contract: 64-byte CTAPHID reports in and out plus
/// control events. Security policy ([`crate::policy`]) is applied above the
/// seam (and enforced again below it).
pub trait BleBackend {
    /// Send one 64-byte CTAPHID report (GATT notification, split by MTU).
    fn send_report(&mut self, report: &[u8; REPORT_SIZE]) -> Result<(), BleError>;

    /// Non-blocking poll for one reassembled incoming 64-byte report.
    fn poll_report(&mut self, now_ms: u64, out: &mut [u8; REPORT_SIZE]) -> bool;

    /// Non-blocking poll for the next control event.
    fn poll_control(&mut self) -> BleControl;

    /// Enable / disable advertising (discovery window).
    fn set_discoverable(&mut self, on: bool);

    /// Report the IO capability or answer a pairing prompt.
    ///
    /// `KeyboardOnly` arms Passkey Entry input (the 6 digits arrive later
    /// through [`BleBackend::pairing_passkey`]); `DisplayYesNo` confirms a
    /// Numeric Comparison (or accepts a displayed passkey); `Reject` refuses
    /// the pairing prompt.
    fn pairing_io(&mut self, io: PairingIo);

    /// Provide the 6-digit passkey entered by the user during Passkey Entry
    /// pairing (after a [`BleControl::PairingPasskeyInput`] event and a
    /// `KeyboardOnly` answer to [`BleBackend::pairing_io`]).
    fn pairing_passkey(&mut self, _passkey: u32) {}

    /// Local `reset`: drop all bonds (in addition to a `UnbindAll` frame on
    /// the companion link, a native backend clears its bond store here).
    fn unbind_all(&mut self) {}
}
