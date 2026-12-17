//! ISO 7816-4 APDU parsing/encoding and CTAP2-over-NFC constants.
//!
//! See CTAP 2.2 §11.3 (ISO7816, ISO14443 and NFC).

/// FIDO2 applet AID: RID `0xA000000647` + PIX `0x2F0001`.
pub const AID: [u8; 8] = [0xA0, 0x00, 0x00, 0x06, 0x47, 0x2F, 0x00, 0x01];

/// Version string a CTAP2-only authenticator returns from applet selection.
pub const VERSION_FIDO_2_0: &[u8] = b"FIDO_2_0";
/// Version string a dual CTAP1/U2F + CTAP2 authenticator returns.
pub const VERSION_U2F_V2: &[u8] = b"U2F_V2";

/// ISO 7816-4 class byte.
pub const CLA_ISO: u8 = 0x00;
/// Proprietary class byte used by NFCCTAP commands.
pub const CLA_PROPRIETARY: u8 = 0x80;
/// Proprietary class byte with the ISO 7816-4 command-chaining bit (0x10).
pub const CLA_CHAINING: u8 = 0x90;

/// `NFCCTAP_MSG` instruction.
pub const INS_NFCCTAP_MSG: u8 = 0x10;
/// `NFCCTAP_GETRESPONSE` instruction.
pub const INS_NFCCTAP_GETRESPONSE: u8 = 0x11;
/// `NFCCTAP_CONTROL` instruction.
pub const INS_NFCCTAP_CONTROL: u8 = 0x12;
/// ISO 7816-4 `SELECT` instruction.
pub const INS_SELECT: u8 = 0xA4;
/// ISO 7816-4 `GET RESPONSE` instruction.
pub const INS_GET_RESPONSE: u8 = 0xC0;

/// `SELECT` P1: select by DF name.
pub const P1_SELECT_BY_DF_NAME: u8 = 0x04;
/// `NFCCTAP_MSG` P1 bit: the client supports `NFCCTAP_GETRESPONSE` / `9100`.
pub const P1_GETRESPONSE_SUPPORTED: u8 = 0x80;
/// Remaining `NFCCTAP_MSG` P1 bits are RFU and must be zero.
pub const P1_CTAP_MSG_MASK: u8 = 0x7F;
/// `NFCCTAP_CONTROL` P1: end the current CTAP message and deselect the applet.
pub const P1_END_CTAP_MSG: u8 = 0x01;

/// Status word: success.
pub const SW_OK: u16 = 0x9000;
/// Status word: status update (poll with `NFCCTAP_GETRESPONSE`).
pub const SW_STATUS_UPDATE: u16 = 0x9100;
/// Status word: wrong length.
pub const SW_WRONG_LENGTH: u16 = 0x6700;
/// Status word: conditions of use not satisfied.
pub const SW_CONDITIONS_NOT_SATISFIED: u16 = 0x6985;
/// Status word: wrong data.
pub const SW_WRONG_DATA: u16 = 0x6A80;
/// Status word: file or application not found.
pub const SW_FILE_NOT_FOUND: u16 = 0x6A82;
/// Status word: wrong P1/P2.
pub const SW_WRONG_P1P2: u16 = 0x6A86;
/// Status word: instruction not supported.
pub const SW_INS_NOT_SUPPORTED: u16 = 0x6D00;
/// Status word: class not supported.
pub const SW_CLA_NOT_SUPPORTED: u16 = 0x6E00;
/// Status word: internal error.
pub const SW_INTERNAL_ERROR: u16 = 0x6F00;
/// SW1 of "more data available": `SW = 0x61XX`.
pub const SW1_MORE_DATA: u8 = 0x61;

/// Maximum data bytes in a short command APDU.
pub const SHORT_MAX_DATA: usize = 255;
/// Maximum data bytes in a short response APDU.
pub const SHORT_MAX_RESPONSE: usize = 256;
/// Maximum data bytes in an extended command APDU.
pub const EXTENDED_MAX_DATA: usize = 65_535;
/// Maximum data bytes in an extended response APDU.
pub const EXTENDED_MAX_RESPONSE: usize = 65_536;
/// Payload bytes per `CLA=0x90` chained APDU emitted by [`crate::client::NfcClient`].
pub const CHAIN_CHUNK: usize = 240;

/// Errors from raw APDU parsing/encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApduError {
    /// Fewer than four header bytes (or a truncated extended header).
    Truncated,
    /// Lc does not match the available bytes.
    WrongLength,
    /// Output buffer is too small.
    BufferTooSmall,
    /// Data does not fit the requested encoding.
    TooLong,
}

