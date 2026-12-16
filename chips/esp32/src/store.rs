//! ESP32 RISC-V family credential store: the shared [`librekey_store`]
//! two-bank snapshot
//! logic placed at the start of the dedicated `storage` flash partition.
//!
//! Unlike the CH32V203 (256-byte page erase), ESP32 NOR flash erases in
//! 4 KiB sectors. A bank is 8 KiB = two full sectors, so erasing a bank in
//! [`PageFlash::erase`] always removes complete sectors of the inactive bank
//! and never touches the active snapshot; the on-flash format is unchanged.

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash, STORE_BYTES,
    STORE_CAPACITY, STORE_PAGES,
};

/// ESP32 flash erase-unit (sector) size.
pub const SECTOR_SIZE: usize = 4096;
/// 256-byte program pages per erase sector.
pub const PAGES_PER_SECTOR: usize = SECTOR_SIZE / FLASH_PAGE_SIZE;
/// Offset of the store inside its dedicated partition.
pub const STORE_OFFSET: usize = 0;

const _: () = {
    // Both banks must start and end on sector boundaries.
    assert!(STORE_BYTES % SECTOR_SIZE == 0);
    assert!((BANK_PAGES * FLASH_PAGE_SIZE) % SECTOR_SIZE == 0);
};
