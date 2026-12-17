//! PN532 command builders and response parsers used for ISO14443-4 PICC
//! emulation. Command codes and field layouts follow the PN532 User Manual
//! (UM0701): §7.2.1 GetFirmwareVersion, §7.2.4 SAMConfiguration, §7.2.9
//! SetParameters, §7.3.14 TgInitAsTarget, §7.3.16 TgGetData, §7.3.17
//! TgSetData.

use crate::frame::{MAX_FRAME_LEN, Pn532Error, encode_frame};

pub const TFI_HOST: u8 = 0xD4;
pub const TFI_PN532: u8 = 0xD5;

pub const CMD_GET_FIRMWARE_VERSION: u8 = 0x02;
pub const CMD_SET_PARAMETERS: u8 = 0x12;
pub const CMD_SAM_CONFIGURATION: u8 = 0x14;
pub const CMD_TG_GET_DATA: u8 = 0x86;
pub const CMD_TG_INIT_AS_TARGET: u8 = 0x8C;
pub const CMD_TG_SET_DATA: u8 = 0x8E;

pub const RSP_GET_FIRMWARE_VERSION: u8 = 0x03;
pub const RSP_SET_PARAMETERS: u8 = 0x13;
pub const RSP_SAM_CONFIGURATION: u8 = 0x15;
pub const RSP_TG_GET_DATA: u8 = 0x87;
pub const RSP_TG_INIT_AS_TARGET: u8 = 0x8D;
pub const RSP_TG_SET_DATA: u8 = 0x8F;

/// TgInitAsTarget `Mode`: passive only (`0x01`) + ISO14443-4 PICC (`0x04`).
pub const TARGET_MODE_PICC_PASSIVE: u8 = 0x05;
/// SetParameters flags: `fISO14443-4_PICC` (`0x20`) | `fAutomaticRATS`
/// (`0x10`), the combination used by working ISO14443-4 PICC emulation
/// examples.
pub const PARAM_ISO14443_4_PICC: u8 = 0x20 | 0x10;
/// ATQA for a single-size ISO14443-A UID with bit-frame anticollision
/// (`0x0004`, LSB first).
pub const TARGET_ATQA: [u8; 2] = [0x04, 0x00];
/// SAK indicating ISO/IEC 14443-4 compliance.
pub const TARGET_SAK: u8 = 0x20;

/// PN532 target status: operation OK.
pub const TG_STATUS_OK: u8 = 0x00;
/// PN532 target status: the initiator released the target (field lost or
/// `S(DESELECT)`); restart `TgInitAsTarget`.
pub const TG_STATUS_RELEASED: u8 = 0x29;
/// PN532 target status: target is not in the right state.
pub const TG_STATUS_NOT_READY: u8 = 0x25;

/// GetFirmwareVersion (`D4 02`). Response: `D5 03 IC Ver Rev Support`.
pub fn get_firmware_version(out: &mut [u8]) -> Result<usize, Pn532Error> {
    encode_frame(&[CMD_GET_FIRMWARE_VERSION], out)
}

/// SAMConfiguration (`D4 14 01 14 01`): normal mode, 500 ms timeout, IRQ.
pub fn sam_configuration_normal(out: &mut [u8]) -> Result<usize, Pn532Error> {
    encode_frame(&[CMD_SAM_CONFIGURATION, 0x01, 0x14, 0x01], out)
}

/// SetParameters (`D4 12 flags`).
pub fn set_parameters(flags: u8, out: &mut [u8]) -> Result<usize, Pn532Error> {
    encode_frame(&[CMD_SET_PARAMETERS, flags], out)
}

/// TgInitAsTarget (`D4 8C ...`) configured as a passive ISO14443-4 PICC
/// with a 3-byte NFCID1t. No FeliCa parameters, no NFCID3, no historical
/// bytes: the PN532 builds the ATS itself.
pub fn tg_init_as_target(uid1t: [u8; 3], out: &mut [u8]) -> Result<usize, Pn532Error> {
    let mut cmd = [0u8; 36];
    cmd[0] = CMD_TG_INIT_AS_TARGET;
    cmd[1] = TARGET_MODE_PICC_PASSIVE;
    // MIFARE params: SENS_RES (ATQA) + NFCID1t + SEL_RES (SAK)
    cmd[2] = TARGET_ATQA[0];
    cmd[3] = TARGET_ATQA[1];
    cmd[4..7].copy_from_slice(&uid1t);
    cmd[7] = TARGET_SAK;
    // bytes 8..26 Felica params (18), 26..36 NFCID3t (10) stay zero;
    // bytes 36..38 LEN Gt / LEN Tk would follow but the fixed 36-byte
    // command above ends at NFCID3t, so append the two zero lengths.
    let mut full = [0u8; 38];
    full[..36].copy_from_slice(&cmd);
    // LEN Gt = 0, LEN Tk = 0 (both zero-initialized)
    encode_frame(&full, out)
}