/// A parsed command APDU (ISO 7816-4 short or extended encoding).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandApdu<'a> {
    pub cla: u8,
    pub ins: u8,
    pub p1: u8,
    pub p2: u8,
    pub data: &'a [u8],
    /// `Le` normalized to positive byte counts: `0x00` short becomes 256,
    /// extended `0x0000` becomes 65536. `None` when no `Le` byte is present.
    pub le: Option<u32>,
    /// True when the APDU used the extended-length encoding (leading `0x00`).
    pub extended: bool,
}

#[inline]
fn le_short(b: u8) -> u32 {
    if b == 0 { 256 } else { u32::from(b) }
}

#[inline]
fn le_extended(v: u16) -> u32 {
    if v == 0 { 65_536 } else { u32::from(v) }
}

/// Parse a command APDU in short or extended ISO 7816-4 encoding.
///
/// Supports cases 1, 2 (short and extended), 3 and 4 (short and extended).
/// Extended case 2 is recognized when exactly three body bytes follow the
/// header (`00 Le1 Le2`); all NFCCTAP commands carry data, so this does not
/// conflict with the extended case 3/4 layout.
pub fn parse_command(buf: &[u8]) -> Result<CommandApdu<'_>, ApduError> {
    if buf.len() < 4 {
        return Err(ApduError::Truncated);
    }
    let (cla, ins, p1, p2) = (buf[0], buf[1], buf[2], buf[3]);
    let body = &buf[4..];

    // Case 1: header only.
    if body.is_empty() {
        return Ok(CommandApdu {
            cla,
            ins,
            p1,
            p2,
            data: &[],
            le: None,
            extended: false,
        });
    }

    // Case 2S: header + Le.
    if body.len() == 1 {
        return Ok(CommandApdu {
            cla,
            ins,
            p1,
            p2,
            data: &[],
            le: Some(le_short(body[0])),
            extended: false,
        });
    }

    if body[0] == 0x00 {
        // Extended length encoding: 00 Lc1 Lc2 | 00 Le1 Le2 ...
        if body.len() == 3 {
            // Case 2E: 00 Le1 Le2 (no data).
            let le = u16::from_be_bytes([body[1], body[2]]);
            return Ok(CommandApdu {
                cla,
                ins,
                p1,
                p2,
                data: &[],
                le: Some(le_extended(le)),
                extended: true,
            });
        }
        if body.len() < 4 {
            return Err(ApduError::Truncated);
        }
        let lc = u16::from_be_bytes([body[1], body[2]]) as usize;
        if lc == 0 {
            // Case 4E with empty data: 00 00 00 Le1 Le2.
            if body.len() != 5 {
                return Err(ApduError::WrongLength);
            }
            let le = u16::from_be_bytes([body[3], body[4]]);
            return Ok(CommandApdu {
                cla,
                ins,
                p1,
                p2,
                data: &[],
                le: Some(le_extended(le)),
                extended: true,
            });
        }
        let rest = &body[3..];
        if rest.len() == lc {
            Ok(CommandApdu {
                cla,
                ins,
                p1,
                p2,
                data: rest,
                le: None,
                extended: true,
            })
        } else if rest.len() == lc + 2 {
            let le = u16::from_be_bytes([rest[lc], rest[lc + 1]]);
            Ok(CommandApdu {
                cla,
                ins,
                p1,
                p2,
                data: &rest[..lc],
                le: Some(le_extended(le)),
                extended: true,
            })
        } else {
            Err(ApduError::WrongLength)
        }
    } else {
        // Short case 3S / 4S: Lc in 1..=255.
        let lc = body[0] as usize;
        let rest = &body[1..];
        if rest.len() == lc {
            Ok(CommandApdu {
                cla,
                ins,
                p1,
                p2,
                data: rest,
                le: None,
                extended: false,
            })
        } else if rest.len() == lc + 1 {
            Ok(CommandApdu {
                cla,
                ins,
                p1,
                p2,
                data: &rest[..lc],
                le: Some(le_short(rest[lc])),
                extended: false,
            })
        } else {
            Err(ApduError::WrongLength)
        }
    }
}

/// Status word for response chaining with `remaining` bytes left after the
/// current chunk: `SW1=0x61`, `SW2=remaining` or `0x00` when > 255.
#[inline]
pub fn sw_more_data(remaining: usize) -> u16 {
    let low = if remaining > 255 {
        0x00
    } else {
        remaining as u8
    };
    0x6100 | u16::from(low)
}

/// Write `data || SW1 SW2` into `out` and return the encoded length.
pub fn encode_response(data: &[u8], sw: u16, out: &mut [u8]) -> Result<usize, ApduError> {
    let n = data.len() + 2;
    if out.len() < n {
        return Err(ApduError::BufferTooSmall);
    }
    out[..data.len()].copy_from_slice(data);
    out[data.len()..n].copy_from_slice(&sw.to_be_bytes());
    Ok(n)
}

