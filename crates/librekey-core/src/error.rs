//! CTAP2 / CTAPHID status codes.

/// CTAP2 status codes (CTAP 2.1 §8.2).
///
/// For `CTAPHID_CBOR` requests these are returned as the single status byte
/// payload of a `CTAPHID_CBOR` response — never inside `CTAPHID_ERROR`, whose
/// payload uses the separate CTAPHID transport error space (`hid_err`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CtapError {
    Success = 0x00,
    InvalidCommand = 0x01,
    InvalidParameter = 0x02,
    InvalidLength = 0x03,
    InvalidSeq = 0x04,
    Timeout = 0x05,
    ChannelBusy = 0x06,
    LockRequired = 0x0A,
    InvalidChannel = 0x0B,
    CborUnexpectedType = 0x11,
    InvalidCbor = 0x12,
    MissingParameter = 0x14,
    LimitExceeded = 0x15,
    UnsupportedExtension = 0x16,
    LargeBlobStorageFull = 0x18,
    CredentialExcluded = 0x19,
    Processing = 0x21,
    InvalidCredential = 0x22,
    UserActionPending = 0x23,
    OperationPending = 0x24,
    NoOperations = 0x25,
    UnsupportedAlgorithm = 0x26,
    OperationDenied = 0x27,
    KeyStoreFull = 0x28,
    UnsupportedOption = 0x2B,
    InvalidOption = 0x2C,
    KeepaliveCancel = 0x2D,
    NoCredentials = 0x2E,
    UserActionTimeout = 0x2F,
    NotAllowed = 0x30,
    PinInvalid = 0x31,
    PinBlocked = 0x32,
    PinAuthInvalid = 0x33,
    PinAuthBlocked = 0x34,
    PinNotSet = 0x35,
    PinRequired = 0x36,
    PinPolicyViolation = 0x37,
    PinTokenExpired = 0x38,
    RequestTooLarge = 0x39,
    ActionTimeout = 0x3A,
    UpRequired = 0x3B,
    UvBlocked = 0x3C,
    IntegrityFailure = 0x3D,
    InvalidSubcommand = 0x3E,
    UvInvalid = 0x3F,
    UnauthorizedPermission = 0x40,
    Other = 0x7F,
}

impl CtapError {
    pub const fn code(self) -> u8 {
        self as u8
    }

    pub const fn as_bytes(self) -> [u8; 1] {
        [self as u8]
    }
}

/// Errors surfaced by the platform storage layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageError {
    /// Snapshot is larger than the storage arena can hold.
    Full,
    /// The flash (or other medium) rejected a program/erase operation.
    Io,
    /// No committed state found (fresh device).
    Empty,
    /// Committed state is corrupt beyond recovery.
    Corrupt,
}

impl StorageError {
    pub const fn as_ctap(self) -> CtapError {
        match self {
            StorageError::Full => CtapError::KeyStoreFull,
            _ => CtapError::Processing,
        }
    }
}

/// Convenience alias for command handlers.
pub type CtapResult<T> = Result<T, CtapError>;
