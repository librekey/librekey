//! Native BLE backend for the ESP32 RISC-V family (FIDO CTAP2 over BLE,
//! peripheral role).
//!
//! Stack: `esp-radio`'s BLE controller (ROM blob, BLE 5.0) + `trouble-host`
//! (pure-Rust host: GATT server, L2CAP, SMP with LE Secure Connections and
//! bonding). The firmware runs under `embassy-executor` on `esp-rtos`.
//!
//! ```text
//!  host (FIDO2 BLE client)
//!    │ ATT write  fidoControlPoint (0xF1D0FFF1…)
//!    ▼
//!  FIDO frame assembler ─► CtapBleBridge ─► CTAPHID reports (RX_REPORTS) ─► Router::on_report(Ble)
//!                                                                              │
//!  host ◄─ ATT notify fidoStatus ◄─ frame splitter ◄─ CtapBleBridge ◄─ TX_REPORTS ◄─ Router::next_packet(Ble)
//! ```
//!
//! * [`NativeBle`] implements [`BleBackend`] synchronously for the main loop
//!   (static embassy channels connect it to the async BLE task).
//! * [`run`] drives the trouble-host runner and the advertising / connection
//!   state machine; it borrows the `HostResources` allocated by the caller.
//! * GATT: service `0xFFFD` with `fidoControlPoint` (write / write without
//!   response, authenticated), `fidoStatus` (notify, authenticated),
//!   `fidoControlPointLength` (read, 512) and `fidoServiceRevisionBitfield`
//!   (read/write, `0x20` = FIDO2).
//! * Security: pairing uses LE Secure Connections; the IO capability comes
//!   from the `PairingIo` answer (`KeyboardOnly` = Passkey Entry with the
//!   6-digit code supplied through [`BleBackend::pairing_passkey`],
//!   `DisplayYesNo` = Numeric Comparison confirm, `Reject` = cancel).
//!   CTAP traffic is only forwarded while the link is encrypted and
//!   authenticated (MITM protected).
//! * Advertising: off by default; the application opens a discovery window
//!   through [`BleBackend::set_discoverable`]; the BLE task advertises only
//!   while that flag is set, and stops on connection or withdrawal.
//! * Bonds live in `trouble-host`'s in-RAM bond table for now; persisting
//!   them into the flash partition is tracked as follow-up work in
//!   `docs/esp32.md`.

use core::sync::atomic::{AtomicBool, Ordering};

use embassy_futures::select::{Either, Either3, select, select3};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_sync::signal::Signal;
use trouble_host::prelude::*;

use librekey_ble::fido::{
    CONTROL_POINT_LENGTH, MAX_FRAME_LEN, MAX_MSG_REPORTS, SERVICE_REVISION_FIDO2,
};
use librekey_ble::{
    BleBackend, BleControl, BleError, CtapBleBridge, FidoFrameAssembler, FidoFrameSplitter,
    HostOutcome, PairingIo, REPORT_SIZE,
};

/// BLE local name shown during discovery and pairing (per chip).
#[cfg(feature = "esp32c2")]
pub const DEVICE_NAME: &str = "LibreKey-C2";
#[cfg(feature = "esp32c3")]
pub const DEVICE_NAME: &str = "LibreKey-C3";
#[cfg(feature = "esp32c5")]
pub const DEVICE_NAME: &str = "LibreKey-C5";
#[cfg(feature = "esp32c6")]
pub const DEVICE_NAME: &str = "LibreKey-C6";
#[cfg(feature = "esp32c61")]
pub const DEVICE_NAME: &str = "LibreKey-C61";
#[cfg(feature = "esp32h2")]
pub const DEVICE_NAME: &str = "LibreKey-H2";

/// Maximum connections supported by the host stack.
pub const CONNECTIONS_MAX: usize = 1;
/// L2CAP channels: ATT + SMP signalling.
pub const L2CAP_CHANNELS_MAX: usize = 2;

/// Size of the `fidoControlPoint` characteristic (also its advertised max write).
pub const CONTROL_POINT_MAX: usize = CONTROL_POINT_LENGTH as usize;

// ---- Sync <-> async plumbing ----------------------------------------------

