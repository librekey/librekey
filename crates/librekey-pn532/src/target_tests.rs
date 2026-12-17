extern crate std;
use super::*;
use crate::commands::*;
use crate::frame::{ACK_FRAME, encode_frame};
use std::collections::VecDeque;
use std::vec;
use std::vec::Vec;

fn pn532_frame(data: &[u8]) -> Vec<u8> {
    let data = data.strip_prefix(&[0xD5]).unwrap_or(data);
    let mut out = [0u8; MAX_FRAME_LEN];
    let n = encode_frame(data, &mut out).unwrap();
    let payload_len = data.len() + 1;
    let header = if payload_len > 255 { 8 } else { 5 };
    out[header] = 0xD5;
    let dcs = n - 2;
    let sum = out[header..dcs].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    out[dcs] = 0u8.wrapping_sub(sum);
    out[..n].to_vec()
}

struct MockIo {
    rx: VecDeque<u8>,
    tx: Vec<u8>,
    script: VecDeque<Vec<u8>>,
    host_parser: FrameAssembler,
    host_cmds: Vec<u8>,
}

impl MockIo {
    fn new(script: Vec<Vec<u8>>) -> Self {
        Self {
            rx: VecDeque::new(),
            tx: Vec::new(),
            script: script.into_iter().collect(),
            host_parser: FrameAssembler::new(),
            host_cmds: Vec::new(),
        }
    }
}

impl ByteIo for MockIo {
    fn try_write(&mut self, byte: u8) -> bool {
        self.tx.push(byte);
        if let Some(ev) = self.host_parser.push(byte)
            && ev == FrameEvent::Frame
        {
            let payload = self.host_parser.payload().to_vec();
            self.host_cmds.push(payload[1]);
            if let Some(resp) = self.script.pop_front() {
                self.rx.extend(ACK_FRAME);
                self.rx.extend(pn532_frame(&resp));
            }
        }
        true
    }
    fn try_read(&mut self) -> Option<u8> {
        self.rx.pop_front()
    }
}

struct MockHandler {
    activated: u32,
    released: u32,
    apdus: Vec<Vec<u8>>,
    reply: Vec<u8>,
}

impl MockHandler {
    fn new(reply: &[u8]) -> Self {
        Self {
            activated: 0,
            released: 0,
            apdus: Vec::new(),
            reply: reply.to_vec(),
        }
    }
}

impl ApduHandler for MockHandler {
    fn on_activated(&mut self, _now_ms: u64) {
        self.activated += 1;
    }
    fn on_released(&mut self, _now_ms: u64) {
        self.released += 1;
    }
    fn handle_apdu(&mut self, apdu: &[u8], out: &mut [u8], _now_ms: u64) -> usize {
        self.apdus.push(apdu.to_vec());
        out[..self.reply.len()].copy_from_slice(&self.reply);
        self.reply.len()
    }
}

fn host_commands(tx: &[u8]) -> (Vec<Vec<u8>>, usize) {
    let mut a = FrameAssembler::new();
    let mut out = Vec::new();
    let mut ack_count = 0;
    for &b in tx {
        if let Some(ev) = a.push(b) {
            match ev {
                FrameEvent::Ack => ack_count += 1,
                FrameEvent::Frame => out.push(a.payload()[1..].to_vec()),
            }
        }
    }
    (out, ack_count)
}

fn init_script() -> Vec<Vec<u8>> {
    vec![
        vec![0xD5, 0x03, 0x32, 0x01, 0x06, 0x07],
        vec![0xD5, 0x15, 0x00],
        vec![0xD5, 0x13, 0x00],
    ]
}

