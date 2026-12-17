//! PN532 host frame codec (HSU / SPI / I2C byte stream).

/// Maximum payload length (TFI + data) of a PN532 information frame.
pub const MAX_PAYLOAD: usize = 265;
/// Worst-case encoded frame: extended header (8) + payload (265) + DCS +
/// postamble.
pub const MAX_FRAME_LEN: usize = 8 + MAX_PAYLOAD + 2;
/// Fixed ACK frame sent by both host and PN532 after a valid frame.
pub const ACK_FRAME: [u8; 6] = [0x00, 0x00, 0xFF, 0x00, 0xFF, 0x00];

/// Errors from PN532 frame framing and response parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pn532Error {
    /// Output buffer is too small for the encoded frame.
    BufferTooSmall,
    /// Command payload exceeds the PN532 maximum frame size.
    FrameTooLong,
    /// Response payload was too short or had an unexpected TFI/command.
    BadResponse,
    /// PN532 returned a non-zero status byte.
    Status(u8),
    /// A callback/transport error.
    Protocol,
}

/// Encode one information frame carrying `data` (command byte + parameters);
/// the host TFI (`0xD4`) is prepended. Uses the extended frame format when
/// TFI + data exceeds 255 bytes.
pub fn encode_frame(data: &[u8], out: &mut [u8]) -> Result<usize, Pn532Error> {
    if data.is_empty() {
        return Err(Pn532Error::Protocol);
    }
    let payload_len = data.len() + 1;
    if payload_len > MAX_PAYLOAD {
        return Err(Pn532Error::FrameTooLong);
    }
    let extended = payload_len > 255;
    let header = if extended { 8 } else { 5 };
    let total = header + payload_len + 2;
    if out.len() < total {
        return Err(Pn532Error::BufferTooSmall);
    }
    let mut i = 0usize;
    out[i] = 0x00;
    out[i + 1] = 0x00;
    out[i + 2] = 0xFF;
    i += 3;
    if extended {
        out[i] = 0xFF;
        out[i + 1] = 0xFF;
        i += 2;
        let hi = (payload_len >> 8) as u8;
        let lo = payload_len as u8;
        out[i] = hi;
        out[i + 1] = lo;
        out[i + 2] = 0u8.wrapping_sub(hi).wrapping_sub(lo);
        i += 3;
    } else {
        let len = payload_len as u8;
        out[i] = len;
        out[i + 1] = 0u8.wrapping_sub(len);
        i += 2;
    }
    // TFI + command data
    out[i] = 0xD4;
    i += 1;
    out[i..i + data.len()].copy_from_slice(data);
    i += data.len();
    let sum = out[header..i]
        .iter()
        .fold(0u8, |acc, &b| acc.wrapping_add(b));
    out[i] = 0u8.wrapping_sub(sum);
    i += 1;
    out[i] = 0x00;
    i += 1;
    Ok(i)
}

/// Result of feeding one byte into [`FrameAssembler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameEvent {
    /// Complete ACK/NACK exchange frame (`00 00 FF 00 FF 00`).
    Ack,
    /// Complete information frame; read it with [`FrameAssembler::payload`].
    Frame,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Sync,
    OneZero,
    TwoZero,
    Len,
    AckLcs,
    AckTail,
    ExtFlag,
    ExtHi,
    ExtLo,
    ExtLcs,
    NormalLcs,
    Data,
    Dcs,
}

/// Incremental PN532 frame parser. Tolerates leading garbage, extra zero
/// bytes between frames and the optional postamble.
pub struct FrameAssembler {
    stage: Stage,
    buf: [u8; MAX_PAYLOAD],
    payload_len: usize,
    filled: usize,
    len_tmp: usize,
    sum: u8,
}

impl FrameAssembler {
    pub const fn new() -> Self {
        Self {
            stage: Stage::Sync,
            buf: [0; MAX_PAYLOAD],
            payload_len: 0,
            filled: 0,
            len_tmp: 0,
            sum: 0,
        }
    }