/// CTAPHID reports from the BLE side to `NativeBle::poll_report`.
pub static RX_REPORTS: Channel<CriticalSectionRawMutex, [u8; REPORT_SIZE], 4> = Channel::new();
/// CTAPHID reports from `NativeBle::send_report` to the notify path.
/// Capacity covers a complete 768-byte CBOR response (<= 14 reports) plus a
/// keepalive, so `send_report` never has to drop a report.
pub static TX_REPORTS: Channel<CriticalSectionRawMutex, [u8; REPORT_SIZE], 16> = Channel::new();
/// Link / pairing status events to `NativeBle::poll_control`.
pub static CONTROLS: Channel<CriticalSectionRawMutex, BleControl, 8> = Channel::new();

static WANT_ADV: AtomicBool = AtomicBool::new(false);
static ADV_CHANGED: Signal<CriticalSectionRawMutex, ()> = Signal::new();
static PAIRING_IO: Signal<CriticalSectionRawMutex, PairingIo> = Signal::new();
static PASSKEY_INPUT: Signal<CriticalSectionRawMutex, u32> = Signal::new();
static UNBIND: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// Synchronous [`BleBackend`] for the firmware main loop.
pub struct NativeBle;

impl NativeBle {
    pub const fn new() -> Self {
        Self
    }
}

impl BleBackend for NativeBle {
    fn send_report(&mut self, report: &[u8; REPORT_SIZE]) -> Result<(), BleError> {
        TX_REPORTS.try_send(*report).map_err(|_| BleError::Busy)
    }

    fn poll_report(&mut self, _now_ms: u64, out: &mut [u8; REPORT_SIZE]) -> bool {
        match RX_REPORTS.try_receive() {
            Ok(r) => {
                *out = r;
                true
            }
            Err(_) => false,
        }
    }

    fn poll_control(&mut self) -> BleControl {
        CONTROLS.try_receive().unwrap_or(BleControl::None)
    }

    fn set_discoverable(&mut self, on: bool) {
        WANT_ADV.store(on, Ordering::Relaxed);
        ADV_CHANGED.signal(());
    }

    fn pairing_io(&mut self, io: PairingIo) {
        PAIRING_IO.signal(io);
    }

    fn pairing_passkey(&mut self, passkey: u32) {
        PASSKEY_INPUT.signal(passkey % 1_000_000);
    }

    fn unbind_all(&mut self) {
        UNBIND.signal(());
    }
}

// ---- GATT server -----------------------------------------------------------

/// CTAP2 over BLE FIDO service (`0xFFFD`) with the four FIDO characteristics.
#[gatt_service(uuid = "0000fffd-0000-1000-8000-00805f9b34fb")]
pub struct FidoService {
    /// `fidoControlPoint`: request fragments written by the host.
    #[characteristic(
        uuid = "f1d0fff1-deaa-ecee-b42f-c9ba7ed623bb",
        write,
        write_without_response,
        value = [0u8; CONTROL_POINT_MAX],
        permissions(authenticated),
    )]
    pub control_point: [u8; CONTROL_POINT_MAX],

    /// `fidoStatus`: response fragments notified to the host.
    #[characteristic(
        uuid = "f1d0fff2-deaa-ecee-b42f-c9ba7ed623bb",
        notify,
        value = [0u8; 64],
        permissions(authenticated),
    )]
    pub status: [u8; 64],

    /// `fidoControlPointLength`: max single write, u16 little-endian.
    #[characteristic(
        uuid = "f1d0fff3-deaa-ecee-b42f-c9ba7ed623bb",
        read,
        value = [0x00, 0x02],
    )]
    pub control_point_length: [u8; 2],

    /// `fidoServiceRevisionBitfield`: `0x20` selects FIDO2.
    #[characteristic(
        uuid = "f1d0fff4-deaa-ecee-b42f-c9ba7ed623bb",
        read,
        write,
        value = SERVICE_REVISION_FIDO2,
        permissions(read, write = authenticated),
    )]
    pub revision_bitfield: u8,
}

/// Complete GATT database: FIDO service (+ GAP service added by `new_with_config`).
#[gatt_server(attribute_table_size = 32, connections_max = CONNECTIONS_MAX)]
pub struct FidoServer {
    pub fido: FidoService,
}

// ---- Async BLE task --------------------------------------------------------

/// Per-connection protocol session (owned by the async BLE task).
struct BleSession {
    assembler: FidoFrameAssembler,
    bridge: CtapBleBridge,
    /// Scratch copy of a reassembled host frame (keeps the async future small).
    frame_buf: [u8; MAX_FRAME_LEN],
    /// Scratch CTAPHID reports produced for the router.
    reports: [[u8; REPORT_SIZE]; MAX_MSG_REPORTS],
}

