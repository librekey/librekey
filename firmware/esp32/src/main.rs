//! LibreKey passkey authenticator firmware for the Espressif ESP32 BLE
//! family (ESP32-C2 / C3 / C5 / C6 / C61 / H2 on RISC-V plus ESP32-S3 on
//! Xtensa, selected by chip feature).
//!
//! Architecture (same core as CH32V203, different transport):
//!
//! * `librekey-core` — CTAPHID + CTAP2 engine, hardware agnostic.
//! * `librekey-ble` — FIDO BLE framing (`fido.rs`) and `BleSecurityPolicy`.
//! * `librekey-esp32` — chip layer: hardware RNG, flash store driver and the
//!   native BLE backend (`ble::run` + `NativeBle`): `esp-radio` BLE controller
//!   + `trouble-host` GATT server on the `0xFFFD` FIDO service. The bridge
//!   performs a synthetic CTAPHID INIT so the unchanged `Router` sees standard
//!   CTAPHID reports on `TransportId::Ble`.
//! * `librekey-board` — board abstraction (chip/storage/peripherals traits,
//!   board platforms, board metadata).
//! * `librekey-board-esp32-devkit` — the ESP32 devkit board: flash credential
//!   store in the `storage` partition, per-chip BOOT button platform and
//!   serial console (USB Serial/JTAG, or UART0 on ESP32-C2) for logs and
//!   Passkey Entry input. It consumes `Peripherals` and hands back the `BT`
//!   and `TIMG0` peripherals, so this file is chip-independent.
//! * This crate — transport glue and a 10 ms loop driving `Router`,
//!   `BleSecurityPolicy` and `NativeBle`.
//!
//! Transport note: BLE is the host transport. The RISC-V parts have no
//! USB-OTG; ESP32-S3 has USB-OTG but this firmware uses its USB Serial/JTAG
//! console only (a USB-HID variant is a separate port, like ESP32-P4).
//! Hosts see a FIDO2 over BLE authenticator; the console is for logs and
//! Passkey Entry pairing codes.
//!
//! Try it on a devkit (docs/esp32.md):
//!   cargo build -p librekey-fw-esp32 --release --target riscv32imc-unknown-none-elf --features esp32c3
//!   espflash flash --monitor --chip esp32c3 --flash-mode dio \
//!       --partition-table firmware/esp32/partitions.csv \
//!       target/riscv32imc-unknown-none-elf/release/librekey-esp32
//! Press BOOT once to open the 60 s discovery window.

#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_time::{Duration, Instant, Ticker};
use esp_alloc as _;
use esp_backtrace as _;
use esp_hal::clock::{ClockConfig, CpuClock};
use esp_hal::timer::timg::TimerGroup;
use esp_radio::ble::controller::BleConnector;
use static_cell::StaticCell;
use trouble_host::prelude::ExternalController;

use librekey_ble::REPORT_SIZE;
use librekey_ble::{BleBackend, BleControl, BleSecurityPolicy, PairingIo, PolicyAction};
use librekey_board::Board;
use librekey_board_esp32_devkit::{
    BoardHandles, BoardParts, Esp32Console, Esp32DevkitBoard, Esp32Leds, Esp32Platform,
    Esp32Storage, PasskeyEntry, PasskeyPoll, READY_BANNER,
};
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_esp32::ble::{self, BleHostResources, NativeBle};
use librekey_esp32::hw::Entropy;

esp_bootloader_esp_idf::esp_app_desc!();

/// Host resources for the trouble-host stack (kept out of the async future);
/// its bond table is sized to the persistent 8-slot bond store.
static RESOURCES: StaticCell<BleHostResources> = StaticCell::new();

fn now_ms() -> u64 {
    const TICKS_PER_MS: u32 = (embassy_time::TICK_HZ / 1_000) as u32;
    const _: () = assert!(embassy_time::TICK_HZ.is_multiple_of(1_000));
    const _: () = assert!(TICKS_PER_MS <= 0xffff);
    librekey_board::ticks_to_ms(Instant::now().as_ticks(), TICKS_PER_MS)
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
        BleControl::BondsLoaded { count } if count > 0 => b"LibreKey: BLE bonds restored\r\n",
        BleControl::PairingComplete { .. } => b"LibreKey: BLE pairing complete\r\n",
        BleControl::PairingFailed(_) => b"LibreKey: BLE pairing failed\r\n",
        BleControl::BondStoreFailed => b"LibreKey: BLE bond save failed\r\n",
        _ => b"",
    }
}

/// Update the LuatOS CORE-ESP32-C3 status LEDs:
/// * D4 (GPIO12): 1 Hz heartbeat — firmware is alive;
/// * D5 (GPIO13): off = idle, 2 Hz blink = advertising/discovery window,
///   solid = connected, 5 Hz blink = pairing prompt in progress.
fn update_leds(leds: &mut Esp32Leds<'_>, policy: &BleSecurityPolicy, now_ms: u64) {
    let heartbeat = librekey_board::blink_even(now_ms, 500);
    let ble = if policy.is_pairing() {
        librekey_board::blink_even(now_ms, 100)
    } else if policy.is_connected() {
        true
    } else if policy.is_discoverable(now_ms) {
        librekey_board::blink_even(now_ms, 250)
    } else {
        false
    };
    leds.set(heartbeat, ble);
}

