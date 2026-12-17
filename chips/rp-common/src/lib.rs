//! Shared RP2040 / RP2350 hardware glue.
//!
//! Both chips use the same `embassy-rp` QSPI flash driver with a 4 KiB erase
//! sector; only the total flash size and the store offset differ (provided as
//! const generics by the chip crate).

#![no_std]
// The flash driver only exists for ARM bare-metal builds; host `cargo test
// --workspace` builds this crate empty.
#![cfg(target_arch = "arm")]

use embassy_rp::flash::{Blocking, Flash};
use embassy_rp::peripherals::FLASH;

use librekey_core::error::StorageError;
use librekey_store::{FLASH_PAGE_SIZE, PageFlash};

/// Hardware flash access backed by `embassy-rp`'s QSPI flash driver.
pub struct HwFlash<
    'd,
    const FLASH_BYTES: usize,
    const STORE_OFFSET: usize,
    const SECTOR_SIZE: usize,
> {
    flash: Flash<'d, FLASH, Blocking, FLASH_BYTES>,
}

impl<'d, const FLASH_BYTES: usize, const STORE_OFFSET: usize, const SECTOR_SIZE: usize>
    HwFlash<'d, FLASH_BYTES, STORE_OFFSET, SECTOR_SIZE>
{
    pub fn new(flash: Flash<'d, FLASH, Blocking, FLASH_BYTES>) -> Self {
        Self { flash }
    }

    fn flash_offset(offset: usize) -> u32 {
        (STORE_OFFSET + offset) as u32
    }
}

impl<const FLASH_BYTES: usize, const STORE_OFFSET: usize, const SECTOR_SIZE: usize> PageFlash
    for HwFlash<'_, FLASH_BYTES, STORE_OFFSET, SECTOR_SIZE>
{
    fn read(&mut self, offset: usize, out: &mut [u8]) {
        // Memory-mapped XIP read; only fails on an out-of-bounds request.
        let _ = self.flash.blocking_read(Self::flash_offset(offset), out);
    }

    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
        self.flash
            .blocking_write(Self::flash_offset(offset), data)
            .map_err(|_| StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
        // Erase the whole sector containing the offset.
        let abs = Self::flash_offset(offset) & !(SECTOR_SIZE as u32 - 1);
        self.flash
            .blocking_erase(abs, abs + SECTOR_SIZE as u32)
            .map_err(|_| StorageError::Io)
    }

    fn erase_size(&self) -> usize {
        SECTOR_SIZE
    }
}
