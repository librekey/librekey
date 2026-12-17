//! LibreKey passkey authenticator firmware for the Espressif ESP32-P4.
//!
//! Architecture (same core as CH32V203 / STM32F411 / RP2040 / RP2350):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-esp32p4` — chip layer: flash store in a dedicated `storage`
//!   partition, hardware RNG and USB identity.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-esp32p4-devkit` — the ESP32-P4 reference board: flash
//!   credential store, GPIO35 confirm button and GPIO2 status LED.
//! * `librekey-usb` — shared USB HID (CTAPHID) transport over `embassy-usb`.
//! * This crate — ESP32-P4 glue: `esp-hal`'s USB OTG device driver bound to the
//!   shared CTAPHID transport.
//!
//! The ESP32-P4 has no integrated BLE/Wi-Fi radio, so the host transport is
//! USB HID on the dedicated USB 2.0 OTG Full-Speed pins (GPIO26/GPIO27).
//!
//! Try it on a devkit (docs/esp32.md):
//!   cargo build -p librekey-fw-esp32p4 --release --target riscv32imafc-unknown-none-elf --offline
//!   espflash flash --monitor --chip esp32p4 \
//!       --partition-table firmware/esp32p4/partitions.csv \
//!       target/riscv32imafc-unknown-none-elf/release/librekey-esp32p4

#![no_std]
#![no_main]

use embassy_executor::Spawner;
use esp_hal::timer::timg::TimerGroup;
use esp_hal::usb::otg::Usb;
use esp_hal::usb::otg::embassy_usb_device;
use panic_halt as _;

use librekey_board::{Board, Led};
use librekey_board_esp32p4_devkit::{BoardHandles, BoardParts, Esp32p4DevkitBoard};
use librekey_core::authenticator::Activity;
use librekey_core::router::Router;
use librekey_esp32p4::hw::usb as usb_ident;
use librekey_usb::UsbIdentity;
use librekey_usb::next::{TransportBuffers, run_ctaphid};

esp_bootloader_esp_idf::esp_app_desc!();

#[esp_hal::main]
async fn main(_spawner: Spawner) {
    let peripherals = esp_hal::init(esp_hal::Config::default());

    // --- board: flash storage partition + confirm button + LED ---------------
    let (board, handles) = Esp32p4DevkitBoard::new(peripherals)
        .expect("board init (flash with firmware/esp32p4/partitions.csv)");
    let BoardHandles {
        usb_fs,
        usb_dp,
        usb_dm,
        timg0,
    } = handles;
    let timg0 = TimerGroup::new(timg0);
    esp_rtos::start(timg0.timer0);

    let _ = board.info();
    let BoardParts {
        storage,
        platform,
        mut led,
    } = board.into_parts();
    let mut router = Router::new(storage, platform);

    // --- USB device HID (CTAPHID) via the shared transport --------------------
    let usb = Usb::new_fs(usb_fs, usb_dp, usb_dm);
    let mut ep_out_buffer = [0u8; 256];
    let driver = embassy_usb_device::Driver::new(
        usb,
        &mut ep_out_buffer,
        embassy_usb_device::Config::default(),
    );
    let identity = UsbIdentity {
        vid: usb_ident::VID,
        pid: usb_ident::PID,
        manufacturer: usb_ident::MANUFACTURER,
        product: usb_ident::PRODUCT,
        max_power_ma: usb_ident::MAX_POWER_MA,
    };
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
