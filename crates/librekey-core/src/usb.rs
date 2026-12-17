//! Shared USB identity and HID report descriptor for USB CTAPHID ports.
//!
//! All USB firmware ports use the same pid.codes VID and FIDO Alliance HID
//! usage-page descriptor; each chip layer only chooses its own PID and
//! product string and re-exports these constants.

/// pid.codes open-source VID. The PID is a development placeholder and must
/// be registered before distributing hardware.
pub const VID: u16 = 0x1209;

/// Bus-powered power budget declared in the USB configuration descriptor.
pub const MAX_POWER_MA: u16 = 100;

/// USB manufacturer string shared by every LibreKey port.
pub const MANUFACTURER: &str = "LibreKey";

/// HID report descriptor for CTAPHID: FIDO usage page 0xF1D0, application
/// usage 0x01, 64-byte input and 64-byte output reports, no report IDs.
pub const HID_REPORT_DESCRIPTOR: [u8; 34] = [
    0x06, 0xD0, 0xF1, // Usage Page (FIDO Alliance 0xF1D0)
    0x09, 0x01, // Usage (CTAPHID 0x01)
    0xA1, 0x01, // Collection (Application)
    0x09, 0x20, //   Usage (Input Report Data 0x20)
    0x15, 0x00, //   Logical Minimum (0)
    0x26, 0xFF, 0x00, //   Logical Maximum (255)
    0x75, 0x08, //   Report Size (8 bits)
    0x95, 0x40, //   Report Count (64)
    0x81, 0x02, //   Input (Data, Var, Abs)
    0x09, 0x21, //   Usage (Output Report Data 0x21)
    0x15, 0x00, //   Logical Minimum (0)
    0x26, 0xFF, 0x00, //   Logical Maximum (255)
    0x75, 0x08, //   Report Size (8 bits)
    0x95, 0x40, //   Report Count (64)
    0x91, 0x02, //   Output (Data, Var, Abs)
    0xC0, // End Collection
];
