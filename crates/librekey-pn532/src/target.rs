//! Non-blocking PN532 target-mode driver.
//!
//! The state machine owns no timers or I/O threads: the board calls
//! [`Pn532Target::poll`] from its main loop and supplies a byte-oriented
//! transport ([`ByteIo`]) plus an [`ApduHandler`] (usually the NFC/CTAP2
//! service in `librekey-nfc`). After `TgInitAsTarget` the PN532 handles
//! ISO14443-A anticollision, RATS and ISO-DEP I-blocks itself; every
//! C-APDU arrives through `TgGetData` and is answered with `TgSetData`.

use crate::commands::{
    PARAM_ISO14443_4_PICC, RSP_SAM_CONFIGURATION, RSP_SET_PARAMETERS, RSP_TG_SET_DATA,
    TG_STATUS_NOT_READY, TG_STATUS_OK, TG_STATUS_RELEASED, get_firmware_version,
    parse_firmware_version, parse_status, parse_tg_get_data, parse_tg_init,
    sam_configuration_normal, set_parameters, tg_get_data, tg_init_as_target, tg_set_data,
};
use crate::frame::{ACK_FRAME, FrameAssembler, FrameEvent, MAX_FRAME_LEN, MAX_PAYLOAD, Pn532Error};

/// Largest R-APDU the driver stores before calling `TgSetData`. PN532's
/// target-mode data field is capped at 262 bytes; the FIDO short-APDU
/// responses handled by LibreKey are at most 258 bytes (256 data + SW).
pub const MAX_APDU: usize = 262;

const PROBE_TIMEOUT_MS: u64 = 500;
const INIT_RESPONSE_TIMEOUT_MS: u64 = 500;
const TARGET_WAIT_TIMEOUT_MS: u64 = 30_000;
const SET_DATA_TIMEOUT_MS: u64 = 2_000;
const RETRY_DELAY_MS: u64 = 300;

/// Byte-oriented transport to the PN532 (HSU UART, SPI or I2C).
pub trait ByteIo {
    /// Queue one byte for transmission without blocking. Returns `false`
    /// when the transmit buffer / FIFO is full (the caller retries later).
    fn try_write(&mut self, byte: u8) -> bool;
    /// Pop one received byte if one is available.
    fn try_read(&mut self) -> Option<u8>;
}

/// C-APDU processor invoked by [`Pn532Target`] for every `TgGetData`.
pub trait ApduHandler {
    /// The PN532 was activated by a reader (RATS received); a new field
    /// session started.
    fn on_activated(&mut self, now_ms: u64);
    /// The reader released the target (field lost / deselect) or the link
    /// had to be restarted.
    fn on_released(&mut self, now_ms: u64);
    /// Handle one C-APDU and write the complete R-APDU (data + SW1 SW2)
    /// into `out`, returning its length. Must not return 0.
    fn handle_apdu(&mut self, apdu: &[u8], out: &mut [u8], now_ms: u64) -> usize;
}

#[derive(Debug, Clone, Copy)]
enum Phase {
    StartProbe,
    WaitFw { deadline: u64 },
    StartSam,
    WaitSam { deadline: u64 },
    StartParams,
    WaitParams { deadline: u64 },
    StartTgInit,
    WaitTgInit { deadline: u64 },
    StartTgGetData,
    WaitTgGetData { deadline: u64 },
    StartTgSetData,
    WaitTgSetData { deadline: u64 },
    Backoff { until: u64 },
}

/// PN532 target-mode state machine.
pub struct Pn532Target {
    uid1t: [u8; 3],
    phase: Phase,
    tx: [u8; MAX_FRAME_LEN],
    tx_len: usize,
    tx_pos: usize,
    rx: [u8; MAX_PAYLOAD],
    assembler: FrameAssembler,
    apdu: [u8; MAX_APDU],
    apdu_len: usize,
    active: bool,
}

impl Pn532Target {
    /// Create a driver that probes/initialises the PN532 and emulates an
    /// ISO14443-4 PICC with the 3-byte NFCID1t `uid1t`.
    pub const fn new(uid1t: [u8; 3]) -> Self {
        Self {
            uid1t,
            phase: Phase::StartProbe,
            tx: [0; MAX_FRAME_LEN],
            tx_len: 0,
            tx_pos: 0,
            rx: [0; MAX_PAYLOAD],
            assembler: FrameAssembler::new(),
            apdu: [0; MAX_APDU],
            apdu_len: 0,
            active: false,
        }
    }

