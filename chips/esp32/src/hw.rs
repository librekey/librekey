//! ESP32 RISC-V family hardware glue: flash region backed store and
//! hardware entropy.

use esp_hal::rng::Rng;

use librekey_core::error::StorageError;
use librekey_store::{FLASH_PAGE_SIZE, PageFlash};

use crate::store::{SECTOR_SIZE, STORE_BYTES};

/// Hardware RNG wrapper for the core's entropy needs.
///
/// The ESP32 RNG is a true RNG seeded by internal noise; `Rng::random`
/// blocks only for the few cycles needed to produce a 32-bit word, so it is
/// safe to call from the synchronous platform callbacks.
pub struct Entropy {
    rng: Rng,
}

impl Entropy {
    pub fn new() -> Self {
        Self { rng: Rng::new() }
    }

    /// Fill `out` with hardware random bytes.
    pub fn fill(&mut self, out: &mut [u8]) {
        let mut chunks = out.chunks_exact_mut(4);
        for c in &mut chunks {
            c.copy_from_slice(&self.rng.random().to_le_bytes());
        }
        let rem = chunks.into_remainder();
        if !rem.is_empty() {
            let word = self.rng.random().to_le_bytes();
            rem.copy_from_slice(&word[..rem.len()]);
        }
    }
}

impl Default for Entropy {
    fn default() -> Self {
        Self::new()
    }
}

/// Flash region adapter implementing [`PageFlash`] on top of an ESP-IDF
/// partition (`esp_bootloader_esp_idf::partitions::FlashRegion`).
///
/// `erase(offset)` erases the whole 4 KiB sector containing `offset`; the
/// shared store only calls it on pages of the inactive bank, and because a
/// bank spans exactly two sectors this never affects the active snapshot.
/// This geometry is identical across the ESP32 RISC-V family.
pub struct HwFlash<'a, 'd> {
    region: esp_bootloader_esp_idf::partitions::FlashRegion<'a, 'd>,
}

impl<'a, 'd> HwFlash<'a, 'd> {
    pub fn new(region: esp_bootloader_esp_idf::partitions::FlashRegion<'a, 'd>) -> Self {
        Self { region }
    }

    pub fn capacity(&self) -> usize {
        self.region.capacity()
    }
}

impl PageFlash for HwFlash<'_, '_> {
    fn read(&mut self, offset: usize, out: &mut [u8]) {
        // Reads inside the partition after boot are expected to succeed; a
        // failed read leaves the buffer untouched and the store's CRC check
        // rejects the snapshot.
        let _ = self.region.read(offset as u32, out);
    }

    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
        self.region
            .write(offset as u32, data)
            .map_err(|_| StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
        let sector = (offset & !(SECTOR_SIZE - 1)) as u32;
        self.region
            .erase(sector, sector + SECTOR_SIZE as u32)
            .map_err(|_| StorageError::Io)
    }

    fn erase_size(&self) -> usize {
        SECTOR_SIZE
    }
}

const _: () = {
    assert!(STORE_BYTES <= 16 * 1024);
};
