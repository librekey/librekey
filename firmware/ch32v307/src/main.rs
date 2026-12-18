//! LibreKey passkey authenticator firmware for the WCH CH32V307.
//!
//! Two board variants share this binary crate:
//!
//! * default — `librekey-board-ch32v307-devkit`: flash store, hardware TRNG,
//!   confirm button (PA0) and status LED (PE11), USB FS OTG HID only;
//! * `--features pn532` — `librekey-board-ch32v307-pn532`: the same DevKit
//!   plus a PN532 NFC controller on USART3 (PB10 TX → PN532 RXD, PB11 RX ←
//!   PN532 TXD, 115200 8N1, HSU mode) driven as an ISO14443-4 target; NFC
//!   CTAP2 APDUs are bridged to the same `Router` via `librekey-nfc`.
//!
//! The board is headless (no keypad/OLED), so the host collects the PIN via
//! `clientPIN` (`uv_mode = false`) and the button confirms touch prompts.
//! The CH32V307 has a hardware TRNG (`librekey-ch32v307::hw::Entropy`).

#![no_std]
#![no_main]

use ch32_hal as hal;
use ch32_hal::bind_interrupts;
use ch32_hal::otg_fs::Driver;
use ch32_hal::usb::EndpointDataBuffer64;
use embassy_executor::Spawner;
use librekey_board::Led;
use librekey_ch32v307::hw::usb as usb_ident;
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_usb::{TransportBuffers, UsbIdentity, run_ctaphid};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    OTG_FS => hal::otg_fs::InterruptHandler<hal::peripherals::OTG_FS>;
});

#[embassy_executor::main(entry = "qingke_rt::entry")]
async fn main(_spawner: Spawner) {
    // 96 MHz from the internal HSI; USB gets 48 MHz from PLL/2.
    let cfg = hal::Config {
        rcc: hal::rcc::Config::SYSCLK_FREQ_96MHZ_HSI,
        ..Default::default()
    };
    let p = hal::init(cfg);

    #[cfg(feature = "pn532")]
    run_pn532(p).await;

    #[cfg(all(feature = "devkit", not(feature = "pn532")))]
    run_devkit(p).await;

    #[cfg(not(any(feature = "pn532", feature = "devkit")))]
    {
        let _ = p;
        loop {}
    }
}

#[cfg(all(feature = "devkit", not(feature = "pn532")))]
async fn run_devkit(p: hal::Peripherals) {
    use librekey_board_ch32v307_devkit::{
        BoardParts, Ch32v307DevkitBoard, Ch32v307DevkitPins, board_confirm_pin, board_flash_pin,
        board_led_pin,
    };

    // --- board: hardware TRNG + flash store + button + LED -----------------
    // The board owns FLASH, RNG, PA0 and PE11; USB (OTG_FS, PA11/PA12) stays
    // with the transport below.
    let board = Ch32v307DevkitBoard::new(Ch32v307DevkitPins {
        flash: board_flash_pin!(p),
        rng: p.RNG,
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
    });
    let BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB FS OTG HID (CTAPHID) via the shared transport ----------------
    // EP0 + HID IN + HID OUT, 64-byte packets each.
    let mut ep_buffer = [
        EndpointDataBuffer64::default(),
        EndpointDataBuffer64::default(),
        EndpointDataBuffer64::default(),
    ];
    let driver = Driver::new(p.OTG_FS, p.PA12, p.PA11, &mut ep_buffer);
    let identity = UsbIdentity::from_parts(usb_ident::PID, usb_ident::PRODUCT);
    let mut buffers = TransportBuffers::new();

    run_ctaphid(
        driver,
        identity,
        &mut buffers,
        &mut router,
        |router, now| {
            // LED: lit while waiting for the user (touch) or on WINK.
            led.set(router.engine().activity(now) != Activity::Idle);
        },
    )
    .await;
}