    /// Discard any partial frame and return to sync.
    pub fn reset(&mut self) {
        self.stage = Stage::Sync;
        self.payload_len = 0;
        self.filled = 0;
        self.len_tmp = 0;
        self.sum = 0;
    }

    /// Payload (TFI + data) of the last completed information frame.
    pub fn payload(&self) -> &[u8] {
        &self.buf[..self.payload_len]
    }

    /// Feed one byte. Returns an event when a frame completes.
    pub fn push(&mut self, byte: u8) -> Option<FrameEvent> {
        match self.stage {
            Stage::Sync => {
                if byte == 0x00 {
                    self.stage = Stage::OneZero;
                }
            }
            Stage::OneZero => {
                if byte == 0x00 {
                    self.stage = Stage::TwoZero;
                } else {
                    self.resync(byte);
                }
            }
            Stage::TwoZero => {
                if byte == 0xFF {
                    self.stage = Stage::Len;
                } else if byte == 0x00 {
                    // stay: handles postamble + preamble zero runs
                } else {
                    self.stage = Stage::Sync;
                }
            }
            Stage::Len => match byte {
                0x00 => {
                    self.payload_len = 0;
                    self.stage = Stage::AckLcs;
                }
                0xFF => {
                    self.stage = Stage::ExtFlag;
                }
                n => {
                    self.len_tmp = n as usize;
                    self.stage = Stage::NormalLcs;
                }
            },
            Stage::NormalLcs => {
                if (self.len_tmp as u8).wrapping_add(byte) != 0 {
                    self.resync(byte);
                } else {
                    self.payload_len = self.len_tmp;
                    self.filled = 0;
                    self.sum = 0;
                    self.stage = Stage::Data;
                    if self.payload_len == 0 {
                        self.stage = Stage::Dcs;
                    }
                }
            }
            Stage::AckLcs => {
                if byte == 0xFF {
                    self.stage = Stage::AckTail;
                } else {
                    self.resync(byte);
                }
            }
            Stage::AckTail => {
                if byte == 0x00 {
                    self.stage = Stage::Sync;
                    return Some(FrameEvent::Ack);
                }
                self.resync(byte);
            }
            Stage::ExtFlag => {
                if byte == 0xFF {
                    self.stage = Stage::ExtHi;
                } else {
                    self.resync(byte);
                }
            }
            Stage::ExtHi => {
                self.len_tmp = (byte as usize) << 8;
                self.stage = Stage::ExtLo;
            }
            Stage::ExtLo => {
                self.len_tmp |= byte as usize;
                self.stage = Stage::ExtLcs;
            }
            Stage::ExtLcs => {
                if (self.len_tmp as u16).to_le_bytes()[0]
                    .wrapping_add((self.len_tmp >> 8) as u8)
                    .wrapping_add(byte)
                    != 0
                {
                    self.resync(byte);
                } else if self.len_tmp == 0 || self.len_tmp > MAX_PAYLOAD {
                    self.stage = Stage::Sync;
                } else {
                    self.payload_len = self.len_tmp;
                    self.filled = 0;
                    self.sum = 0;
                    self.stage = Stage::Data;
                }
            }
            Stage::Data => {
                self.buf[self.filled] = byte;
                self.filled += 1;
                self.sum = self.sum.wrapping_add(byte);
                if self.filled >= self.payload_len {
                    self.stage = Stage::Dcs;
                }
            }
            Stage::Dcs => {
                if self.sum.wrapping_add(byte) == 0 {
                    self.stage = Stage::Sync;
                    return Some(FrameEvent::Frame);
                }
                self.resync(byte);
            }
        }
        None
    }

    fn resync(&mut self, byte: u8) {
        self.stage = if byte == 0x00 {
            Stage::OneZero
        } else {
            Stage::Sync
        };
    }
}

impl Default for FrameAssembler {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