/// TgGetData (`D4 86`). Blocks on the PN532 until the initiator sends a
/// C-APDU or releases the target.
pub fn tg_get_data(out: &mut [u8]) -> Result<usize, Pn532Error> {
    encode_frame(&[CMD_TG_GET_DATA], out)
}

/// TgSetData (`D4 8E <R-APDU>`).
pub fn tg_set_data(apdu: &[u8], out: &mut [u8]) -> Result<usize, Pn532Error> {
    let mut frame = [0u8; MAX_FRAME_LEN];
    if apdu.len() + 1 > 264 {
        return Err(Pn532Error::FrameTooLong);
    }
    frame[0] = CMD_TG_SET_DATA;
    frame[1..1 + apdu.len()].copy_from_slice(apdu);
    encode_frame(&frame[..1 + apdu.len()], out)
}

/// Check TFI and response command code and return the bytes after the
/// command byte.
pub fn response_data(payload: &[u8], expected_cmd: u8) -> Result<&[u8], Pn532Error> {
    if payload.len() < 2 || payload[0] != TFI_PN532 {
        return Err(Pn532Error::BadResponse);
    }
    if payload[1] != expected_cmd {
        return Err(Pn532Error::BadResponse);
    }
    Ok(&payload[2..])
}

/// Firmware version returned by `GetFirmwareVersion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirmwareVersion {
    pub ic: u8,
    pub ver: u8,
    pub rev: u8,
    pub support: u8,
}

pub fn parse_firmware_version(payload: &[u8]) -> Result<FirmwareVersion, Pn532Error> {
    let d = response_data(payload, RSP_GET_FIRMWARE_VERSION)?;
    if d.len() < 4 {
        return Err(Pn532Error::BadResponse);
    }
    Ok(FirmwareVersion {
        ic: d[0],
        ver: d[1],
        rev: d[2],
        support: d[3],
    })
}

/// Parse a response whose only payload is a status byte (`SetParameters`,
/// `SAMConfiguration`, `TgSetData`). Returns `Err(Status(code))` unless the
/// status is [`TG_STATUS_OK`].
pub fn parse_status(payload: &[u8], expected_cmd: u8) -> Result<(), Pn532Error> {
    let d = response_data(payload, expected_cmd)?;
    let status = *d.first().ok_or(Pn532Error::BadResponse)?;
    if status == TG_STATUS_OK {
        Ok(())
    } else {
        Err(Pn532Error::Status(status))
    }
}

/// Result of `TgInitAsTarget`: target mode byte plus the initiator command
/// (e.g. `E0 80` RATS) that activated the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TgInitInfo<'a> {
    pub mode: u8,
    pub initiator_command: &'a [u8],
}

pub fn parse_tg_init(payload: &[u8]) -> Result<TgInitInfo<'_>, Pn532Error> {
    let d = response_data(payload, RSP_TG_INIT_AS_TARGET)?;
    let (&mode, rest) = d.split_first().ok_or(Pn532Error::BadResponse)?;
    Ok(TgInitInfo {
        mode,
        initiator_command: rest,
    })
}

/// Parsed `TgGetData` response. `status` is already masked to the low 6
/// status bits (NAD / more-information flags are ignored).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetData<'a> {
    pub status: u8,
    pub data: &'a [u8],
}

pub fn parse_tg_get_data(payload: &[u8]) -> Result<TargetData<'_>, Pn532Error> {
    let d = response_data(payload, RSP_TG_GET_DATA)?;
    let (&raw_status, data) = d.split_first().ok_or(Pn532Error::BadResponse)?;
    Ok(TargetData {
        status: raw_status & 0x3F,
        data,
    })
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