/// Main device loop: drives `Router` over `TransportId::Ble`.
async fn device_loop(
    storage: Esp32Storage,
    platform: Esp32Platform<'static>,
    mut console: Esp32Console<'static>,
    mut leds: Esp32Leds<'static>,
) {
    let mut router = Router::new(storage, platform);
    let mut ble = NativeBle::new();
    // Headless board: Passkey Entry on the host display, code typed here.
    let mut policy = BleSecurityPolicy::new(PairingIo::KeyboardOnly);

    console.write(READY_BANNER).await;

    let mut ticker = Ticker::every(Duration::from_millis(10));
    let mut report = [0u8; REPORT_SIZE];
    let mut pkt = [0u8; REPORT_SIZE];
    let mut pending_tx: Option<[u8; REPORT_SIZE]> = None;
    let mut passkey_entry: Option<PasskeyEntry> = None;

    loop {
        ticker.next().await;
        let now = now_ms();
        router.engine_mut().platform_mut().set_time(now);

        // 0. Advance an active Passkey Entry prompt without blocking the
        //    BLE/CTAPHID loop (the BLE task waits on PASSKEY_INPUT/PAIRING_IO
        //    in parallel while console bytes arrive).
        if let Some(entry) = passkey_entry.as_mut() {
            match console.poll_passkey(entry).await {
                PasskeyPoll::Pending => {}
                PasskeyPoll::Complete(code) => {
                    ble.pairing_passkey(code);
                    passkey_entry = None;
                }
                PasskeyPoll::Cancelled => {
                    ble.pairing_io(PairingIo::Reject);
                    passkey_entry = None;
                }
            }
        }

        // 1. BLE link / pairing events → security policy → backend actions.
        loop {
            let ctrl = ble.poll_control();
            if ctrl == BleControl::None {
                break;
            }
            let text = describe_control(ctrl);
            if !text.is_empty() {
                console.write(text).await;
            }
            let action = policy.on_control(ctrl, now);
            let pairing_io = action.pairing_io;
            apply_action(&mut ble, action);
            if matches!(
                ctrl,
                BleControl::Disconnected
                    | BleControl::PairingComplete { .. }
                    | BleControl::PairingFailed(_)
            ) {
                passkey_entry = None;
            }
            if let BleControl::PairingPasskeyInput { .. } = ctrl {
                // Only prompt when the policy actually selected KeyboardOnly;
                // a locked-out / Reject policy answer was already applied.
                if pairing_io == Some(PairingIo::KeyboardOnly) {
                    passkey_entry = Some(console.begin_passkey_prompt().await);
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
            console
                .write(b"LibreKey: discovery window open for 60 s\r\n")
                .await;
        }

        // 4. Reports from the BLE backend (host MSG after the GATT layer has
        //    enforced an authenticated+encrypted link, plus the internal
        //    synthetic INIT handshake) → Router.
        while ble.poll_report(now, &mut report) {
            router.on_report(TransportId::Ble, &report, now);
        }
        router.tick(now);

        // 4b. authenticatorReset wipes the core state; clear transport-level
        //     state too (BLE bonds / active pairing) so a reset device is
        //     really reset.
        if router.engine_mut().take_reset_performed() {
            let action = policy.on_reset();
            apply_action(&mut ble, action);
            console
                .write(b"LibreKey: authenticator reset, BLE bonds cleared\r\n")
                .await;
        }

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

        // 6. Status LEDs: D4 heartbeat + D5 BLE state.
        update_leds(&mut leds, &policy, now);
    }
}

#[esp_hal::main]
async fn main(_spawner: Spawner) {
    #[cfg_attr(feature = "esp32c2", allow(unused_mut))]
    let mut clock = ClockConfig::from(CpuClock::max());
    // Keep the BLE low-power clock on the main crystal (safe with radio on).
    // ESP32-C2 derives the divider from its crystal automatically when unset.
    #[cfg(not(feature = "esp32c2"))]
    {
        clock.ble_lp_clk = Some(esp_hal::clock::ll::BleLpClkConfig::Xtal);
    }
    let peripherals = esp_hal::init(esp_hal::Config::default().with_cpu_clock(clock));

    // ~64 KiB heap for trouble-host packet pools / crypto allocations.
    esp_alloc::heap_allocator!(size: 64 * 1024);

    // --- board: storage partition + BOOT button platform + console ---------
    // The board owns FLASH, the console pins and the BOOT pin, and returns the
    // BLE controller (BT) and timer group (TIMG0) for the firmware below.
    let (board, handles) = Esp32DevkitBoard::new(peripherals)
        .expect("board init (flash with firmware/esp32/partitions.csv)");
    let BoardHandles { bt, timg0 } = handles;
    let timg0 = TimerGroup::new(timg0);
    esp_rtos::start(timg0.timer0);

    let _ = board.info();
    let BoardParts {
        storage,
        platform,
        console,
        leds,
        bond_flash,
    } = board.into_parts();

    // --- BLE controller (native backend) ------------------------------------
    let connector = BleConnector::new(
        bt,
        esp_radio::ble::Config::default().with_modem_sleep(false),
    )
    .expect("BLE controller init");
    let controller: ExternalController<_, 1> = ExternalController::new(connector);

    // Fallback static random address (two MSBs set) from the hardware RNG.
    // With a persisted local IRK the stack advertises RPAs instead; this is
    // still passed as the identity/static address baseline.
    let mut address = [0u8; 6];
    Entropy::new().fill(&mut address);
    address[0] |= 0xC0;

    let resources = RESOURCES.init(BleHostResources::new());

    join(
        async {
            let _ = ble::run(controller, resources, address, bond_flash).await;
        },
        device_loop(storage, platform, console, leds),
    )
    .await;
}
