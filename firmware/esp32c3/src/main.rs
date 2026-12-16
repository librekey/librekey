//! LibreKey passkey authenticator firmware for the Espressif ESP32-C3.
//!
//! Architecture (same core as CH32V203, different transport):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-ble` — FIDO BLE framing (`fido.rs`) and `BleSecurityPolicy`.
//! * `librekey-esp32c3` — flash credential store in the `storage` partition,
//!   hardware RNG, and the native BLE backend (`ble::run` + `NativeBle`):
//!   `esp-radio` BLE controller + `trouble-host` GATT server on the
//!   `0xFFFD` FIDO service. The bridge performs a synthetic CTAPHID INIT so
//!   the unchanged `Router` sees standard CTAPHID reports on `TransportId::Ble`.
//! * This crate — board glue: USB Serial/JTAG console, BOOT button (GPIO9),
//!   a 10 ms loop driving `Router`, `BleSecurityPolicy` and `NativeBle`.
//!
//! Transport note: the ESP32-C3 has only a fixed-function USB Serial/JTAG
//! controller (CDC-ACM), no USB-OTG, so USB HID CTAPHID is impossible; BLE
//! is the host transport. Hosts see a FIDO2 over BLE authenticator; the
//! console is only for logs and Passkey Entry pairing codes.
//!
//! Try it on a devkit (docs/esp32c3.md):
//!   cargo build -p librekey-fw-esp32c3 --release --target riscv32imc-unknown-none-elf
//!   espflash flash --monitor --partition-table firmware/esp32c3/partitions.csv \
//!       target/riscv32imc-unknown-none-elf/release/librekey-esp32c3
//! Press BOOT (GPIO9) once to open the 60 s discovery window.

#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{select, Either};
use embassy_time::{Duration, Instant, Ticker, Timer};
use esp_alloc as _;
use esp_backtrace as _;
use esp_hal::clock::ll::BleLpClkConfig;
use esp_hal::clock::{ClockConfig, CpuClock};
use esp_hal::gpio::Input;
use esp_hal::timer::timg::TimerGroup;
use esp_hal::usb::usb_serial_jtag::{Config as SerialConfig, UsbSerialJtag};
use esp_hal::Async;
use esp_radio::ble::controller::BleConnector;
use static_cell::StaticCell;
use trouble_host::prelude::{DefaultPacketPool, ExternalController, HostResources};

use librekey_ble::REPORT_SIZE;
use librekey_ble::{
    BleBackend, BleControl, BleSecurityPolicy, PairingIo, PolicyAction,
};
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_esp32c3::ble::{self, NativeBle, CONNECTIONS_MAX, L2CAP_CHANNELS_MAX};
use librekey_esp32c3::hw::HwFlash;
use librekey_esp32c3::store::{FlashStore, STORE_BYTES};

use board::BoardPlatform;

mod board;

esp_bootloader_esp_idf::esp_app_desc!();

/// Host resources for the trouble-host stack (kept out of the async future).
static RESOURCES: StaticCell<HostResources<DefaultPacketPool, CONNECTIONS_MAX, L2CAP_CHANNELS_MAX>> =
    StaticCell::new();
/// Scratch buffer for reading the ESP-IDF partition table at boot.
static PARTITION_TABLE_BUF: StaticCell<[u8; 0xC00]> = StaticCell::new();
/// Flash driver kept in static storage so the store's `FlashRegion` can be
/// `'static` (the credential store lives for the whole program).
static FLASH: StaticCell<esp_hal::flash::Flash<'static, esp_hal::Blocking>> = StaticCell::new();

fn now_ms() -> u64 {
    Instant::now().as_millis()
}

async fn console_write(serial: &mut UsbSerialJtag<'_, Async>, msg: &[u8]) {
    let _ = serial.write_async(msg).await;
}

