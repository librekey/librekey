//! ESP32 RISC-V family credential store: the shared [`librekey_store`]
//! two-bank snapshot
//! logic placed at the start of the dedicated `storage` flash partition.
//!
//! Unlike the CH32V203 (256-byte page erase), ESP32 NOR flash erases in
//! 4 KiB sectors. Each snapshot bank (16 pages = 4 KiB) and the hot region
//! (4 KiB) occupy their own sector, so erasing one never touches another.
//! The 16 KiB `storage` partition holds the 12 KiB store with 4 KiB spare.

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
/// Offset of the BLE bond log inside the same partition (one spare sector).
pub const BOND_OFFSET: usize = STORE_BYTES;
/// Size of the BLE bond sector.
pub const BOND_SECTOR_SIZE: usize = SECTOR_SIZE;

const _: () = {
    // Both banks and the hot region must start and end on sector boundaries.
    assert!(STORE_BYTES % SECTOR_SIZE == 0);
    assert!((BANK_PAGES * FLASH_PAGE_SIZE) % SECTOR_SIZE == 0);
    assert!(librekey_store::HOT_BYTES % SECTOR_SIZE == 0);
    assert!(BOND_OFFSET % SECTOR_SIZE == 0);
    assert!(BOND_SECTOR_SIZE == 4096); // keep in sync with librekey_ble::bond_log
};
