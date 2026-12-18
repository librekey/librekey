//! RP2040 credential store geometry.
//!
//! The Raspberry Pi Pico carries a 2 MiB external QSPI NOR flash accessed
//! through the RP2040 XIP cache. The top 20 KiB is reserved for the shared
//! two-bank + hot-region + large-blob [`librekey_store`] layout:
//!
//! ```text
//! 0x0000_0000 .. 0x001F_AFFF   boot2 (256 B) + firmware code   (in XIP flash offsets)
//! 0x001F_B000 .. 0x001F_BFFF   credential bank 0  (1 × 4 KiB sector)
//! 0x001F_C000 .. 0x001F_CFFF   credential bank 1  (1 × 4 KiB sector)
//! 0x001F_D000 .. 0x001F_DFFF   hot metadata region (1 × 4 KiB sector)
//! 0x001F_E000 .. 0x001F_EFFF   large-blob bank 0  (1 × 4 KiB sector)
//! 0x001F_F000 .. 0x001F_FFFF   large-blob bank 1  (1 × 4 KiB sector)
//! ```
//!
//! RP2040 flash erases in 4 KiB sectors and programs in 256-byte pages — the
//! store's page size — so each region is exactly one erase sector. The
//! linker `FLASH` region is shortened by the reserved 20 KiB (see
//! `firmware/rp2040/memory.x`).

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash, STORE_BYTES,
    STORE_CAPACITY, STORE_PAGES,
};

/// Capacity of the QSPI flash on the Raspberry Pi Pico (W25Q16JV, 2 MiB).
pub const FLASH_BYTES: usize = 2 * 1024 * 1024;

/// RP2040 flash erase sector size (also the size of one credential bank).
pub const SECTOR_SIZE: usize = 4096;

/// Size of the RP2040 second-stage boot loader placed at flash offset 0.
pub const BOOT2_SIZE: usize = 256;

/// Offset of bank 0 from the start of flash: the top 20 KiB starts here.
pub const STORE_OFFSET: usize = FLASH_BYTES - STORE_BYTES;

/// Start of the firmware code region (flash offset after boot2).
pub const CODE_OFFSET: usize = BOOT2_SIZE;

/// Bytes of flash available to firmware code between boot2 and the store.
pub const CODE_BYTES: usize = STORE_OFFSET - CODE_OFFSET;

const _: () = {
    assert!(STORE_OFFSET.is_multiple_of(SECTOR_SIZE));
    assert!(BANK_PAGES * FLASH_PAGE_SIZE == SECTOR_SIZE);
    assert!(librekey_store::HOT_BYTES == SECTOR_SIZE);
    assert!(STORE_OFFSET + STORE_BYTES == FLASH_BYTES);
};