impl BleSession {
    fn new() -> Self {
        Self {
            assembler: FidoFrameAssembler::new(),
            bridge: CtapBleBridge::new(),
            frame_buf: [0; MAX_FRAME_LEN],
            reports: [[0; REPORT_SIZE]; MAX_MSG_REPORTS],
        }
    }
}

async fn wait_until_discoverable() {
    loop {
        if WANT_ADV.load(Ordering::Relaxed) {
            return;
        }
        ADV_CHANGED.wait().await;
    }
}

async fn wait_until_not_discoverable() {
    loop {
        if !WANT_ADV.load(Ordering::Relaxed) {
            return;
        }
        ADV_CHANGED.wait().await;
    }
}

fn link_security(conn: &GattConnection<'_, '_, DefaultPacketPool>) -> (bool, bool) {
    match conn.raw().security_level() {
        Ok(level) => (level.encrypted(), level.authenticated()),
        Err(_) => (false, false),
    }
}

fn secure_link(conn: &GattConnection<'_, '_, DefaultPacketPool>) -> bool {
    // Match BleSecurityPolicy::allows_ctaphid: only a bonded, encrypted and
    // MITM-authenticated link may carry CTAP messages. A merely paired
    // (non-bonded) connection is not enough.
    let (encrypted, authenticated) = link_security(conn);
    encrypted && authenticated && conn.raw().is_bonded_peer()
}

/// Notify one complete FIDO frame, split to the negotiated ATT payload size.
async fn notify_frame(
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    status: &Characteristic<[u8; 64]>,
    cmd: u8,
    payload: &[u8],
) {
    let att_payload = conn.raw().att_mtu().saturating_sub(3) as usize;
    let max_len = core::cmp::min(att_payload, CONTROL_POINT_MAX).max(4);
    let mut chunk_buf = [0u8; CONTROL_POINT_MAX];
    let mut splitter = FidoFrameSplitter::new(cmd, payload, max_len);
    while let Some(chunk) = splitter.next_chunk(&mut chunk_buf) {
        if status.notify_raw(conn, chunk, false).await.is_err() {
            break;
        }
    }
}

/// Handle one complete host frame: forward reports to the router or send a
/// local reply (PING echo / ERROR frame).
async fn handle_host_frame(
    session: &mut BleSession,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    status: &Characteristic<[u8; 64]>,
    cmd: u8,
    len: usize,
) {
    let outcome = session
        .bridge
        .host_frame(cmd, &session.frame_buf[..len], &mut session.reports);
    match outcome {
        HostOutcome::Ignore => {}
        HostOutcome::Reply { .. } => {
            let (rcmd, payload) = session.bridge.frame();
            // Copy out of the bridge so the borrow ends before awaiting.
            let mut copy = [0u8; MAX_FRAME_LEN];
            let n = payload.len();
            copy[..n].copy_from_slice(payload);
            notify_frame(conn, status, rcmd, &copy[..n]).await;
        }
        HostOutcome::Reports(count) => {
            for report in &session.reports[..count] {
                // Main loop drains RX_REPORTS continuously; awaiting preserves
                // every report of a fragmented CBOR message.
                RX_REPORTS.send(*report).await;
            }
        }
    }
}

/// Handle a GATT write to `fidoControlPoint` (chunk already security-checked).
async fn handle_control_point_write(
    session: &mut BleSession,
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    status: &Characteristic<[u8; 64]>,
    chunk: &[u8],
) {
    let pushed = match session.assembler.push(chunk) {
        Ok(v) => v,
        Err(_) => {
            // Malformed fragment: tell the host with an ERROR frame? The FIDO
            // spec has no explicit error for a bad fragment; reset silently
            // and let the host time out / retry with a fresh init fragment.
            return;
        }
    };
    let Some((cmd, payload)) = pushed else {
        return;
    };
    let len = payload.len();
    session.frame_buf[..len].copy_from_slice(payload);
    handle_host_frame(session, conn, status, cmd, len).await;
}

/// Remove every bond known to the host stack (used by `unbind_all`).
fn clear_bonds<C: Controller>(stack: &Stack<'_, C, DefaultPacketPool>) {
    // `remove_bond_information` needs the identity; loop because the table
    // is small (bounded) and we do not know its capacity at compile time.
    for _ in 0..16 {
        let next = stack.with_bond_information(|bonds| bonds.first().map(|b| b.identity));
        match next {
            Some(identity) => {
                if stack.remove_bond_information(identity).is_err() {
                    break;
                }
            }
            None => break,
        }
    }
}