#[test]
fn full_target_handshake_and_release() {
    let mut script = init_script();
    script.push(vec![0xD5, 0x8D, 0x08, 0xE0, 0x80]); // target activated
    script.push(vec![0xD5, 0x87, 0x00, 0x00, 0xA4, 0x04, 0x00, 0x08]); // SELECT
    script.push(vec![0xD5, 0x8F, 0x00]); // set data OK
    script.push(vec![0xD5, 0x87, 0x29]); // released
    script.push(vec![0xD5, 0x8D, 0x08, 0xE0, 0x80]); // activated again after restart
    let mut io = MockIo::new(script);

    let mut target = Pn532Target::new([0x4C, 0x4B, 0x01]);
    let mut handler = MockHandler::new(&[0x90, 0x00]);
    let mut now = 0u64;
    for _ in 0..60 {
        target.poll(&mut io, &mut handler, now);
        now += 5;
    }

    let (cmds, acks) = host_commands(&io.tx);
    let codes: Vec<u8> = cmds.iter().map(|c| c[0]).collect();
    assert_eq!(
        codes,
        vec![
            CMD_GET_FIRMWARE_VERSION,
            CMD_SAM_CONFIGURATION,
            CMD_SET_PARAMETERS,
            CMD_TG_INIT_AS_TARGET,
            CMD_TG_GET_DATA,
            CMD_TG_SET_DATA,
            CMD_TG_GET_DATA,
            CMD_TG_INIT_AS_TARGET,
            CMD_TG_GET_DATA,
        ]
    );
    assert_eq!(acks, 8);
    assert_eq!(cmds[2], vec![0x12, PARAM_ISO14443_4_PICC]);
    assert_eq!(cmds[3][1], 0x05);
    assert_eq!(&cmds[3][2..8], &[0x04, 0x00, 0x4C, 0x4B, 0x01, 0x20]);
    assert_eq!(cmds[5], vec![0x8E, 0x90, 0x00]);

    assert_eq!(handler.activated, 2);
    assert_eq!(handler.released, 1);
    assert_eq!(handler.apdus, vec![vec![0x00, 0xA4, 0x04, 0x00, 0x08]]);
    assert!(target.is_active()); // re-activated by the last scripted response
}

#[test]
fn tg_set_data_release_restarts_target() {
    let mut script = init_script();
    script.push(vec![0xD5, 0x8D, 0x08, 0xE0, 0x80]);
    script.push(vec![0xD5, 0x87, 0x00, 0x00, 0xA4, 0x04, 0x00]);
    script.push(vec![0xD5, 0x8F, 0x29]);
    let mut io = MockIo::new(script);

    let mut target = Pn532Target::new([1, 2, 3]);
    let mut handler = MockHandler::new(&[0x6A, 0x82]);
    let mut now = 0u64;
    for _ in 0..50 {
        target.poll(&mut io, &mut handler, now);
        now += 5;
    }
    let (cmds, _) = host_commands(&io.tx);
    let codes: Vec<u8> = cmds.iter().map(|c| c[0]).collect();
    assert_eq!(
        codes,
        vec![
            CMD_GET_FIRMWARE_VERSION,
            CMD_SAM_CONFIGURATION,
            CMD_SET_PARAMETERS,
            CMD_TG_INIT_AS_TARGET,
            CMD_TG_GET_DATA,
            CMD_TG_SET_DATA,
            CMD_TG_INIT_AS_TARGET,
        ]
    );
    assert_eq!(handler.released, 1);
    assert!(!target.is_active());
}

#[test]
fn init_failure_backs_off_and_retries() {
    let mut io = MockIo::new(Vec::new());
    let mut target = Pn532Target::new([1, 2, 3]);
    let mut handler = MockHandler::new(&[0x90, 0x00]);
    let mut now = 0u64;
    for _ in 0..200 {
        target.poll(&mut io, &mut handler, now);
        now += 5;
    }
    let (cmds, _) = host_commands(&io.tx);
    let probes = cmds
        .iter()
        .filter(|c| c[0] == CMD_GET_FIRMWARE_VERSION)
        .count();
    assert!(probes >= 2, "expected probe retries, got {probes}");
}

#[test]
fn apdu_longer_than_short_frame_uses_extended_set_data() {
    let mut script = init_script();
    script.push(vec![0xD5, 0x8D, 0x08, 0xE0, 0x80]);
    script.push(vec![0xD5, 0x87, 0x00, 0x00, 0xA4, 0x04, 0x00]);
    script.push(vec![0xD5, 0x8F, 0x00]);
    let mut io = MockIo::new(script);
    let mut target = Pn532Target::new([1, 2, 3]);
    let long_reply = vec![0xAB; 258];
    let mut handler = MockHandler::new(&long_reply);
    let mut now = 0u64;
    for _ in 0..40 {
        target.poll(&mut io, &mut handler, now);
        now += 5;
    }
    let (cmds, _) = host_commands(&io.tx);
    let set = cmds
        .iter()
        .find(|c| c[0] == CMD_TG_SET_DATA)
        .expect("TgSetData sent");
    assert_eq!(set.len(), 1 + 258);
    assert_eq!(&set[1..], &long_reply[..]);
}
