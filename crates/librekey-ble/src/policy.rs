//! BLE security & privacy policy state machine (shared by both backends).
//!
//! * discovery window: off by default, opened for 60 s by a button/menu,
//!   closed automatically on timeout or after pairing completes;
//! * CTAPHID access: only bonded + encrypted links, never while pairing;
//! * pairing: Numeric Comparison on display-equipped boards, Passkey Entry
//!   on keypad-only boards; the ESP32 firmware uses Just Works
//!   (`NoInputNoOutput`, no screen/keypad); 3 failures lock pairing for
//!   30 s;
//! * up to 8 bonds; `reset` clears every bond.

use crate::backend::{BleControl, PairingIo};

/// Maximum number of bonds stored by the BLE side.
pub const MAX_BONDS: u8 = 8;
/// Discovery window duration opened by user action.
pub const DISCOVERY_WINDOW_MS: u64 = 60_000;
/// Consecutive pairing failures before a lockout.
pub const PAIRING_MAX_FAILURES: u8 = 3;
/// Pairing lockout duration after too many failures.
pub const PAIRING_LOCKOUT_MS: u64 = 30_000;

/// What the policy wants the BLE backend / main core to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PolicyAction {
    /// Start/stop advertising or discovery window display.
    pub set_discoverable: Option<bool>,
    /// Clear all stored bonds (`reset`).
    pub unbind_all: bool,
    /// Answer the BLE stack's pairing IO request.
    pub pairing_io: Option<PairingIo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Disconnected,
    Connected { bonded: bool, encrypted: bool },
}

pub struct BleSecurityPolicy {
    /// Bit `n` set <=> bond slot `n` is occupied (0..MAX_BONDS).
    bonds: u8,
    discoverable_until_ms: Option<u64>,
    link: Link,
    /// Board capability: display or keypad.
    io_caps: PairingIo,
    pairing_active: bool,
    pairing_failures: u8,
    pairing_lockout_until_ms: u64,
}

impl BleSecurityPolicy {
    pub fn new(io_caps: PairingIo) -> Self {
        let caps = match io_caps {
            PairingIo::DisplayYesNo | PairingIo::KeyboardOnly => io_caps,
            PairingIo::Reject => PairingIo::Reject,
        };
        Self {
            bonds: 0,
            discoverable_until_ms: None,
            link: Link::Disconnected,
            io_caps: caps,
            pairing_active: false,
            pairing_failures: 0,
            pairing_lockout_until_ms: 0,
        }
    }

    pub fn bonds(&self) -> u8 {
        self.bonds
    }

    pub fn bonded_count(&self) -> u8 {
        self.bonds.count_ones() as u8
    }

    pub fn is_bonded_slot(&self, slot: u8) -> bool {
        slot < MAX_BONDS && (self.bonds & (1 << slot)) != 0
    }

    pub fn io_caps(&self) -> PairingIo {
        self.io_caps
    }

    /// Open a 60 s discovery window (user pressed the pairing button/menu).
    pub fn open_discoverable(&mut self, now_ms: u64) -> PolicyAction {
        self.discoverable_until_ms = Some(now_ms + DISCOVERY_WINDOW_MS);
        PolicyAction { set_discoverable: Some(true), ..Default::default() }
    }

    /// Is the device currently discoverable/advertising?
    pub fn is_discoverable(&self, now_ms: u64) -> bool {
        matches!(self.discoverable_until_ms, Some(until) if now_ms < until)
    }

    /// Close the discovery window (e.g. pairing finished or link connected).
    pub fn close_discoverable(&mut self) -> PolicyAction {
        self.discoverable_until_ms = None;
        PolicyAction { set_discoverable: Some(false), ..Default::default() }
    }

    /// Time-driven maintenance: close the discovery window on expiry.
    pub fn tick(&mut self, now_ms: u64) -> PolicyAction {
        if let Some(until) = self.discoverable_until_ms {
            if now_ms >= until {
                self.discoverable_until_ms = None;
                return PolicyAction { set_discoverable: Some(false), ..Default::default() };
            }
        }
        PolicyAction::default()
    }

    /// True only for an encrypted, bonded link with no pairing in progress.
    pub fn allows_ctaphid(&self) -> bool {
        !self.pairing_active
            && matches!(
                self.link,
                Link::Connected { bonded: true, encrypted: true }
            )
    }

    pub fn is_pairing(&self) -> bool {
        self.pairing_active
    }

    /// Is a BLE host currently connected (bonded or still pairing)?
    pub fn is_connected(&self) -> bool {
        matches!(self.link, Link::Connected { .. })
    }

    pub fn is_locked_out(&self, now_ms: u64) -> bool {
        now_ms < self.pairing_lockout_until_ms
    }

    /// Replace the bond slot bitmap from a persisted bond count (startup).
    pub fn restore_bonds(&mut self, count: u8) {
        let count = count.min(MAX_BONDS);
        self.bonds = if count >= MAX_BONDS {
            0xFF
        } else if count == 0 {
            0
        } else {
            (1u8 << count) - 1
        };
    }

    /// Mark one specific bond slot as occupied (pairing complete).
    pub fn set_bond_slot(&mut self, slot: u8) -> bool {
        if slot < MAX_BONDS {
            self.bonds |= 1 << slot;
            true
        } else {
            false
        }
    }