/// Run the connected state until disconnected or unbound.
async fn connected_loop<C: Controller>(
    conn: &GattConnection<'_, '_, DefaultPacketPool>,
    server: &FidoServer<'_>,
    stack: &Stack<'_, C, DefaultPacketPool>,
    session: &mut BleSession,
) -> Result<(), Error> {
    let status = server.fido.status;
    let control_point_handle = server.fido.control_point.handle;

    loop {
        match select3(conn.next(), TX_REPORTS.receive(), UNBIND.wait()).await {
            Either3::Third(()) => {
                clear_bonds(stack);
                return Ok(());
            }
            Either3::First(event) => match event {
                GattConnectionEvent::Disconnected { .. } => return Ok(()),
                GattConnectionEvent::Gatt { event } => {
                    let mut write_buf = [0u8; CONTROL_POINT_MAX];
                    let mut write_len = 0usize;
                    let mut is_control_point = false;
                    if let GattEvent::Write(ev) = &event {
                        if ev.handle() == control_point_handle {
                            ev.with_data(|offset, data| {
                                if offset == 0 && data.len() <= CONTROL_POINT_MAX {
                                    write_buf[..data.len()].copy_from_slice(data);
                                    write_len = data.len();
                                    is_control_point = true;
                                }
                            });
                        }
                    }
                    match event.accept() {
                        Ok(reply) => {
                            let _ = reply.send().await;
                        }
                        Err(_) => {
                            // Permission/security rejection at ATT level: do not
                            // process the payload.
                            is_control_point = false;
                        }
                    }
                    if is_control_point && secure_link(conn) {
                        handle_control_point_write(session, conn, &status, &write_buf[..write_len])
                            .await;
                    }
                }
                GattConnectionEvent::PassKeyInput => {
                    let _ = CONTROLS.try_send(BleControl::PairingPasskeyInput { retries: 0 });
                    match PAIRING_IO.wait().await {
                        PairingIo::KeyboardOnly => {
                            // Wait for the 6 digits, or for the application to
                            // cancel/abort the prompt (e.g. console timeout).
                            match select(PASSKEY_INPUT.wait(), PAIRING_IO.wait()).await {
                                Either::First(code) => {
                                    let _ = conn.pass_key_input(code);
                                }
                                Either::Second(_) => {
                                    let _ = conn.pass_key_cancel();
                                }
                            }
                        }
                        // Input cannot be answered with the wrong capability.
                        PairingIo::DisplayYesNo | PairingIo::Reject => {
                            let _ = conn.pass_key_cancel();
                        }
                    }
                }
                GattConnectionEvent::PassKeyConfirm(pass_key)
                | GattConnectionEvent::PassKeyDisplay(pass_key) => {
                    let _ = CONTROLS.try_send(BleControl::PairingNumericCompare {
                        code: pass_key.value(),
                    });
                    match PAIRING_IO.wait().await {
                        PairingIo::DisplayYesNo => {
                            let _ = conn.pass_key_confirm();
                        }
                        PairingIo::KeyboardOnly | PairingIo::Reject => {
                            let _ = conn.pass_key_cancel();
                        }
                    }
                }
                GattConnectionEvent::PairingComplete { bond, .. } => {
                    if bond.is_some() {
                        let _ = CONTROLS.try_send(BleControl::PairingComplete { slot: 0 });
                    }
                }
                GattConnectionEvent::PairingFailed(_) => {
                    let _ = CONTROLS.try_send(BleControl::PairingFailed(0x08));
                }
                GattConnectionEvent::Encrypted { bond, .. } => {
                    let _ = CONTROLS.try_send(BleControl::Connected {
                        bonded: bond.is_some(),
                        encrypted: true,
                    });
                }
                GattConnectionEvent::BondLost => {
                    let _ = CONTROLS.try_send(BleControl::Disconnected);
                }
                _ => {}
            },
            Either3::Second(report) => {
                if let Some((cmd, payload)) = session.bridge.device_report(&report) {
                    notify_frame(conn, &status, cmd, payload).await;
                }
            }
        }
    }
}

