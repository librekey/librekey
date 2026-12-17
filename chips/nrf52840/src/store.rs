//! nRF52840 flash store: the shared 20 KiB snapshot + hot + large-blob
//! layout from [`librekey_store`] placed in the last 20 KiB of the 1 MiB
//! internal flash.
//!
//! ```text
//! 0x0000_0000 .. 0x000F_AFFF   firmware code (979 KiB)
//! 0x000F_B000 .. 0x000F_BFFF   credential bank 0   (16 pages = 4 KiB)
//! 0x000F_C000 .. 0x000F_CFFF   credential bank 1   (16 pages = 4 KiB)
//! 0x000F_D000 .. 0x000F_DFFF   hot metadata region (16 pages = 4 KiB)
//! 0x000F_E000 .. 0x000F_EFFF   large-blob bank 0   (16 pages = 4 KiB)
//! 0x000F_F000 .. 0x000F_FFFF   large-blob bank 1   (16 pages = 4 KiB)
//! ```
//!
//! NVMC erases in 4 KiB pages, so each 4 KiB region above is one erase
//! sector (the store's logical page stays 256 bytes; `HwFlash::erase_size`
//! reports 4096 and `erase` rounds down to the sector). Writes are 4-byte
//! aligned, which 256-byte store pages satisfy.

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, HOT_BYTES, HOT_PAGES,
    LARGE_BLOB_BANK_PAGES, PageFlash, STORE_CAPACITY, STORE_PAGES,
};

/// Total internal flash on the nRF52840 (1 MiB).
pub const FLASH_BYTES: usize = 1024 * 1024;

/// NVMC erase page size.
pub const SECTOR_SIZE: usize = 4096;

/// Total flash bytes reserved for the store (20 KiB).
pub const STORE_BYTES: usize = STORE_PAGES * FLASH_PAGE_SIZE;

/// Offset of the store from the start of flash: the top 20 KiB of flash.
pub const STORE_OFFSET: usize = FLASH_BYTES - STORE_BYTES;

/// Bytes of flash available to firmware code before the store (979 KiB).
pub const CODE_BYTES: usize = STORE_OFFSET;

const _: () = assert!(STORE_BYTES == 5 * SECTOR_SIZE);
const _: () = assert!(STORE_OFFSET.is_multiple_of(SECTOR_SIZE));
const _: () = assert!(STORE_CAPACITY >= librekey_core::state::MAX_STATE_LEN);
