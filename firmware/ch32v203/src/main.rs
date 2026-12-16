//! LibreKey passkey authenticator firmware for the WCH CH32V203.
//!
//! Architecture:
//!
//! * `librekey-core` implements CTAPHID + CTAP2 (getInfo, makeCredential,
//!   getAssertion, clientPIN 1/2, reset, credProtect). It is hardware agnostic.
//! * `librekey-ch32v203` provides the flash credential store (power-loss safe,
//!   append-only snapshots at the top of flash) and the entropy source.
//! * This crate wires them to the chip: USB HID (FIDO usage page 0xF1D0),
//!   a 5 ms ticker driving user-presence polling / keepalives / timeouts, a
//!   4x3 matrix keypad, an SSD1306 OLED (I2C1) and a status LED (PC13).
//!   Board UI logic lives in `board.rs` (state) and `librekey-ui` (pure logic).
//!
//! Board references (`docs/ch32v203.md`):
//!   * USB D+ = PA12, D- = PA11 (CH32V203 internal USB transceiver)
//!   * confirm button PA0 (active high, pull-down), cancel button PA2
//!   * 4x3 keypad: rows PC0..PC3, columns PC4..PC6 (pull-up inputs)
//!   * SSD1306 OLED: SCL = PB8, SDA = PB9 (I2C1 remap 1), address 0x3C
//!   * status LED on PC13, active low
//!   * ADC noise input on PA1 (floating pin) for the entropy pool
//!
//! The firmware enables the onboard PIN mode (`set_uv_mode(true)`) at boot,
//! so `uv:true` requests prompt on the OLED/keypad instead of the host.

#![no_std]
#![no_main]

use ch32_hal as hal;
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::{Either, select};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Instant, Ticker};
use embassy_usb::class::hid::device::{
    Config as HidConfig, HidReaderWriter, ReadError, State as HidState,
};
use embassy_usb::class::hid::{HidBootProtocol, HidSubclass};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config as UsbConfig};
use hal::adc::{Adc, Pga, SampleTime};
use hal::flash::Flash;
use hal::gpio::{Level, Output, Speed};
use hal::usbd::Driver;
use hal::{bind_interrupts, peripherals};
use librekey_ch32v203::hw::usb as usb_ident;
use librekey_ch32v203::{Entropy, FlashStore, HwFlash};
use librekey_core::authenticator::{Activity, HID_PACKET_SIZE};
use librekey_core::error::CtapError;
use librekey_core::platform::TransportId;
use librekey_core::router::Router;
use librekey_ui::{DisplayBuffer, MenuAction};
use panic_halt as _;

mod board;
use board::{now_ms, BoardPlatform, KeypadHw, MsgTag, Ssd1306};

bind_interrupts!(struct Irqs {
    USB_LP_CAN1_RX0 => hal::usbd::InterruptHandler<hal::peripherals::USBD>;
});

fn error_tag(e: CtapError) -> MsgTag {
    match e {
        CtapError::PinBlocked => MsgTag::PinBlocked,
        CtapError::PinNotSet => MsgTag::PinNotSet,
        CtapError::OperationPending => MsgTag::Busy,
        _ => MsgTag::PinFailed,
    }
}

/// Gather boot-time entropy from ADC noise on a floating pin (PA1) and
/// timer/loop timing jitter. The CH32V203 has no hardware TRNG, so the UID
/// plus this jitter seed the SHA-256 DRBG in `Entropy`.
fn gather_boot_jitter(
    adc1: hal::Peri<'_, peripherals::ADC1>,
    mut noise_pin: hal::Peri<'_, peripherals::PA1>,
    out: &mut [u8],
) {
    let mut adc = Adc::new(adc1, Default::default());
    let mut acc: u64 = 0x9E37_79B9_7F4A_7C15;
    for (i, slot) in out.iter_mut().enumerate() {
        let mut mix: u64 = 0;
        for k in 0..8u64 {
            let v = adc.convert(&mut noise_pin, SampleTime::CYCLES239_5, Pga::X1) as u64;
            let t = Instant::now().as_ticks();
            // Vary the amount of work so the timer sampling point drifts.
            let mut z = k.wrapping_mul(31).wrapping_add(i as u64 * 17 + 3);
            let iters = (i as u64 * 7 + k * 3 + 1) % 61;
            for _ in 0..iters {
                z = z.wrapping_mul(6364136223846793005).wrapping_add(v);
                core::hint::black_box(z);
            }
            mix ^= v.rotate_left((k * 7) as u32 % 64)
                ^ t.rotate_left((k * 13 + 5) as u32 % 64)
                ^ z;
        }
        acc = acc.wrapping_mul(6364136223846793005).wrapping_add(mix);
        *slot = (acc >> 32) as u8;
    }
}