    /// Record a completed bond into the first free slot (if any).
    pub fn add_bond(&mut self) -> Option<u8> {
        if self.bonds.count_ones() as u8 >= MAX_BONDS {
            return None;
        }
        for slot in 0..MAX_BONDS {
            if self.bonds & (1 << slot) == 0 {
                self.bonds |= 1 << slot;
                return Some(slot);
            }
        }
        None
    }

    /// Remove one bond (local menu unpair).
    pub fn remove_bond(&mut self, slot: u8) -> bool {
        if slot < MAX_BONDS && self.bonds & (1 << slot) != 0 {
            self.bonds &= !(1 << slot);
            true
        } else {
            false
        }
    }

    /// Handle a backend control event; returns the action to apply.
    pub fn on_control(&mut self, ctrl: BleControl, now_ms: u64) -> PolicyAction {
        let mut action = PolicyAction::default();
        match ctrl {
            BleControl::None => {}
            BleControl::BondsLoaded { count } => {
                self.restore_bonds(count);
            }
            BleControl::Advertising(on) => {
                if !on {
                    self.discoverable_until_ms = None;
                }
            }
            BleControl::Connected { bonded, encrypted } => {
                self.link = Link::Connected { bonded, encrypted };
                // Stop advertising once a host connects.
                if self.discoverable_until_ms.take().is_some() {
                    action.set_discoverable = Some(false);
                }
            }
            BleControl::Disconnected => {
                self.link = Link::Disconnected;
                self.pairing_active = false;
            }
            BleControl::PairingPasskeyInput { .. } => {
                if self.is_locked_out(now_ms) || self.io_caps == PairingIo::Reject {
                    action.pairing_io = Some(PairingIo::Reject);
                } else {
                    self.pairing_active = true;
                    // Passkey Entry needs a keypad; display boards can also
                    // enter the host-displayed code if they have one.
                    action.pairing_io = Some(PairingIo::KeyboardOnly);
                }
            }
            BleControl::PairingNumericCompare { .. } => {
                if self.is_locked_out(now_ms) || self.io_caps != PairingIo::DisplayYesNo {
                    action.pairing_io = Some(PairingIo::Reject);
                } else {
                    self.pairing_active = true;
                    action.pairing_io = Some(PairingIo::DisplayYesNo);
                }
            }
            BleControl::BondStoreFailed => {}
            BleControl::PairingFailed(_) => {
                self.pairing_active = false;
                self.on_pairing_failure(now_ms, &mut action);
            }
            BleControl::PairingComplete { slot } => {
                self.pairing_active = false;
                self.pairing_failures = 0;
                // The backend reports the slot its persistent bond store
                // chose; fall back to the first free slot if out of range.
                if !self.set_bond_slot(slot) {
                    let _ = self.add_bond();
                }
                self.discoverable_until_ms = None;
                action.set_discoverable = Some(false);
            }
        }
        action
    }

    /// Local confirmation for a pairing prompt (Numeric Comparison or
    /// device-side reject). Returns the action with the IO answer.
    pub fn confirm_pairing(&mut self, accept: bool, now_ms: u64) -> PolicyAction {
        let mut action = PolicyAction::default();
        if !self.pairing_active {
            return action;
        }
        if accept {
            // The stack answers with a PairingComplete event afterwards.
            action.pairing_io = Some(self.io_caps);
        } else {
            self.pairing_active = false;
            action.pairing_io = Some(PairingIo::Reject);
            self.on_pairing_failure(now_ms, &mut action);
        }
        action
    }

    fn on_pairing_failure(&mut self, now_ms: u64, action: &mut PolicyAction) {
        self.pairing_failures = self.pairing_failures.saturating_add(1);
        if self.pairing_failures >= PAIRING_MAX_FAILURES {
            self.pairing_failures = 0;
            self.pairing_lockout_until_ms = now_ms + PAIRING_LOCKOUT_MS;
            self.discoverable_until_ms = None;
            action.set_discoverable = Some(false);
        }
    }

    /// FIDO `reset`: forget every bond and stop advertising.
    pub fn on_reset(&mut self) -> PolicyAction {
        self.bonds = 0;
        self.discoverable_until_ms = None;
        self.pairing_active = false;
        self.pairing_failures = 0;
        self.pairing_lockout_until_ms = 0;
        PolicyAction { set_discoverable: Some(false), unbind_all: true, pairing_io: None }
    }
}

impl Default for BleSecurityPolicy {
    fn default() -> Self {
        Self::new(PairingIo::KeyboardOnly)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connected_tracks_link_events() {
        let mut p = BleSecurityPolicy::new(PairingIo::KeyboardOnly);
        assert!(!p.is_connected());
        p.on_control(BleControl::Connected { bonded: false, encrypted: false }, 0);
        assert!(p.is_connected());
        assert!(!p.allows_ctaphid());
        p.on_control(BleControl::PairingPasskeyInput { retries: 0 }, 1);
        assert!(p.is_pairing());
        assert!(!p.allows_ctaphid());
        p.on_control(BleControl::PairingComplete { slot: 0 }, 2);
        assert!(p.is_connected());
        assert!(!p.is_pairing());
        p.on_control(BleControl::Connected { bonded: true, encrypted: true }, 3);
        assert!(p.allows_ctaphid());
        p.on_control(BleControl::Disconnected, 4);
        assert!(!p.is_connected());
        assert!(!p.allows_ctaphid());
    }
}
