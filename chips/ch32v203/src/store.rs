//! CH32V203 flash store: the shared two-bank snapshot logic from
//! [`librekey_store`] placed at the top of the chip's internal flash.
//!
//! The CH32V203 is selected by Cargo feature (`ch32v203c8t6` / `ch32v203rbt6`)
//! which fixes the flash size and therefore the store offset.

pub use librekey_store::{
    BANK_PAGES, BANKS, FLASH_HEADER_SIZE, FLASH_PAGE_SIZE, FlashStore, PageFlash, STORE_BYTES,
    STORE_CAPACITY, STORE_PAGES,
};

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
