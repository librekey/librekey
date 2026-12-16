//! STM32F4 credential store geometry.
//!
//! STM32F411CE flash is 512 KiB split into variable-size sectors:
//!
//! ```text
//! sector 0..3 : 16 KiB each   0x0800_0000 .. 0x0801_0000
//! sector 4    : 64 KiB        0x0801_0000 .. 0x0802_0000
//! sector 5    : 128 KiB       0x0802_0000 .. 0x0804_0000
//! sector 6    : 128 KiB       0x0804_0000 .. 0x0806_0000   <- credential bank 0
//! sector 7    : 128 KiB       0x0806_0000 .. 0x0808_0000   <- credential bank 1
//! ```
//!
//! The shared [`librekey_store`] store is 8 KiB (2 banks × 16 × 256-byte
//! pages). STM32F4 erases a whole 128 KiB sector at once, so the two banks
//! cannot live in the same sector: each bank is placed at the start of its own
//! sector (see [`PageFlash::bank_offset`](librekey_store::PageFlash::bank_offset))
//! and the linker reserves the last 256 KiB of flash for them. The firmware
//! code region is therefore 256 KiB (sectors 0..5).

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash, STORE_BYTES,
    STORE_CAPACITY, STORE_PAGES,
};

/// Total internal flash size of the STM32F411CE.
pub const FLASH_BYTES: usize = 512 * 1024;

/// Erase granularity of the STM32F4 sectors used for the store.
pub const SECTOR_SIZE: usize = 128 * 1024;

/// Distance between the two credential banks (one sector per bank).
pub const BANK_STRIDE: usize = SECTOR_SIZE;

/// Offset of bank 0 from the start of flash: sector 6 (0x0804_0000).
pub const STORE_OFFSET: usize = 0x0004_0000;

/// Bytes of flash available to firmware code (sectors 0..5).
pub const CODE_BYTES: usize = STORE_OFFSET;

const _: () = {
    assert!(STORE_OFFSET % SECTOR_SIZE == 0);
    assert!(BANK_STRIDE % SECTOR_SIZE == 0);
    assert!(BANK_PAGES * FLASH_PAGE_SIZE <= SECTOR_SIZE);
    assert!(STORE_OFFSET + BANK_STRIDE * BANKS <= FLASH_BYTES);
};