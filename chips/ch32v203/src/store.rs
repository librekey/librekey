//! CH32V203 flash store: the shared two-bank snapshot + hot-region logic
//! from [`librekey_store`] placed at the top of the chip's internal flash.
//!
//! The CH32V203 is selected by Cargo feature (`ch32v203c8t6` / `ch32v203rbt6`)
//! which fixes the flash size and therefore the store offset.
//!
//! The code region is tight on the CH32V203RBT6 (120.5 KiB), so CH32 uses a compact
//! geometry: 14-page snapshot banks (14 × 240 = 3360 bytes, above the core's
//! `MAX_STATE_LEN`) and a 2-page hot log, 7.5 KiB in total. Flash erase
//! granularity is 256 bytes, so every bank page and hot page is its own erase
//! unit. A dedicated large-blob region would need two extra 5-page banks and
//! push the split code path past the remaining code-region headroom, so CH32
//! keeps the large-blob array embedded in the v6 snapshot.

pub use librekey_store::{BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash};

/// Snapshot pages per bank (compact CH32 geometry).
pub const BANK_PAGES: usize = 14;
/// Hot-log pages.
pub const HOT_PAGES: usize = 2;
/// No dedicated large-blob banks on CH32 (see module docs).
pub const LARGE_BLOB_BANK_PAGES: usize = 0;
/// Bytes in the hot-metadata region.
pub const HOT_BYTES: usize = HOT_PAGES * FLASH_PAGE_SIZE;
/// Pages in the whole store region (two snapshot banks + hot log).
pub const STORE_PAGES: usize = BANK_PAGES * BANKS + HOT_PAGES;
/// Total flash bytes reserved for the store (7.5 KiB).
pub const STORE_BYTES: usize = STORE_PAGES * FLASH_PAGE_SIZE;
/// Largest snapshot the store accepts.
pub const STORE_CAPACITY: usize = BANK_PAGES * librekey_core::storage::PAGE_PAYLOAD;
const _: () = assert!(STORE_CAPACITY >= librekey_core::state::MAX_STATE_LEN);
const _: () = assert!(STORE_BYTES == 7680);

/// Total internal flash size of the selected CH32V203 variant.
#[cfg(feature = "ch32v203c8t6")]
pub const FLASH_BYTES: usize = 64 * 1024;
#[cfg(feature = "ch32v203rbt6")]
pub const FLASH_BYTES: usize = 128 * 1024;
#[cfg(not(any(feature = "ch32v203c8t6", feature = "ch32v203rbt6")))]
compile_error!("select a CH32V203 chip feature (ch32v203c8t6 or ch32v203rbt6)");

/// Offset of the store from the start of flash (the top of flash is reserved
/// so firmware code can never overlap credentials).
pub const STORE_OFFSET: usize = FLASH_BYTES - STORE_BYTES;