/// Encode `SELECT` with an explicit DF name (short APDU, `Le=0`).
pub fn encode_select_aid(aid: &[u8], out: &mut [u8]) -> Result<usize, ApduError> {
    if aid.is_empty() || aid.len() > SHORT_MAX_DATA {
        return Err(ApduError::TooLong);
    }
    let n = 5 + aid.len() + 1;
    if out.len() < n {
        return Err(ApduError::BufferTooSmall);
    }
    out[0] = CLA_ISO;
    out[1] = INS_SELECT;
    out[2] = P1_SELECT_BY_DF_NAME;
    out[3] = 0x00;
    out[4] = aid.len() as u8;
    out[5..5 + aid.len()].copy_from_slice(aid);
    out[5 + aid.len()] = 0x00;
    Ok(n)
}

/// Encode the FIDO2 applet `SELECT` (`00 A4 04 00 08 <AID> 00`).
pub fn encode_select(out: &mut [u8]) -> Result<usize, ApduError> {
    encode_select_aid(&AID, out)
}

/// Encode `NFCCTAP_CONTROL END CTAP_MSG`: `80 12 01 00`.
pub fn encode_deselect(out: &mut [u8]) -> Result<usize, ApduError> {
    if out.len() < 4 {
        return Err(ApduError::BufferTooSmall);
    }
    out[..4].copy_from_slice(&[CLA_PROPRIETARY, INS_NFCCTAP_CONTROL, P1_END_CTAP_MSG, 0x00]);
    Ok(4)
}

/// Encode `NFCCTAP_MSG` in short APDU encoding (single APDU, `Le=0` -> 256).
pub fn encode_msg_short(payload: &[u8], p1: u8, out: &mut [u8]) -> Result<usize, ApduError> {
    if payload.is_empty() || payload.len() > SHORT_MAX_DATA {
        return Err(ApduError::TooLong);
    }
    let n = 6 + payload.len();
    if out.len() < n {
        return Err(ApduError::BufferTooSmall);
    }
    out[0] = CLA_PROPRIETARY;
    out[1] = INS_NFCCTAP_MSG;
    out[2] = p1;
    out[3] = 0x00;
    out[4] = payload.len() as u8;
    out[5..5 + payload.len()].copy_from_slice(payload);
    out[5 + payload.len()] = 0x00;
    Ok(n)
}

/// Encode `NFCCTAP_MSG` in extended APDU encoding (`Lc` 16-bit, `Le=0` ->
/// 65536).
pub fn encode_msg_extended(payload: &[u8], p1: u8, out: &mut [u8]) -> Result<usize, ApduError> {
    if payload.is_empty() || payload.len() > EXTENDED_MAX_DATA {
        return Err(ApduError::TooLong);
    }
    let n = 9 + payload.len();
    if out.len() < n {
        return Err(ApduError::BufferTooSmall);
    }
    let lc = payload.len() as u16;
    out[0] = CLA_PROPRIETARY;
    out[1] = INS_NFCCTAP_MSG;
    out[2] = p1;
    out[3] = 0x00;
    out[4] = 0x00;
    out[5..7].copy_from_slice(&lc.to_be_bytes());
    out[7..7 + payload.len()].copy_from_slice(payload);
    out[7 + payload.len()] = 0x00;
    out[8 + payload.len()] = 0x00;
    Ok(n)
}

/// Encode one non-final `CLA=0x90` chained command chunk (short APDU, no Le).
pub fn encode_chain_chunk(chunk: &[u8], out: &mut [u8]) -> Result<usize, ApduError> {
    if chunk.is_empty() || chunk.len() > SHORT_MAX_DATA {
        return Err(ApduError::TooLong);
    }
    let n = 5 + chunk.len();
    if out.len() < n {
        return Err(ApduError::BufferTooSmall);
    }
    out[0] = CLA_CHAINING;
    out[1] = INS_NFCCTAP_MSG;
    out[2] = 0x00;
    out[3] = 0x00;
    out[4] = chunk.len() as u8;
    out[5..5 + chunk.len()].copy_from_slice(chunk);
    Ok(n)
}

/// Encode ISO 7816-4 `GET RESPONSE`: `00 C0 00 00 Le`.
pub fn encode_get_response(le: u8, out: &mut [u8]) -> Result<usize, ApduError> {
    if out.len() < 5 {
        return Err(ApduError::BufferTooSmall);
    }
    out[..5].copy_from_slice(&[CLA_ISO, INS_GET_RESPONSE, 0x00, 0x00, le]);
    Ok(5)
}

/// Encode `NFCCTAP_GETRESPONSE`: `80 11 00 00 00`.
pub fn encode_nfc_getresponse(out: &mut [u8]) -> Result<usize, ApduError> {
    if out.len() < 5 {
        return Err(ApduError::BufferTooSmall);
    }
    out[..5].copy_from_slice(&[CLA_PROPRIETARY, INS_NFCCTAP_GETRESPONSE, 0x00, 0x00, 0x00]);
    Ok(5)
}

#[cfg(test)]
mod tests;