    /// True while the PN532 reports an activated target (field present).
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Call every few milliseconds (e.g. from USB/board main loop).
    pub fn poll(&mut self, io: &mut impl ByteIo, handler: &mut impl ApduHandler, now_ms: u64) {
        self.flush_tx(io);

        // Start the next command once the previous frame (or ACK) is out.
        if self.tx_pos == self.tx_len {
            self.advance(now_ms);
        }
        self.flush_tx(io);

        // Timeouts.
        let timed_out = match self.phase {
            Phase::WaitFw { deadline }
            | Phase::WaitSam { deadline }
            | Phase::WaitParams { deadline }
            | Phase::WaitTgInit { deadline }
            | Phase::WaitTgGetData { deadline }
            | Phase::WaitTgSetData { deadline } => now_ms >= deadline,
            _ => false,
        };
        if timed_out {
            match self.phase {
                Phase::WaitTgInit { .. } => {
                    // No phone tapped within the watchdog window: restart
                    // target activation without disturbing the host stack.
                    self.reset_tx();
                    self.phase = Phase::StartTgInit;
                }
                _ => {
                    if self.active {
                        self.reset_tx();
                        self.release(handler, now_ms);
                    } else {
                        self.restart_after_error(now_ms);
                    }
                }
            }
        }

        // Receive bytes and respond to complete frames.
        while let Some(byte) = io.try_read() {
            if let Some(event) = self.assembler.push(byte) {
                match event {
                    FrameEvent::Ack => {}
                    FrameEvent::Frame => {
                        let plen = self.assembler.payload().len();
                        if plen == 0 || plen > self.rx.len() {
                            if self.active {
                                self.queue_ack();
                                self.release(handler, now_ms);
                            } else {
                                self.restart_after_error(now_ms);
                            }
                            continue;
                        }
                        self.rx[..plen].copy_from_slice(self.assembler.payload());
                        self.handle_frame(plen, handler, now_ms);
                    }
                }
            }
        }
    }

    fn flush_tx(&mut self, io: &mut impl ByteIo) {
        while self.tx_pos < self.tx_len {
            if io.try_write(self.tx[self.tx_pos]) {
                self.tx_pos += 1;
            } else {
                break;
            }
        }
    }

    fn reset_tx(&mut self) {
        self.tx_len = 0;
        self.tx_pos = 0;
        self.assembler.reset();
    }

    fn queue_ack(&mut self) {
        self.tx[..ACK_FRAME.len()].copy_from_slice(&ACK_FRAME);
        self.tx_len = ACK_FRAME.len();
        self.tx_pos = 0;
    }

    fn begin(&mut self, result: Result<usize, Pn532Error>, next: Phase, now_ms: u64) {
        match result {
            Ok(n) => {
                self.tx_len = n;
                self.tx_pos = 0;
                self.phase = next;
            }
            Err(_) => self.restart_after_error(now_ms),
        }
    }

    fn advance(&mut self, now_ms: u64) {
        match self.phase {
            Phase::StartProbe => {
                let res = get_firmware_version(&mut self.tx);
                self.begin(
                    res,
                    Phase::WaitFw {
                        deadline: now_ms + PROBE_TIMEOUT_MS,
                    },
                    now_ms,
                );
            }
            Phase::StartSam => {
                let res = sam_configuration_normal(&mut self.tx);
                self.begin(
                    res,
                    Phase::WaitSam {
                        deadline: now_ms + INIT_RESPONSE_TIMEOUT_MS,
                    },
                    now_ms,
                );
            }
            Phase::StartParams => {
                let res = set_parameters(PARAM_ISO14443_4_PICC, &mut self.tx);
                self.begin(
                    res,
                    Phase::WaitParams {
                        deadline: now_ms + INIT_RESPONSE_TIMEOUT_MS,
                    },
                    now_ms,
                );
            }
            Phase::StartTgInit => {
                let uid = self.uid1t;
                let res = tg_init_as_target(uid, &mut self.tx);
                self.begin(
                    res,
                    Phase::WaitTgInit {
                        deadline: now_ms + TARGET_WAIT_TIMEOUT_MS,
                    },
                    now_ms,
                );
            }
            Phase::StartTgGetData => {
                let res = tg_get_data(&mut self.tx);
                self.begin(
                    res,
                    Phase::WaitTgGetData {
                        deadline: now_ms + TARGET_WAIT_TIMEOUT_MS,
                    },
                    now_ms,
                );
            }
            Phase::StartTgSetData => {
                let n = self.apdu_len;
                let res = tg_set_data(&self.apdu[..n], &mut self.tx);
                self.begin(
                    res,
                    Phase::WaitTgSetData {
                        deadline: now_ms + SET_DATA_TIMEOUT_MS,
                    },
                    now_ms,
                );
            }
            Phase::Backoff { until } if now_ms >= until => {
                self.phase = Phase::StartProbe;
            }
            _ => {}
        }
    }