/// Advertising + connection state machine. Runs forever alongside the stack
/// runner (join both futures).
pub async fn peripheral_task<'values, 'server, C: Controller>(
    peripheral: &mut Peripheral<'values, C, DefaultPacketPool>,
    server: &'server FidoServer<'values>,
    stack: &Stack<'_, C, DefaultPacketPool>,
) -> Result<(), BleHostError<C::Error>> {
    let mut session = BleSession::new();
    loop {
        wait_until_discoverable().await;

        let mut adv_data = [0u8; 31];
        let len = AdStructure::encode_slice(
            &[
                AdStructure::Flags(LE_GENERAL_DISCOVERABLE | BR_EDR_NOT_SUPPORTED),
                AdStructure::IncompleteServiceUuids16(&[[0xfd, 0xff]]),
                AdStructure::CompleteLocalName(DEVICE_NAME.as_bytes()),
            ],
            &mut adv_data,
        )?;
        let advertiser = peripheral
            .advertise(
                &Default::default(),
                Advertisement::ConnectableScannableUndirected {
                    adv_data: &adv_data[..len],
                    scan_data: &[],
                },
            )
            .await?;
        let _ = CONTROLS.try_send(BleControl::Advertising(true));

        let conn = match select3(
            advertiser.accept(),
            wait_until_not_discoverable(),
            UNBIND.wait(),
        )
        .await
        {
            Either3::First(Ok(conn)) => conn,
            Either3::First(Err(e)) => return Err(e.into()),
            Either3::Second(()) => {
                // Discovery window closed: dropping the accept future drops
                // the advertiser, which stops advertising.
                continue;
            }
            Either3::Third(()) => {
                clear_bonds(stack);
                continue;
            }
        };
        let _ = CONTROLS.try_send(BleControl::Advertising(false));

        let conn = conn.with_attribute_server(server)?;

        // Flush anything stale, then start the bridge with a synthetic INIT.
        session.assembler.reset();
        while RX_REPORTS.try_receive().is_ok() {}
        while TX_REPORTS.try_receive().is_ok() {}
        let mut init = [0u8; REPORT_SIZE];
        let init_report = *session.bridge.link_up(&mut init);
        let _ = RX_REPORTS.try_send(init_report);

        let raw = conn.raw();
        let (encrypted, _) = link_security(&conn);
        let _ = CONTROLS.try_send(BleControl::Connected {
            bonded: raw.is_bonded_peer(),
            encrypted,
        });
        if !encrypted {
            // Prompt the central to pair; FIDO requires an authenticated link.
            let _ = raw.request_security();
        }

        let _ = connected_loop(&conn, server, stack, &mut session).await;

        // Connection torn down: drop partial frames and stray traffic.
        session.assembler.reset();
        session.bridge.reset();
        while RX_REPORTS.try_receive().is_ok() {}
        while TX_REPORTS.try_receive().is_ok() {}
        let _ = CONTROLS.try_send(BleControl::Disconnected);

        // If a discovery window is still open, loop around and advertise again.
    }
}

/// Run the BLE host stack: runner + peripheral state machine.
///
/// `controller` is the esp-radio BLE controller connector wrapped in
/// `ExternalController` (see `firmware/esp32`). `resources` must live as
/// long as the returned future (put it in a `StaticCell`).
pub async fn run<C>(
    controller: C,
    resources: &'static mut HostResources<DefaultPacketPool, CONNECTIONS_MAX, L2CAP_CHANNELS_MAX>,
    address: [u8; 6],
) -> Result<(), BleHostError<C::Error>>
where
    C: Controller,
{
    let stack = trouble_host::new(controller, resources)
        .set_random_address(Address::random(address))
        .set_io_capabilities(IoCapabilities::KeyboardOnly)
        .build();
    let runner = stack.runner();
    let mut peripheral = stack.peripheral();
    let server = FidoServer::new_with_config(GapConfig::Peripheral(PeripheralConfig {
        name: DEVICE_NAME,
        appearance: &appearance::UNKNOWN,
    }))
    .map_err(|_| BleHostError::BleHost(Error::InvalidValue))?;

    embassy_futures::join::join(
        async {
            let mut runner = runner;
            loop {
                // Host errors are transient (e.g. a malformed HCI event);
                // keep the stack alive.
                if runner.run().await.is_err() {
                    continue;
                }
            }
        },
        async {
            let _ = peripheral_task(&mut peripheral, &server, &stack).await;
        },
    )
    .await;
    Ok(())
}
