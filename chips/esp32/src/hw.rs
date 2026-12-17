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

/// Shared flash region backing both the credential store and the BLE bond
/// log inside the `storage` partition.
///
/// `FlashRegion` needs `&mut self` for every operation, so the board places
/// it in a `RefCell` and hands out two [`HwFlash`] views with disjoint base
/// offsets: base 0 is the 12 KiB credential store, and
/// [`crate::store::STORE_BYTES`] is the 4 KiB BLE bond sector.
pub struct HwFlash {
    region: &'static core::cell::RefCell<
        esp_bootloader_esp_idf::partitions::FlashRegion<'static, 'static>,
    >,
    base: usize,
}

impl HwFlash {
    pub fn new(
        region: &'static core::cell::RefCell<
            esp_bootloader_esp_idf::partitions::FlashRegion<'static, 'static>,
        >,
        base: usize,
    ) -> Self {
        debug_assert!(base % SECTOR_SIZE == 0);
        Self { region, base }
    }

    pub fn capacity(&self) -> usize {
        self.region.borrow().capacity().saturating_sub(self.base)
    }
}

impl PageFlash for HwFlash {
    fn read(&mut self, offset: usize, out: &mut [u8]) {
        // Reads inside the partition after boot are expected to succeed; a
        // failed read leaves the buffer untouched and the store's CRC check
        // rejects the snapshot.
        if let Ok(mut region) = self.region.try_borrow_mut() {
            let _ = region.read((self.base + offset) as u32, out);
        }
    }

    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
        let Ok(mut region) = self.region.try_borrow_mut() else {
            return Err(StorageError::Io);
        };
        region
            .write((self.base + offset) as u32, data)
            .map_err(|_| StorageError::Io)
    }

    fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
        let sector = ((self.base + offset) & !(SECTOR_SIZE - 1)) as u32;
        let Ok(mut region) = self.region.try_borrow_mut() else {
            return Err(StorageError::Io);
        };
        region
            .erase(sector, sector + SECTOR_SIZE as u32)
            .map_err(|_| StorageError::Io)
    }

    fn erase_size(&self) -> usize {
        SECTOR_SIZE
    }
}

impl librekey_ble::bond_log::BondFlash for HwFlash {
    fn bond_read(&mut self, offset: usize, out: &mut [u8]) -> bool {
        let Ok(mut region) = self.region.try_borrow_mut() else {
            return false;
        };
        region.read((self.base + offset) as u32, out).is_ok()
    }

    fn bond_program(&mut self, offset: usize, data: &[u8]) -> bool {
        let Ok(mut region) = self.region.try_borrow_mut() else {
            return false;
        };
        region.write((self.base + offset) as u32, data).is_ok()
    }

    fn bond_erase(&mut self) -> bool {
        let sector = (self.base & !(SECTOR_SIZE - 1)) as u32;
        let Ok(mut region) = self.region.try_borrow_mut() else {
            return false;
        };
        region.erase(sector, sector + SECTOR_SIZE as u32).is_ok()
    }
}

const _: () = {
    // Store (20 KiB) + BLE bond sector (4 KiB) fit in the 24 KiB partition.
    assert!(STORE_BYTES <= 20 * 1024);
};