/// Ask the user to type the 6-digit Passkey Entry code on the USB serial
/// console. Returns `None` on timeout (30 s) or if the console input stops.
async fn prompt_passkey(serial: &mut UsbSerialJtag<'_, Async>) -> Option<u32> {
    console_write(serial, b"\r\nLibreKey: enter 6-digit pairing passkey: ").await;
    let mut digits: u32 = 0;
    let mut count = 0u8;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut byte = [0u8; 1];
    loop {
        let now = Instant::now();
        if now >= deadline {
            console_write(serial, b"\r\nLibreKey: passkey entry timed out\r\n").await;
            return None;
        }
        match select(Timer::after(deadline - now), serial.read_async(&mut byte)).await {
            Either::Second(Ok(1)) => match byte[0] {
                b'0'..=b'9' if count < 6 => {
                    digits = digits * 10 + (byte[0] - b'0') as u32;
                    count += 1;
                    let _ = serial.write_async(&[byte[0]]).await;
                }
                b'\r' | b'\n' => {
                    if count == 6 {
                        console_write(serial, b"\r\n").await;
                        return Some(digits);
                    }
                    // Incomplete entry: restart on the next digit.
                    digits = 0;
                    count = 0;
                    console_write(serial, b"\r\nLibreKey: enter 6 digits: ").await;
                }
                0x7f | 0x08 => {
                    // Backspace
                    digits /= 10;
                    count = count.saturating_sub(1);
                    console_write(serial, b"\x08 \x08").await;
                }
                _ => {}
            },
            Either::Second(Ok(_)) => {}
            _ => {
                console_write(serial, b"\r\nLibreKey: passkey entry cancelled\r\n").await;
                return None;
            }
        }
    }
}

fn apply_action(ble: &mut NativeBle, action: PolicyAction) {
    if let Some(on) = action.set_discoverable {
        ble.set_discoverable(on);
    }
    if action.unbind_all {
        ble.unbind_all();
    }
    if let Some(io) = action.pairing_io {
        ble.pairing_io(io);
    }
}

fn describe_control(ctrl: BleControl) -> &'static [u8] {
    match ctrl {
        BleControl::Advertising(true) => b"LibreKey: BLE advertising\r\n",
        BleControl::Advertising(false) => b"LibreKey: BLE advertising stopped\r\n",
        BleControl::Connected { bonded, encrypted } => {
            if bonded && encrypted {
                b"LibreKey: BLE host connected (bonded, encrypted)\r\n"
            } else {
                b"LibreKey: BLE host connected (pairing...)\r\n"
            }
        }
        BleControl::Disconnected => b"LibreKey: BLE disconnected\r\n",
        BleControl::PairingComplete { .. } => b"LibreKey: BLE pairing complete\r\n",
        BleControl::PairingFailed(_) => b"LibreKey: BLE pairing failed\r\n",
        _ => b"",
    }
}

/// Main device loop: drives `Router` over `TransportId::Ble`.
async fn device_loop(
    store: FlashStore<HwFlash<'static, 'static>>,
    button: Input<'static>,
    mut serial: UsbSerialJtag<'static, Async>,
) {
    let platform = BoardPlatform::new(button);
    let mut router = Router::new(store, platform);
    let mut ble = NativeBle::new();
    // Headless board: Passkey Entry on the host display, code typed here.
    let mut policy = BleSecurityPolicy::new(PairingIo::KeyboardOnly);

    console_write(
        &mut serial,
        b"\r\nLibreKey ESP32-C3 ready. Press BOOT (GPIO9) to open the 60 s BLE discovery window.\r\n",
    )
    .await;

    let mut ticker = Ticker::every(Duration::from_millis(10));
    let mut report = [0u8; REPORT_SIZE];
    let mut pkt = [0u8; REPORT_SIZE];
    let mut pending_tx: Option<[u8; REPORT_SIZE]> = None;

    loop {
        ticker.next().await;
        let now = now_ms();

        // 1. BLE link / pairing events → security policy → backend actions.
        loop {
            let ctrl = ble.poll_control();
            if ctrl == BleControl::None {
                break;
            }
            let text = describe_control(ctrl);
            if !text.is_empty() {
                console_write(&mut serial, text).await;
            }
            let action = policy.on_control(ctrl, now);
            apply_action(&mut ble, action);
            if let BleControl::PairingPasskeyInput { .. } = ctrl {
                // Policy already answered `KeyboardOnly`; now collect the code
                // typed on the console and hand it to the BLE stack.
                match prompt_passkey(&mut serial).await {
                    Some(code) => ble.pairing_passkey(code),
                    None => ble.pairing_io(PairingIo::Reject),
                }
            }
        }

        // 2. Discovery window timeout → close advertising.
        let action = policy.tick(now);
        apply_action(&mut ble, action);

        // 3. Idle BOOT press → open the discovery window (60 s).
        if router.engine_mut().platform_mut().take_discovery_request() {
            let action = policy.open_discoverable(now);
            apply_action(&mut ble, action);
            console_write(&mut serial, b"LibreKey: discovery window open for 60 s\r\n").await;
        }

        // 4. Reports from the BLE backend (host MSG after the GATT layer has
        //    enforced an authenticated+encrypted link, plus the internal
        //    synthetic INIT handshake) → Router.
        while ble.poll_report(now, &mut report) {
            router.on_report(TransportId::Ble, &report, now);
        }
        router.tick(now);

        // 5. Router → BLE backend. Keep one packet back if the channel is
        //    temporarily full so no response report is ever dropped.
        if let Some(p) = pending_tx {
            if ble.send_report(&p).is_ok() {
                pending_tx = None;
            }
        }
        if pending_tx.is_none() {
            while router.next_packet(TransportId::Ble, &mut pkt) {
                if ble.send_report(&pkt).is_err() {
                    pending_tx = Some(pkt);
                    break;
                }
            }
        }
    }
}

