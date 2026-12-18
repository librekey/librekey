//! ESP32 RISC-V family credential store: the shared [`librekey_store`]
//! two-bank snapshot
//! logic placed at the start of the dedicated `storage` flash partition.
//!
//! Unlike the CH32V203 (256-byte page erase), ESP32 NOR flash erases in
//! 4 KiB sectors. Each snapshot bank (16 pages = 4 KiB), the hot region
//! (4 KiB) and each of the two large-blob banks (4 KiB) occupy their own
//! sector, so erasing one never touches another. The 24 KiB `storage`
//! partition holds the 20 KiB store plus the 4 KiB BLE bond sector.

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
    assert!(STORE_BYTES.is_multiple_of(SECTOR_SIZE));
    assert!((BANK_PAGES * FLASH_PAGE_SIZE).is_multiple_of(SECTOR_SIZE));
    assert!(librekey_store::HOT_BYTES.is_multiple_of(SECTOR_SIZE));
    assert!(librekey_store::LARGE_BLOB_BANK_PAGES * FLASH_PAGE_SIZE == SECTOR_SIZE);
    assert!(BOND_OFFSET.is_multiple_of(SECTOR_SIZE));
    assert!(BOND_OFFSET + BOND_SECTOR_SIZE <= 24 * 1024);
    assert!(BOND_SECTOR_SIZE == 4096); // keep in sync with librekey_ble::bond_log
};
