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
//!   touch button (PA0) and a status LED (PC13).
//!
//! Board assumptions (edit the constants in `main` for other PCBs):
//!   * USB D+ = PA12, D- = PA11 (CH32V203 internal USB transceiver)
//!   * user-presence button on PA0, active high, internal pull-down
//!   * status LED on PC13, active low
//!   * ADC noise input on PA1 (floating pin) for the entropy pool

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
use hal::gpio::{Input, Level, Output, Pull, Speed};
use hal::usbd::Driver;
use hal::{bind_interrupts, peripherals};
use librekey_ch32v203::hw::usb as usb_ident;
use librekey_ch32v203::{Entropy, FlashStore, HwFlash};
use librekey_core::authenticator::{Activity, HID_PACKET_SIZE};
use librekey_core::router::Router;
use librekey_core::platform::{Platform, Prompt, TransportId, UserEvent};
use panic_halt as _;

bind_interrupts!(struct Irqs {
    USB_LP_CAN1_RX0 => hal::usbd::InterruptHandler<hal::peripherals::USBD>;
});

/// Board platform: entropy source + single user-presence button.
///
/// Single-button mapping (screenless board):
/// * short press -> Confirm (edge triggered, must release between presses)
/// * press held >= 1.5 s -> Deny
/// * PIN prompts are ignored until a keypad is wired (host clientPIN mode)
struct BoardPlatform<'d> {
    entropy: Entropy,
    button: Input<'d>,
    last_pressed: bool,
    deny_sent: bool,
    press_start_ms: u64,
    prompt_is_touch: bool,
}

impl Platform for BoardPlatform<'_> {
    fn fill_random(&mut self, out: &mut [u8]) {
        self.entropy.fill(out);
    }

    fn set_prompt(&mut self, prompt: Prompt<'_>) {
        self.prompt_is_touch = matches!(prompt, Prompt::Touch { .. });
        let _ = TransportId::Usb;
    }

    fn poll_user(&mut self) -> UserEvent {
        let pressed = self.button.is_high();
        let now = now_ms();
        let pressed_edge = pressed && !self.last_pressed;
        if pressed_edge {
            self.press_start_ms = now;
            self.deny_sent = false;
        }
        if !pressed {
            let was_short = self.last_pressed && !self.deny_sent;
            self.last_pressed = false;
            // Edge triggered: one press confirms exactly one operation and
            // the button has to be released before it can confirm another.
            if was_short && self.prompt_is_touch {
                return UserEvent::Confirm;
            }
            return UserEvent::None;
        }
        self.last_pressed = true;
        if self.prompt_is_touch && !self.deny_sent && now.saturating_sub(self.press_start_ms) >= 1_500 {
            self.deny_sent = true;
            return UserEvent::Deny;
        }
        UserEvent::None
    }
}

fn now_ms() -> u64 {
    Instant::now().as_millis()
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
    let platform = BoardPlatform {
        entropy: Entropy::new(&jitter),
        button: Input::new(p.PA0, Pull::Down),
        last_pressed: false,
        deny_sent: false,
        press_start_ms: 0,
        prompt_is_touch: false,
    };

    // --- credential store (top 16 KiB of flash) ----------------------------
    let flash = Flash::new_blocking(p.FLASH);
    let store = FlashStore::new(HwFlash::new(flash));
    let mut router = Router::new(store, platform);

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
        let mut ticker = Ticker::every(Duration::from_millis(5));
        let mut tx = [0u8; HID_PACKET_SIZE];
        let mut tick_count: u32 = 0;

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
                    tick_count = tick_count.wrapping_add(1);
                    // LED feedback: slow blink while waiting for touch,
                    // fast blink for WINK, off when idle.
                    match router.engine().activity(now) {
                        Activity::Idle => led.set_high(),
                        Activity::WaitingForUser => {
                            if tick_count % 8 < 4 {
                                led.set_low()
                            } else {
                                led.set_high()
                            }
                        }
                        Activity::Wink => {
                            if tick_count % 2 == 0 {
                                led.set_low()
                            } else {
                                led.set_high()
                            }
                        }
                    }
                    now
                }
            };
            let _ = now;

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