#[cfg(feature = "pn532")]
async fn run_pn532(p: hal::Peripherals) {
    use librekey_board_ch32v307_pn532::{
        BoardParts, Ch32v307Pn532Board, Ch32v307Pn532Pins, board_confirm_pin, board_flash_pin,
        board_led_pin, board_nfc_rx_pin, board_nfc_tx_pin,
    };
    use librekey_core::platform::Platform;
    use librekey_core::storage::Storage;
    use librekey_nfc::{CtapBackend, NfcService, NfcStep, SW_INTERNAL_ERROR, encode_response};
    use librekey_pn532::{ApduHandler, Pn532Target};

    /// NFCID1t (3 bytes) presented to the phone: "LK" + layout id.
    const NFCID1T: [u8; 3] = [0x4C, 0x4B, 0x01];

    /// `Router` adapter for `librekey-nfc`'s [`CtapBackend`]: bridges raw
    /// CTAP2 requests/responses without CTAPHID framing.
    struct RouterBackend<'a, S: Storage, P: Platform> {
        router: &'a mut Router<S, P>,
    }

    impl<S: Storage, P: Platform> CtapBackend for RouterBackend<'_, S, P> {
        fn dispatch(&mut self, request: &[u8], out: &mut [u8], now_ms: u64) -> Option<usize> {
            self.router.on_nfc_ctap(request, now_ms);
            self.router.poll_nfc_response(out)
        }

        fn poll_response(&mut self, out: &mut [u8], now_ms: u64) -> Option<usize> {
            self.router.tick(now_ms);
            self.router.poll_nfc_response(out)
        }

        fn nfc_tap(&mut self, now_ms: u64) {
            self.router.note_nfc_tap(now_ms);
        }

        fn nfc_cancel(&mut self) {
            self.router.cancel_nfc();
        }
    }

    /// `PN532` APDU handler: feeds C-APDUs into `NfcService` and returns the
    /// R-APDU to the PN532 target driver.
    struct Handler<'a, S: Storage, P: Platform> {
        service: &'a mut NfcService,
        router: &'a mut Router<S, P>,
    }

    impl<S: Storage, P: Platform> ApduHandler for Handler<'_, S, P> {
        fn on_activated(&mut self, now_ms: u64) {
            let mut backend = RouterBackend {
                router: &mut *self.router,
            };
            self.service.on_activated(&mut backend, now_ms);
        }

        fn on_released(&mut self, _now_ms: u64) {
            let mut backend = RouterBackend {
                router: &mut *self.router,
            };
            self.service.on_released(&mut backend);
        }

        fn handle_apdu(&mut self, apdu: &[u8], out: &mut [u8], now_ms: u64) -> usize {
            let mut backend = RouterBackend {
                router: &mut *self.router,
            };
            match self.service.handle_apdu(apdu, now_ms, &mut backend, out) {
                Ok(NfcStep::Respond(n)) => n,
                Err(_) => encode_response(&[], SW_INTERNAL_ERROR, out).unwrap_or(0),
            }
        }
    }

    // --- board: flash store + TRNG + button + LED + PN532 UART -------------
    let board = Ch32v307Pn532Board::new(Ch32v307Pn532Pins {
        flash: board_flash_pin!(p),
        rng: p.RNG,
        confirm: board_confirm_pin!(p),
        led: board_led_pin!(p),
        nfc_uart: p.USART3,
        nfc_tx: board_nfc_tx_pin!(p),
        nfc_rx: board_nfc_rx_pin!(p),
    });
    let BoardParts {
        storage,
        platform,
        mut led,
        mut nfc_uart,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- NFC target state machine (polled from the 5 ms loop) --------------
    let mut nfc_service = NfcService::new();
    let mut nfc_target = Pn532Target::new(NFCID1T);

    // --- USB FS OTG HID (CTAPHID) via the shared transport ----------------
    let mut ep_buffer = [
        EndpointDataBuffer64::default(),
        EndpointDataBuffer64::default(),
        EndpointDataBuffer64::default(),
    ];
    let driver = Driver::new(p.OTG_FS, p.PA12, p.PA11, &mut ep_buffer);
    let identity = UsbIdentity::from_parts(usb_ident::PID, usb_ident::PRODUCT);
    let mut buffers = TransportBuffers::new();

    run_ctaphid(
        driver,
        identity,
        &mut buffers,
        &mut router,
        |router, now| {
            {
                let mut backend = RouterBackend { router };
                nfc_service.tick(now, &mut backend);
            }
            {
                let mut handler = Handler {
                    service: &mut nfc_service,
                    router,
                };
                nfc_target.poll(&mut nfc_uart, &mut handler, now);
            }
            // LED: lit while waiting for the user (touch) or on WINK.
            led.set(router.engine().activity(now) != Activity::Idle);
        },
    )
    .await;
}
