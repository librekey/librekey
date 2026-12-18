//! RP2350 credential store geometry.
//!
//! The Raspberry Pi Pico 2 carries a 4 MiB external QSPI NOR flash accessed
//! through the RP2350 XIP cache. The top 20 KiB is reserved for the shared
//! snapshot + hot + large-blob [`librekey_store`] layout:
//!
//! ```text
//! 0x0000_0000 .. 0x003F_AFFF   IMAGE_DEF + firmware code      (in XIP flash offsets)
//! 0x003F_B000 .. 0x003F_BFFF   credential bank 0  (1 × 4 KiB sector)
//! 0x003F_C000 .. 0x003F_CFFF   credential bank 1  (1 × 4 KiB sector)
//! 0x003F_D000 .. 0x003F_DFFF   hot metadata region (1 × 4 KiB sector)
//! 0x003F_E000 .. 0x003F_EFFF   large-blob bank 0  (1 × 4 KiB sector)
//! 0x003F_F000 .. 0x003F_FFFF   large-blob bank 1  (1 × 4 KiB sector)
//! ```
//!
//! RP2350 flash erases in 4 KiB sectors and programs in 256-byte pages — the
//! store's page size — so each region is exactly one erase sector. The
//! linker `FLASH` region is shortened by the reserved 20 KiB (see
//! `firmware/rp2350/memory.x`).

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash, STORE_BYTES,
    STORE_CAPACITY, STORE_PAGES,
};

/// Capacity of the QSPI flash on the Raspberry Pi Pico 2 (4 MiB).
pub const FLASH_BYTES: usize = 4 * 1024 * 1024;

/// RP2350 flash erase sector size (also the size of one credential bank).
pub const SECTOR_SIZE: usize = 4096;

/// Offset of bank 0 from the start of flash: the last 20 KiB.
pub const STORE_OFFSET: usize = FLASH_BYTES - STORE_BYTES;

/// Start of the firmware code region (flash offset 0; the bootrom parses the
/// IMAGE_DEF block at the very start of the XIP window).
pub const CODE_OFFSET: usize = 0;

/// Bytes of flash available to firmware code before the store.
pub const CODE_BYTES: usize = STORE_OFFSET - CODE_OFFSET;

const _: () = {
    assert!(STORE_OFFSET.is_multiple_of(SECTOR_SIZE));
    assert!(BANK_PAGES * FLASH_PAGE_SIZE == SECTOR_SIZE);
    assert!(librekey_store::HOT_BYTES == SECTOR_SIZE);
    assert!(librekey_store::LARGE_BLOB_BANK_PAGES * FLASH_PAGE_SIZE == SECTOR_SIZE);
    assert!(STORE_OFFSET + STORE_BYTES == FLASH_BYTES);
};