#[esp_hal::main]
async fn main(_spawner: Spawner) {
    let mut clock = ClockConfig::from(CpuClock::max());
    // Keep the BLE low-power clock on the main crystal (safe with radio on).
    clock.ble_lp_clk = Some(BleLpClkConfig::Xtal);
    let peripherals =
        esp_hal::init(esp_hal::Config::default().with_cpu_clock(clock));

    // ~64 KiB heap for trouble-host packet pools / crypto allocations.
    esp_alloc::heap_allocator!(size: 64 * 1024);

    let timg0 = TimerGroup::new(peripherals.TIMG0);
    esp_rtos::start(timg0.timer0);

    // --- credential store in the dedicated `storage` partition ------------
    let flash: &'static mut esp_hal::flash::Flash<'static, esp_hal::Blocking> = FLASH.init(
        esp_hal::flash::Flash::new(peripherals.FLASH, Default::default())
            .expect("flash init"),
    );
    let pt_buf: &'static mut [u8] = PARTITION_TABLE_BUF.init([0u8; 0xC00]);
    let entry = {
        let table = esp_bootloader_esp_idf::partitions::read_partition_table(flash, pt_buf)
            .expect("partition table");
        table
            .find_partition(esp_bootloader_esp_idf::partitions::PartitionType::Custom {
                raw_type: 0x40,
                raw_subtype: 0x00,
            })
            .expect("partition table scan")
            .expect("missing `storage` partition (flash with firmware/esp32c3/partitions.csv)")
    };
    let region = entry.as_flash_region(flash).expect("storage region");
    assert!(
        region.capacity() >= STORE_BYTES,
        "storage partition must be at least 16 KiB"
    );
    let store = FlashStore::new(HwFlash::new(region));

    // --- console + button ---------------------------------------------------
    let serial = UsbSerialJtag::new(
        peripherals.USB_DEVICE,
        peripherals.GPIO19,
        peripherals.GPIO18,
        SerialConfig::default(),
    )
    .expect("USB Serial/JTAG init (console)")
    .into_async();
    let button = Input::new(
        peripherals.GPIO9,
        esp_hal::gpio::InputConfig::default().with_pull(esp_hal::gpio::Pull::Up),
    );

    // --- BLE controller (native backend) ------------------------------------
    let connector = BleConnector::new(
        peripherals.BT,
        esp_radio::ble::Config::default().with_modem_sleep(false),
    )
    .expect("BLE controller init");
    let controller: ExternalController<_, 1> = ExternalController::new(connector);

    // Static random address (two MSBs set) from the hardware RNG so every
    // board gets a distinct, stable-per-boot BLE address.
    let mut address = [0u8; 6];
    librekey_esp32c3::hw::Entropy::new().fill(&mut address);
    address[0] |= 0xC0;

    let resources = RESOURCES.init(HostResources::new());

    join(
        async {
            let _ = ble::run(controller, resources, address).await;
        },
        device_loop(store, button, serial),
    )
    .await;
}
