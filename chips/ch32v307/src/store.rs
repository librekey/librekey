//! CH32V307 flash store: the shared 20 KiB snapshot + hot + large-blob
//! layout from [`librekey_store`] placed in the last 20 KiB of the chip's
//! zero-wait `USR_1` flash block.
//!
//! ```text
//! 0x0000_0000 .. 0x0003_AFFF   firmware code (USR_1, 236 KiB)
//! 0x0003_B000 .. 0x0003_BFFF   credential bank 0   (16 pages = 4 KiB)
//! 0x0003_C000 .. 0x0003_CFFF   credential bank 1   (16 pages = 4 KiB)
//! 0x0003_D000 .. 0x0003_DFFF   hot metadata region (16 pages = 4 KiB)
//! 0x0003_E000 .. 0x0003_EFFF   large-blob bank 0   (16 pages = 4 KiB)
//! 0x0003_F000 .. 0x0003_FFFF   large-blob bank 1   (16 pages = 4 KiB)
//! ```
//!
//! Flash erase granularity on CH32V307 is 256 bytes (the store's page size),
//! so every 256-byte bank page is its own erase unit and the regions stay
//! contiguous. `USR_2` (the slower 224 KiB block at 0x0804_0000) is not used
//! by the store so the credentials sit next to the code in the zero-wait
//! block.

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, HOT_BYTES, HOT_PAGES,
    LARGE_BLOB_BANK_PAGES, PageFlash, STORE_CAPACITY, STORE_PAGES,
};

/// Total application flash on CH32V307 (USR_1 256 KiB + USR_2 224 KiB).
pub const FLASH_BYTES: usize = 480 * 1024;

/// Size of the zero-wait `USR_1` code block (0x0800_0000 .. 0x0804_0000).
pub const USR1_BYTES: usize = 256 * 1024;

/// Total flash bytes reserved for the store (20 KiB).
pub const STORE_BYTES: usize = STORE_PAGES * FLASH_PAGE_SIZE;

/// Offset of the store from the start of flash: the top of `USR_1`.
pub const STORE_OFFSET: usize = USR1_BYTES - STORE_BYTES;

/// Bytes of flash available to firmware code before the store (236 KiB).
pub const CODE_BYTES: usize = STORE_OFFSET;

const _: () = assert!(STORE_BYTES == 20 * 1024);
const _: () = assert!(STORE_OFFSET.is_multiple_of(BANK_PAGES * FLASH_PAGE_SIZE));
const _: () = assert!(STORE_CAPACITY >= librekey_core::state::MAX_STATE_LEN);
