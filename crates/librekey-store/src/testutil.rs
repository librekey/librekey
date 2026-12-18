//! Host-only fake NOR flash for exercising [`FlashStore`] (feature `testutil`).

extern crate std;

use std::vec;
use std::vec::Vec;

use crate::{FLASH_PAGE_SIZE, PageFlash, STORE_BYTES, STORE_PAGES, is_erased};
use librekey_core::error::StorageError;

/// [`STORE_PAGES`] pages with CH32V203's 0xE339_E339 erased pattern. Programming
/// a non-erased page panics, mirroring NOR flash semantics.
#[derive(Clone)]
pub struct FakeFlash {
    pages: Vec<[u8; FLASH_PAGE_SIZE]>,
    erases: usize,
    programs: usize,
}

fn erased_page() -> [u8; FLASH_PAGE_SIZE] {
    let mut erased = [0u8; FLASH_PAGE_SIZE];
    for chunk in erased.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&0xE339_E339u32.to_le_bytes());
    }
    erased
}

impl FakeFlash {
    pub fn new() -> Self {
        Self {
            pages: vec![erased_page(); STORE_PAGES],
            erases: 0,
            programs: 0,
        }
    }

    pub fn page(&self, index: usize) -> &[u8; FLASH_PAGE_SIZE] {
        &self.pages[index]
    }

    /// Mutable access, for corrupting bytes to simulate damaged flash.
    pub fn page_mut(&mut self, index: usize) -> &mut [u8; FLASH_PAGE_SIZE] {
        &mut self.pages[index]
    }

    pub fn erases(&self) -> usize {
        self.erases
    }

    pub fn programs(&self) -> usize {
        self.programs
    }
}

impl Default for FakeFlash {
    fn default() -> Self {
        Self::new()
    }
}

impl PageFlash for FakeFlash {
    fn read(&mut self, offset: usize, out: &mut [u8]) {
        assert!(offset + out.len() <= STORE_BYTES);
        let mut done = 0;
        while done < out.len() {
            let pos = offset + done;
            let page = pos / FLASH_PAGE_SIZE;
            let within = pos % FLASH_PAGE_SIZE;
            let n = core::cmp::min(FLASH_PAGE_SIZE - within, out.len() - done);
            out[done..done + n].copy_from_slice(&self.pages[page][within..within + n]);
            done += n;
        }
    }

    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
        assert_eq!(offset % FLASH_PAGE_SIZE, 0);
        let index = offset / FLASH_PAGE_SIZE;
        let page = &mut self.pages[index];
        assert!(is_erased(page), "program to non-erased page {index}");
        *page = *data;
        self.programs += 1;
        Ok(())
    }

    fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
        assert_eq!(offset % FLASH_PAGE_SIZE, 0);
        self.pages[offset / FLASH_PAGE_SIZE] = erased_page();
        self.erases += 1;
        Ok(())
    }
}
