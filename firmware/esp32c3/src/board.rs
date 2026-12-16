//! Board support for the ESP32-C3 reference bring-up board
//! (ESP32-C3-DevKitM-1 style, 4 MiB flash).
//!
//! Pins / peripherals:
//! * **GPIO9** — BOOT button, active low with internal pull-up.
//!   * While the core waits for touch: a press is `UserEvent::Confirm`
//!     (short press, edge triggered).
//!   * While idle: a press requests opening the 60 s BLE discovery window
//!     (`take_discovery_request`), handled in `main`.
//! * **GPIO19 / GPIO18** — USB Serial/JTAG D+ / D- (the on-board USB port).
//!   Used as a console: boot/status logs and the 6-digit Passkey Entry code
//!   during BLE pairing (this headless board has no OLED or keypad).
//! * No status LED is driven: the DevKitM-1 wires GPIO8 to a WS2812 addressable
//!   LED, which needs an RMT driver; a plain LED or the OLED/keypad board from
//!   `docs/esp32c3.md` can be added later.
//!
//! Because there is no keypad/display, the firmware keeps the core in
//! clientPIN mode (`uv_mode = false`, the default for a fresh credential
//! store): user verification uses the host-entered PIN over BLE, and user
//! presence uses the BOOT button. Internal-PIN prompts are left unanswered
//! rather than blindly confirmed.

use esp_hal::gpio::Input;
use librekey_core::platform::{Platform, Prompt, UserEvent};
use librekey_esp32c3::hw::Entropy;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PromptKind {
    None,
    Touch,
    Pin,
}

/// ESP32-C3 platform implementation for `librekey-core`.
pub struct BoardPlatform<'d> {
    entropy: Entropy,
    button: Input<'d>,
    prompt: PromptKind,
    last_pressed: bool,
    discovery_requested: bool,
}

impl<'d> BoardPlatform<'d> {
    /// `button` must already be configured as a pulled-up input (GPIO9).
    pub fn new(button: Input<'d>) -> Self {
        Self {
            entropy: Entropy::new(),
            button,
            prompt: PromptKind::None,
            last_pressed: false,
            discovery_requested: false,
        }
    }

    /// True once per idle press of the button: open the discovery window.
    pub fn take_discovery_request(&mut self) -> bool {
        core::mem::take(&mut self.discovery_requested)
    }
}

impl Platform for BoardPlatform<'_> {
    fn fill_random(&mut self, out: &mut [u8]) {
        self.entropy.fill(out);
    }

    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        self.prompt = match prompt {
            Prompt::None => PromptKind::None,
            Prompt::Touch { .. } => PromptKind::Touch,
            Prompt::Pin { .. } => PromptKind::Pin,
        };
    }

    fn poll_user(&mut self) -> UserEvent {
        let pressed = self.button.is_low();
        let edge = pressed && !self.last_pressed;
        self.last_pressed = pressed;
        if !edge {
            return UserEvent::None;
        }
        match self.prompt {
            PromptKind::Touch => {
                self.prompt = PromptKind::None;
                UserEvent::Confirm
            }
            // Onboard PIN is not available on this board (no keypad); leave
            // the prompt pending rather than faking confirmation.
            PromptKind::Pin => UserEvent::None,
            PromptKind::None => {
                self.discovery_requested = true;
                UserEvent::None
            }
        }
    }
}