    fn restart_after_error(&mut self, now_ms: u64) {
        self.active = false;
        self.reset_tx();
        self.phase = Phase::Backoff {
            until: now_ms + RETRY_DELAY_MS,
        };
    }

    /// Finish the current target session and restart `TgInitAsTarget`.
    /// Leaves the TX buffer untouched so callers can ACK the frame that
    /// reported the release before the next command is queued.
    fn release(&mut self, handler: &mut impl ApduHandler, now_ms: u64) {
        self.active = false;
        self.assembler.reset();
        handler.on_released(now_ms);
        self.phase = Phase::StartTgInit;
    }

    fn handle_frame(&mut self, plen: usize, handler: &mut impl ApduHandler, now_ms: u64) {
        match self.phase {
            Phase::WaitFw { .. } => match parse_firmware_version(&self.rx[..plen]) {
                Ok(_) => {
                    self.queue_ack();
                    self.phase = Phase::StartSam;
                }
                Err(_) => self.restart_after_error(now_ms),
            },
            Phase::WaitSam { .. } => match parse_status(&self.rx[..plen], RSP_SAM_CONFIGURATION) {
                Ok(()) => {
                    self.queue_ack();
                    self.phase = Phase::StartParams;
                }
                Err(_) => self.restart_after_error(now_ms),
            },
            Phase::WaitParams { .. } => match parse_status(&self.rx[..plen], RSP_SET_PARAMETERS) {
                Ok(()) => {
                    self.queue_ack();
                    self.phase = Phase::StartTgInit;
                }
                Err(_) => self.restart_after_error(now_ms),
            },
            Phase::WaitTgInit { .. } => match parse_tg_init(&self.rx[..plen]) {
                Ok(_) => {
                    self.queue_ack();
                    self.active = true;
                    handler.on_activated(now_ms);
                    self.phase = Phase::StartTgGetData;
                }
                Err(_) => self.restart_after_error(now_ms),
            },
            Phase::WaitTgGetData { .. } => {
                let parsed = parse_tg_get_data(&self.rx[..plen]);
                match parsed {
                    Ok(data) if data.status == TG_STATUS_OK => {
                        let data_start = plen - data.data.len();
                        let data_end = plen;
                        let n = if data_end > data_start {
                            handler.handle_apdu(
                                &self.rx[data_start..data_end],
                                &mut self.apdu,
                                now_ms,
                            )
                        } else {
                            0
                        };
                        if n == 0 || n > self.apdu.len() {
                            self.release(handler, now_ms);
                            return;
                        }
                        self.apdu_len = n;
                        self.queue_ack();
                        self.phase = Phase::StartTgSetData;
                    }
                    Ok(data)
                        if data.status == TG_STATUS_RELEASED
                            || data.status == TG_STATUS_NOT_READY =>
                    {
                        self.queue_ack();
                        self.release(handler, now_ms);
                    }
                    Ok(_) | Err(_) => {
                        self.queue_ack();
                        self.release(handler, now_ms);
                    }
                }
            }
            Phase::WaitTgSetData { .. } => match parse_status(&self.rx[..plen], RSP_TG_SET_DATA) {
                Ok(()) => {
                    self.queue_ack();
                    self.phase = Phase::StartTgGetData;
                }
                Err(Pn532Error::Status(TG_STATUS_RELEASED))
                | Err(Pn532Error::Status(TG_STATUS_NOT_READY)) => {
                    self.queue_ack();
                    self.release(handler, now_ms);
                }
                Err(_) => {
                    self.queue_ack();
                    self.release(handler, now_ms);
                }
            },
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