#[embassy_executor::main(entry = "qingke_rt::entry")]
async fn main(_spawner: Spawner) {
    let mut cfg = hal::Config::default();
    // 96 MHz from the internal HSI keeps flash access below its write/erase
    // limit; USB gets 48 MHz from PLL/2.
    cfg.rcc = hal::rcc::Config::SYSCLK_FREQ_96MHZ_HSI;
    let p = hal::init(cfg);

    // --- entropy + platform ------------------------------------------------
    let mut jitter = [0u8; 32];
    gather_boot_jitter(p.ADC1, p.PA1, &mut jitter);
    let rows = (p.PC0, p.PC1, p.PC2, p.PC3);
    let cols = (p.PC4, p.PC5, p.PC6);
    let confirm_pin = p.PA0;
    let cancel_pin = p.PA2;
    let oled = (p.I2C1, p.PB8, p.PB9);

    // --- credential store (top 16 KiB of flash) ----------------------------
    let flash = Flash::new_blocking(p.FLASH);
    let store = FlashStore::new(HwFlash::new(flash));

    // --- status LED (PC13, active low) -------------------------------------
    let mut led = Output::new(p.PC13, Level::High, Speed::Low);

    // --- USB HID (CTAPHID) --------------------------------------------------
    let driver = Driver::new(p.USBD, Irqs, p.PA12, p.PA11);
    let mut usb_cfg = UsbConfig::new(usb_ident::VID, usb_ident::PID);
    usb_cfg.manufacturer = Some(usb_ident::MANUFACTURER);
    usb_cfg.product = Some(usb_ident::PRODUCT);
    usb_cfg.max_power = usb_ident::MAX_POWER_MA;
    usb_cfg.max_packet_size_0 = 64;
    usb_cfg.device_class = 0x00;
    usb_cfg.device_sub_class = 0x00;
    usb_cfg.device_protocol = 0x00;
    usb_cfg.composite_with_iads = false;

    let mut config_descriptor = [0u8; 256];
    let mut bos_descriptor = [0u8; 256];
    let mut control_buf = [0u8; 64];
    let mut hid_state = HidState::new();

    let mut builder = Builder::new(
        driver,
        usb_cfg,
        &mut config_descriptor,
        &mut bos_descriptor,
        &mut [],
        &mut control_buf,
    );

    let hid_config = HidConfig {
        report_descriptor: usb_ident::HID_REPORT_DESCRIPTOR,
        request_handler: None,
        poll_ms: 1,
        max_packet_size: 64,
        hid_subclass: HidSubclass::No,
        hid_boot_protocol: HidBootProtocol::None,
    };

    let (mut hid_reader, mut hid_writer) =
        HidReaderWriter::<_, HID_PACKET_SIZE, HID_PACKET_SIZE>::new(&mut builder, &mut hid_state, hid_config)
            .split();
    let mut usb = builder.build();
    let usb_fut = usb.run();

    // Host -> device packets are handed from the reader task to the device
    // task through a small queue so the reader future is never cancelled
    // mid-transfer (embassy-usb HID reads are not cancel safe).
    let packets: Channel<CriticalSectionRawMutex, [u8; HID_PACKET_SIZE], 4> = Channel::new();
    let packet_sender = packets.sender();
    let packet_receiver = packets.receiver();

    let reader_fut = async move {
        let mut buf = [0u8; HID_PACKET_SIZE];
        loop {
            match hid_reader.read(&mut buf).await {
                Ok(len) => {
                    let mut pkt = [0u8; HID_PACKET_SIZE];
                    let n = core::cmp::min(len, HID_PACKET_SIZE);
                    pkt[..n].copy_from_slice(&buf[..n]);
                    let _ = packet_sender.try_send(pkt);
                }
                Err(ReadError::Disabled) => hid_reader.ready().await,
                Err(ReadError::BufferOverflow) => {}
                Err(ReadError::Sync(_)) => {}
            }
        }
    };

    let device_fut = async move {
        // Build the platform, router and OLED state *inside* this future so
        // the ~11 KiB router + 2 KiB framebuffers live in the task pool once.
        let keypad = KeypadHw::new(rows.0, rows.1, rows.2, rows.3, cols.0, cols.1, cols.2);
        let platform = BoardPlatform::new(Entropy::new(&jitter), confirm_pin, cancel_pin, keypad);
        let mut router = Router::new(store, platform);
        // Reference board has a keypad + OLED: use the onboard PIN (internal
        // UV) as the default user-verification method (persisted in LKS2).
        let _ = router.engine_mut().set_uv_mode(true);

        let mut display = Ssd1306::new(oled.0, oled.1, oled.2);
        let mut fb = DisplayBuffer::new();
        let mut pending_draw = false;
        let mut retry_at: u64 = 0;
        {
            let now = now_ms();
            router.engine().platform_ref().render(&mut fb, now);
            if display.flush(&fb).is_err() {
                pending_draw = true;
                retry_at = now + 1_000;
            }
        }
        let mut drawn_generation = router.engine().platform_ref().ui_generation();

        let mut ticker = Ticker::every(Duration::from_millis(5));
        let mut tx = [0u8; HID_PACKET_SIZE];

        loop {
            // Wait for a host packet or the next tick.
            let now = match select(packet_receiver.receive(), ticker.next()).await {
                Either::First(pkt) => {
                    let now = now_ms();
                    router.on_report(TransportId::Usb, &pkt, now);
                    now
                }
                Either::Second(()) => {
                    let now = now_ms();
                    router.tick(now);
                    now
                }
            };

            // Local "change PIN" workflow finished? Show the outcome.
            if let Some(res) = router.engine_mut().take_change_pin_result() {
                let tag = match res {
                    Ok(()) => MsgTag::PinUpdated,
                    Err(e) => error_tag(e),
                };
                router.engine_mut().platform_mut().show_message(tag, now);
            }

            // Settings-menu commands.
            let action = router.engine_mut().platform_mut().take_menu_action();
            match action {
                Some(MenuAction::ChangePin) => {
                    if let Err(e) = router.engine_mut().start_change_pin(now) {
                        router.engine_mut().platform_mut().show_message(error_tag(e), now);
                    }
                }
                Some(MenuAction::UnpairBle) => {
                    // No BLE backend is wired on CH32V203 yet; report it
                    // instead of silently doing nothing.
                    router.engine_mut().platform_mut().show_message(MsgTag::NoBle, now);
                }
                _ => {}
            }

            // LED pattern: WINK overrides, otherwise follow UiModel's LedMode.
            let view = router.engine().platform_ref().ui_view();
            let on = if router.engine().activity(now) == Activity::Wink {
                (now / 80) % 2 == 0
            } else {
                match view.led {
                    librekey_core::ui::LedMode::Off => false,
                    librekey_core::ui::LedMode::Solid => true,
                    librekey_core::ui::LedMode::SlowBlink => (now / 400) % 2 == 0,
                    librekey_core::ui::LedMode::FastBlink => (now / 120) % 2 == 0,
                }
            };
            if on {
                led.set_low();
            } else {
                led.set_high();
            }

            // Redraw the OLED only when the UI state changed (or a failed
            // flush is due for retry).
            let generation = router.engine().platform_ref().ui_generation();
            if generation != drawn_generation || (pending_draw && now >= retry_at) {
                router.engine().platform_ref().render(&mut fb, now);
                match display.flush(&fb) {
                    Ok(()) => pending_draw = false,
                    Err(_) => {
                        pending_draw = true;
                        retry_at = now.saturating_add(1_000);
                    }
                }
                drawn_generation = generation;
            }

            // Drain every queued CTAPHID response packet before reading the
            // next host packet.
            while router.next_packet(TransportId::Usb, &mut tx) {
                match hid_writer.write(&tx).await {
                    Ok(()) => {}
                    Err(EndpointError::Disabled) => {
                        hid_writer.ready().await;
                        break;
                    }
                    Err(EndpointError::BufferOverflow) => break,
                }
            }
        }
    };

    join(usb_fut, join(reader_fut, device_fut)).await;
}