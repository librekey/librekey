//! STM32F4 credential store geometry.
//!
//! STM32F411CE flash is 512 KiB split into variable-size sectors:
//!
//! ```text
//! sector 0..3 : 16 KiB each   0x0800_0000 .. 0x0801_0000
//! sector 4    : 64 KiB        0x0801_0000 .. 0x0802_0000
//! sector 5    : 128 KiB       0x0802_0000 .. 0x0804_0000   <- credential bank 0
//! sector 6    : 128 KiB       0x0804_0000 .. 0x0806_0000   <- credential bank 1
//! sector 7    : 128 KiB       0x0806_0000 .. 0x0808_0000   <- hot metadata region
//! ```
//!
//! The shared [`librekey_store`] store is 12 KiB logically (2 snapshot banks
//! of 16 × 256-byte pages + a 4 KiB hot region). STM32F4 erases a whole
//! 128 KiB sector at once, so each region lives at the start of its own
//! sector (see [`PageFlash::bank_offset`](librekey_store::PageFlash::bank_offset)
//! and [`PageFlash::hot_offset`](librekey_store::PageFlash::hot_offset)) and the
//! linker reserves the last 384 KiB of flash for them. The firmware code
//! region is therefore 128 KiB (sectors 0..4).

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash,
};

/// Logical pages in the STM32 store (two snapshot banks + hot log; no
/// dedicated large-blob banks because there is no spare erase sector).
pub const STORE_PAGES: usize = BANK_PAGES * BANKS + librekey_store::HOT_PAGES;
/// Logical store bytes (12 KiB; the three 128 KiB sectors hold it at offset 0).
pub const STORE_BYTES: usize = STORE_PAGES * FLASH_PAGE_SIZE;
/// Largest snapshot the store accepts.
pub const STORE_CAPACITY: usize = BANK_PAGES * librekey_core::storage::PAGE_PAYLOAD;

/// Total internal flash size of the STM32F411CE.
pub const FLASH_BYTES: usize = 512 * 1024;

/// Erase granularity of the STM32F4 sectors used for the store.
pub const SECTOR_SIZE: usize = 128 * 1024;

/// Distance between the two credential banks (one sector per bank).
pub const BANK_STRIDE: usize = SECTOR_SIZE;

/// Offset of bank 0 from the start of flash: sector 5 (0x0802_0000).
pub const STORE_OFFSET: usize = 0x0002_0000;

/// Offset of the hot metadata region relative to the store base: sector 7
/// (0x0806_0000), one sector after bank 1.
pub const HOT_OFFSET: usize = BANK_STRIDE * BANKS;

/// Bytes of flash available to firmware code (sectors 0..4).
pub const CODE_BYTES: usize = STORE_OFFSET;

const _: () = {
    assert!(STORE_OFFSET.is_multiple_of(SECTOR_SIZE));
    assert!(BANK_STRIDE.is_multiple_of(SECTOR_SIZE));
    assert!(BANK_PAGES * FLASH_PAGE_SIZE <= SECTOR_SIZE);
    assert!(HOT_OFFSET.is_multiple_of(SECTOR_SIZE));
    assert!(STORE_OFFSET + BANK_STRIDE * BANKS + SECTOR_SIZE <= FLASH_BYTES);
};
