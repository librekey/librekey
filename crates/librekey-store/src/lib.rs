//! Power-loss-safe snapshot store for librekey (shared by all flash-backed chips).
//!
//! Originally written for the CH32V203's 256-byte page flash; any NOR flash
//! whose erase unit is a multiple of the 256-byte page and whose store region
//! starts on an erase-unit boundary can use it (CH32V203: 256 B pages;
//! ESP32-C3: 4 KiB sectors erased through the same [`PageFlash::erase`] call).
//!
//! The core hands us a snapshot as a sequence of 256-byte chunks
//! ([`PAGE_SIZE`]). Each flash page holds a 16-byte header plus
//! [`PAGE_PAYLOAD`] = 240 payload bytes, so the snapshot is re-chunked into
//! flash pages as it arrives.
//!
//! # Layout
//!
//! The store occupies a [`STORE_BYTES`] (12 KiB) region of flash:
//!
//! * two snapshot banks of [`BANK_PAGES`] pages each (8 KiB). Each bank is
//!   4 KiB = one 4 KiB sector on sector-erase parts (ESP32-C3), which erase a
//!   whole bank at once; a chip maps `offset` to its physical address (e.g.
//!   partition base + offset);
//! * a [`HOT_BYTES`] (4 KiB) hot-metadata region of [`HOT_PAGES`] pages,
//!   located at [`PageFlash::hot_offset`] (directly after the banks by
//!   default, or in its own erase sector on large-sector parts).
//!
//! A commit always appends to the *active* bank (the one that holds the
//! newest complete snapshot). When the active bank cannot
//! fit the new snapshot, the *other* bank is erased and the snapshot is
//! written there; the old snapshot stays intact until the new one is complete,
//! so a power loss at any point leaves the previous snapshot readable.
//!
//! Each snapshot flash page starts with:
//!
//! ```text
//! magic "LK" | version u8 | page_index u8 | seq u32 | total_pages u16
//! | total_len u16 | crc32 u32   (cover bytes 0..12 + the 240-byte payload)
//! ```
//!
//! A snapshot is *committed* once every page `0..total_pages` of the same
//! `seq` is present and passes its CRC. A torn write leaves a gap or a bad
//! CRC on the last page, so the previous snapshot (lower `seq`) wins.
//!
//! # Hot metadata region
//!
//! Frequently-updated fields (global signature counter, PIN retries) are
//! appended one 256-byte page at a time as they change, without touching the
//! snapshot banks. Each hot page is:
//!
//! ```text
//! magic "LH" | version u8 | seq u32 | payload[12] | crc32 u32   (cover bytes 0..19)
//! ```
//!
//! The valid hot page with the highest `seq` is the live record. When the
//! region is full [`Storage::write_hot`] returns [`StorageError::Full`]; the
//! core folds the values into a full snapshot commit and then calls
//! [`Storage::clear_hot`]. The region is never erased on the write path, so a
//! power loss can only fall back to the previous (complete) hot record.
//!
//! All integers are little-endian.

#![no_std]

use librekey_core::error::StorageError;
use librekey_core::storage::{Storage, HOT_DATA_LEN, PAGE_PAYLOAD, PAGE_SIZE};

/// Physical flash page size (program/erase granularity of the CH32V203).
pub const FLASH_PAGE_SIZE: usize = 256;
/// Bytes of per-page header (magic, seq, geometry, CRC).
pub const FLASH_HEADER_SIZE: usize = FLASH_PAGE_SIZE - PAGE_PAYLOAD;
const _: () = assert!(PAGE_SIZE == FLASH_PAGE_SIZE);
const _: () = assert!(FLASH_HEADER_SIZE == 16);

/// Pages per snapshot bank. 16 * 240 = 3840 bytes of snapshot capacity,
/// enough for the core's `MAX_STATE_LEN` (3314) with headroom; the bank is
/// exactly one 4 KiB sector on ESP32-C3.
pub const BANK_PAGES: usize = 16;
pub const BANKS: usize = 2;
/// Pages in the hot-metadata region (4 KiB on uniform-page chips).
pub const HOT_PAGES: usize = 16;
/// Bytes in the hot-metadata region.
pub const HOT_BYTES: usize = HOT_PAGES * FLASH_PAGE_SIZE;
/// Pages in the whole store region (two snapshot banks + hot region).
pub const STORE_PAGES: usize = BANK_PAGES * BANKS + HOT_PAGES;
/// Total flash bytes reserved for the store (12 KiB).
pub const STORE_BYTES: usize = STORE_PAGES * FLASH_PAGE_SIZE;
/// Largest snapshot the store accepts.
pub const STORE_CAPACITY: usize = BANK_PAGES * PAGE_PAYLOAD;
const _: () = assert!(STORE_CAPACITY >= librekey_core::state::MAX_STATE_LEN);
const _: () = assert!(STORE_BYTES == 12 * 1024);

const MAGIC: [u8; 2] = *b"LK";
const FORMAT_VERSION: u8 = 1;

/// Standard CRC-32 (IEEE 802.3, reflected, poly 0xEDB88320), two slices.
fn crc32(a: &[u8], b: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in a.iter().chain(b.iter()) {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Minimal flash interface implemented by hardware and by the host fake.
/// All offsets are relative to the start of the store address space (see
/// [`PageFlash::bank_offset`]).
///
/// The defaults describe a fully contiguous store made of 256-byte erase
/// units (CH32V203). Flash families with coarser erase granularity or with
/// separate sectors per bank override [`PageFlash::bank_offset`] and
/// [`PageFlash::erase_size`]:
///
/// * sector-erase NOR (ESP32-C3, RP2040): banks stay contiguous, but
///   `erase_size` is 4 KiB so a bank is erased with one sector-erase call;
/// * large-sector MCU flash (STM32F4, 128 KiB sectors): each bank lives at
///   the start of its own sector ([`PageFlash::bank_offset`] returns
///   `bank * SECTOR_SIZE`), so erasing the inactive bank never touches the
///   active snapshot.
pub trait PageFlash {
    /// Number of 256-byte pages per snapshot bank. Chips with a tighter code
    /// region (CH32V203) may shrink this as long as one bank still holds a
    /// maximum-size snapshot. Defaults to [`BANK_PAGES`].
    const BANK_PAGES: usize = crate::BANK_PAGES;
    /// Number of 256-byte hot-record pages. Defaults to [`HOT_PAGES`].
    const HOT_PAGES: usize = crate::HOT_PAGES;

    /// Copy flash contents at `offset` into `out`.
    fn read(&mut self, offset: usize, out: &mut [u8]);
    /// Program one 256-byte page. The page must be in the erased state.
    fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError>;
    /// Erase the flash erase unit (at least one 256-byte page) containing
    /// `offset` back to the erased state.
    fn erase(&mut self, offset: usize) -> Result<(), StorageError>;
    /// Offset of `bank` in the store address space. Banks must never share an
    /// erase unit with each other or with firmware code. Default: contiguous
    /// [`BANK_PAGES`] × 256-byte banks.
    fn bank_offset(&self, bank: usize) -> usize {
        bank * Self::BANK_PAGES * FLASH_PAGE_SIZE
    }
    /// Erase granularity in bytes. [`PageFlash::erase`] erases the whole unit
    /// containing the offset; the store steps by this size when clearing a
    /// bank so every unit is erased exactly once. Default: 256 bytes.
    fn erase_size(&self) -> usize {
        FLASH_PAGE_SIZE
    }
    /// Offset of the hot-metadata region in the store address space. It must
    /// never share an erase unit with either snapshot bank. Default: directly
    /// after the two banks (`8192`).
    fn hot_offset(&self) -> usize {
        BANKS * Self::BANK_PAGES * FLASH_PAGE_SIZE
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct PageHeader {
    page_index: u8,
    seq: u32,
    total_pages: u16,
    total_len: u16,
}

fn encode_page(h: &PageHeader, payload: &[u8; PAGE_PAYLOAD], out: &mut [u8; FLASH_PAGE_SIZE]) {
    out[0] = MAGIC[0];
    out[1] = MAGIC[1];
    out[2] = FORMAT_VERSION;
    out[3] = h.page_index;
    out[4..8].copy_from_slice(&h.seq.to_le_bytes());
    out[8..10].copy_from_slice(&h.total_pages.to_le_bytes());
    out[10..12].copy_from_slice(&h.total_len.to_le_bytes());
    let crc = crc32(&out[..12], payload);
    out[12..16].copy_from_slice(&crc.to_le_bytes());
    out[16..].copy_from_slice(payload);
}

fn decode_page(page: &[u8; FLASH_PAGE_SIZE]) -> Option<PageHeader> {
    if page[0] != MAGIC[0] || page[1] != MAGIC[1] || page[2] != FORMAT_VERSION {
        return None;
    }
    let page_index = page[3];
    let seq = u32::from_le_bytes([page[4], page[5], page[6], page[7]]);
    let total_pages = u16::from_le_bytes([page[8], page[9]]);
    let total_len = u16::from_le_bytes([page[10], page[11]]);
    let stored_crc = u32::from_le_bytes([page[12], page[13], page[14], page[15]]);
    let total_pages = total_pages as usize;
    let total_len = total_len as usize;
    if total_pages == 0 || total_pages > BANK_PAGES || page_index as usize >= total_pages {
        return None;
    }
    if total_len == 0 || total_len > total_pages * PAGE_PAYLOAD {
        return None;
    }
    // The last page must carry at least one byte, otherwise total_pages is wrong.
    if total_len <= (total_pages - 1) * PAGE_PAYLOAD {
        return None;
    }
    if crc32(&page[..12], &page[16..]) != stored_crc {
        return None;
    }
    Some(PageHeader {
        page_index,
        seq,
        total_pages: total_pages as u16,
        total_len: total_len as u16,
    })
}

const HOT_MAGIC: [u8; 2] = *b"LH";
const HOT_VERSION: u8 = 1;
/// Header bytes before the hot payload: magic(2) + version(1). Records are
/// appended in page order, so the newest valid page is simply the last one.
const HOT_HEADER_LEN: usize = 3;
/// Payload offset inside a hot page.
const HOT_PAYLOAD_OFF: usize = HOT_HEADER_LEN;
/// CRC is stored right after the payload.
const HOT_CRC_OFF: usize = HOT_PAYLOAD_OFF + HOT_DATA_LEN;
const _: () = assert!(HOT_CRC_OFF + 4 <= FLASH_PAGE_SIZE);

fn encode_hot_page(data: &[u8; HOT_DATA_LEN], out: &mut [u8; FLASH_PAGE_SIZE]) {
    out[0] = HOT_MAGIC[0];
    out[1] = HOT_MAGIC[1];
    out[2] = HOT_VERSION;
    out[HOT_PAYLOAD_OFF..HOT_PAYLOAD_OFF + HOT_DATA_LEN].copy_from_slice(data);
    let crc = crc32(&out[..HOT_CRC_OFF], &[]);
    out[HOT_CRC_OFF..HOT_CRC_OFF + 4].copy_from_slice(&crc.to_le_bytes());
}

fn decode_hot_page(page: &[u8; FLASH_PAGE_SIZE]) -> Option<[u8; HOT_DATA_LEN]> {
    if page[0] != HOT_MAGIC[0] || page[1] != HOT_MAGIC[1] || page[2] != HOT_VERSION {
        return None;
    }
    let stored_crc =
        u32::from_le_bytes([page[HOT_CRC_OFF], page[HOT_CRC_OFF + 1], page[HOT_CRC_OFF + 2], page[HOT_CRC_OFF + 3]]);
    if crc32(&page[..HOT_CRC_OFF], &[]) != stored_crc {
        return None;
    }
    let mut data = [0u8; HOT_DATA_LEN];
    data.copy_from_slice(&page[HOT_PAYLOAD_OFF..HOT_PAYLOAD_OFF + HOT_DATA_LEN]);
    Some(data)
}

/// CH32V203 flash erased state reads back as 0xE339_E339 per word (and some
/// parts/versions read 0xFF); accept both when deciding if a page is free.
fn is_erased(page: &[u8; FLASH_PAGE_SIZE]) -> bool {
    page.chunks_exact(4).all(|w| {
        let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
        v == 0xFFFF_FFFF || v == 0xE339_E339
    })
}

#[derive(Clone, Copy, Debug)]
struct Active {
    bank: usize,
    start_page: usize,
    len: usize,
    seq: u32,
}

struct Pending {
    bank: usize,
    start_page: usize,
    max_pages: usize,
    seq: u32,
    total_len: usize,
    total_pages: usize,
    next_core_page: usize,
    next_flash_page: usize,
    buf: [u8; PAGE_PAYLOAD],
    buf_len: usize,
    bytes_written: usize,
}

impl Pending {
    fn core_pages(&self) -> usize {
        self.total_len.div_ceil(PAGE_SIZE)
    }

    fn flush_page(
        &mut self,
        flash: &mut impl PageFlash,
        cursor_page: &mut usize,
    ) -> Result<(), StorageError> {
        if self.next_flash_page >= self.total_pages || self.next_flash_page >= self.max_pages {
            return Err(StorageError::Full);
        }
        let payload = core::mem::replace(&mut self.buf, [0u8; PAGE_PAYLOAD]);
        let header = PageHeader {
            page_index: self.next_flash_page as u8,
            seq: self.seq,
            total_pages: self.total_pages as u16,
            total_len: self.total_len as u16,
        };
        let mut raw = [0u8; FLASH_PAGE_SIZE];
        encode_page(&header, &payload, &mut raw);
        let offset = flash.bank_offset(self.bank)
            + (self.start_page + self.next_flash_page) * FLASH_PAGE_SIZE;
        flash.program(offset, &raw)?;
        self.next_flash_page += 1;
        *cursor_page = self.start_page + self.next_flash_page;
        self.buf_len = 0;
        self.buf = [0u8; PAGE_PAYLOAD];
        Ok(())
    }

    fn feed(
        &mut self,
        bytes: &[u8],
        flash: &mut impl PageFlash,
        cursor_page: &mut usize,
    ) -> Result<(), StorageError> {
        for &b in bytes {
            self.buf[self.buf_len] = b;
            self.buf_len += 1;
            if self.buf_len == PAGE_PAYLOAD {
                self.flush_page(flash, cursor_page)?;
            }
        }
        Ok(())
    }
}

/// Flash-backed [`Storage`] for the CH32V203.
pub struct FlashStore<F: PageFlash> {
    flash: F,
    active: Option<Active>,
    /// Sequence number of the active snapshot (0 when empty).
    seq: u32,
    /// Bank where the next commit appends.
    cursor_bank: usize,
    /// First free page inside `cursor_bank`.
    cursor_page: usize,
    state_len: usize,
    pending: Option<Pending>,
    /// Latest hot metadata record cached from the hot region.
    hot: Option<[u8; HOT_DATA_LEN]>,
    /// First hot page that may still be erased.
    hot_cursor: usize,
}

impl<F: PageFlash> FlashStore<F> {
    /// Create the store and recover the newest complete snapshot.
    pub fn new(flash: F) -> Self {
        let mut store = Self {
            flash,
            active: None,
            seq: 0,
            cursor_bank: 0,
            cursor_page: 0,
            state_len: 0,
            pending: None,
            hot: None,
            hot_cursor: 0,
        };
        store.rescan();
        store.rescan_hot();
        store
    }

    /// Consume the store and return the underlying flash access.
    pub fn into_inner(self) -> F {
        self.flash
    }

    /// Scan the whole store region and locate the newest complete snapshot.
    fn rescan(&mut self) {
        let mut best: Option<Active> = None;
        let mut raw = [0u8; FLASH_PAGE_SIZE];
        for bank in 0..BANKS {
            let bank_base = self.flash.bank_offset(bank);
            for start in 0..F::BANK_PAGES {
                self.flash
                    .read(bank_base + start * FLASH_PAGE_SIZE, &mut raw);
                let Some(first) = decode_page(&raw) else {
                    continue;
                };
                if first.page_index != 0 {
                    continue;
                }
                let pages = first.total_pages as usize;
                if start + pages > F::BANK_PAGES {
                    continue;
                }
                let mut complete = true;
                for j in 1..pages {
                    self.flash
                        .read(bank_base + (start + j) * FLASH_PAGE_SIZE, &mut raw);
                    match decode_page(&raw) {
                        Some(h)
                            if h.page_index as usize == j
                                && h.seq == first.seq
                                && h.total_pages == first.total_pages
                                && h.total_len == first.total_len => {}
                        _ => {
                            complete = false;
                            break;
                        }
                    }
                }
                if !complete {
                    continue;
                }
                let cand = Active {
                    bank,
                    start_page: start,
                    len: first.total_len as usize,
                    seq: first.seq,
                };
                if best.as_ref().is_none_or(|b| cand.seq > b.seq) {
                    best = Some(cand);
                }
            }
        }

        self.active = best;
        self.seq = best.map(|b| b.seq).unwrap_or(0);
        self.state_len = best.map(|b| b.len).unwrap_or(0);
        self.pending = None;

        // The next commit appends in the active snapshot's bank (or bank 0 when
        // nothing is stored), right after the last non-erased page so that
        // partial writes from an interrupted commit are never reprogrammed.
        let bank = best.map(|b| b.bank).unwrap_or(0);
        let bank_base = self.flash.bank_offset(bank);
        let mut last_used: Option<usize> = None;
        for page in 0..F::BANK_PAGES {
            self.flash
                .read(bank_base + page * FLASH_PAGE_SIZE, &mut raw);
            if !is_erased(&raw) {
                last_used = Some(page);
            }
        }
        self.cursor_bank = bank;
        self.cursor_page = last_used.map(|p| p + 1).unwrap_or(0);
    }

    /// Locate the newest valid hot record (highest `seq`) and set the write
    /// cursor past it. Torn/invalid pages before the cursor are skipped by
    /// [`Storage::write_hot`]; anything after the cursor is treated as free.
    fn rescan_hot(&mut self) {
        let base = self.flash.hot_offset();
        let mut raw = [0u8; FLASH_PAGE_SIZE];
        let mut latest: Option<[u8; HOT_DATA_LEN]> = None;
        let mut cursor = 0;
        for page in 0..F::HOT_PAGES {
            self.flash
                .read(base + page * FLASH_PAGE_SIZE, &mut raw);
            if is_erased(&raw) {
                break;
            }
            if let Some(data) = decode_hot_page(&raw) {
                latest = Some(data);
            }
            cursor = page + 1;
        }
        self.hot = latest;
        self.hot_cursor = cursor;
    }

    /// Erase every erase unit that overlaps the hot region.
    fn erase_hot_region(&mut self) -> Result<(), StorageError> {
        let base = self.flash.hot_offset();
        let unit = core::cmp::max(self.flash.erase_size(), FLASH_PAGE_SIZE);
        let mut off = base;
        let span = F::HOT_PAGES * FLASH_PAGE_SIZE;
        while off < base + span {
            self.flash.erase(off)?;
            off += unit;
        }
        Ok(())
    }

    /// Erase every erase unit that overlaps `bank`. Banks are the unit of
    /// atomic switching, so hardware must never map two banks to one erase
    /// unit (see [`PageFlash::bank_offset`]).
    fn erase_bank(&mut self, bank: usize) -> Result<(), StorageError> {
        let base = self.flash.bank_offset(bank);
        let span = F::BANK_PAGES * FLASH_PAGE_SIZE;
        let unit = core::cmp::max(self.flash.erase_size(), FLASH_PAGE_SIZE);
        let mut off = base;
        while off < base + span {
            self.flash.erase(off)?;
            off += unit;
        }
        Ok(())
    }
}

impl<F: PageFlash> Storage for FlashStore<F> {
    fn capacity(&self) -> usize {
        F::BANK_PAGES * PAGE_PAYLOAD
    }

    fn state_len(&mut self) -> usize {
        self.state_len
    }

    fn begin_commit(&mut self, total_len: usize) -> Result<(), StorageError> {
        // A new commit implicitly aborts any unfinished one.
        self.pending = None;
        let capacity = F::BANK_PAGES * PAGE_PAYLOAD;
        if total_len == 0 || total_len > capacity {
            return Err(StorageError::Full);
        }
        let total_pages = total_len.div_ceil(PAGE_PAYLOAD);
        debug_assert!(total_pages <= F::BANK_PAGES);

        let (bank, start_page) = if self.cursor_page + total_pages <= F::BANK_PAGES {
            (self.cursor_bank, self.cursor_page)
        } else {
            let other = 1 - self.cursor_bank;
            self.erase_bank(other)?;
            self.cursor_bank = other;
            self.cursor_page = 0;
            (other, 0)
        };

        self.pending = Some(Pending {
            bank,
            start_page,
            max_pages: F::BANK_PAGES,
            seq: self.seq.wrapping_add(1).max(1),
            total_len,
            total_pages,
            next_core_page: 0,
            next_flash_page: 0,
            buf: [0u8; PAGE_PAYLOAD],
            buf_len: 0,
            bytes_written: 0,
        });
        Ok(())
    }

    fn write_page(&mut self, index: usize, page: &[u8; PAGE_SIZE]) -> Result<(), StorageError> {
        let Some(p) = self.pending.as_mut() else {
            return Err(StorageError::Io);
        };
        if index != p.next_core_page {
            return Err(StorageError::Io);
        }
        let start = index * PAGE_SIZE;
        if start >= p.total_len {
            return Err(StorageError::Io);
        }
        let len = core::cmp::min(PAGE_SIZE, p.total_len - start);
        let mut cursor_page = self.cursor_page;
        let res = p.feed(&page[..len], &mut self.flash, &mut cursor_page);
        self.cursor_page = cursor_page;
        if let Err(e) = res {
            // Skip the page that failed to program and abandon this commit.
            self.cursor_page = p.start_page + p.next_flash_page + 1;
            self.pending = None;
            return Err(e);
        }
        p.next_core_page += 1;
        p.bytes_written += len;
        Ok(())
    }

    fn finish_commit(&mut self) -> Result<(), StorageError> {
        let Some(mut p) = self.pending.take() else {
            return Err(StorageError::Io);
        };
        if p.bytes_written != p.total_len || p.next_core_page != p.core_pages() {
            return Err(StorageError::Io);
        }
        if p.buf_len > 0 {
            let mut cursor_page = self.cursor_page;
            p.flush_page(&mut self.flash, &mut cursor_page)?;
            self.cursor_page = cursor_page;
        }
        if p.next_flash_page != p.total_pages {
            return Err(StorageError::Io);
        }
        self.active = Some(Active {
            bank: p.bank,
            start_page: p.start_page,
            len: p.total_len,
            seq: p.seq,
        });
        self.seq = p.seq;
        self.state_len = p.total_len;
        Ok(())
    }

    fn abort_commit(&mut self) {
        self.pending = None;
    }

    fn read_state(&mut self, offset: usize, out: &mut [u8]) -> Result<usize, StorageError> {
        let Some(a) = self.active else { return Ok(0) };
        if offset >= a.len {
            return Ok(0);
        }
        let n = core::cmp::min(out.len(), a.len - offset);
        let bank_base = self.flash.bank_offset(a.bank);
        let mut done = 0;
        while done < n {
            let pos = offset + done;
            let page = a.start_page + pos / PAGE_PAYLOAD;
            let within = pos % PAGE_PAYLOAD;
            let take = core::cmp::min(n - done, PAGE_PAYLOAD - within);
            let flash_off = bank_base + page * FLASH_PAGE_SIZE + FLASH_HEADER_SIZE + within;
            self.flash.read(flash_off, &mut out[done..done + take]);
            done += take;
        }
        Ok(n)
    }

    fn wipe(&mut self) -> Result<(), StorageError> {
        self.pending = None;
        // Erase the active snapshot's bank first so an interrupted wipe cannot
        // leave the old snapshot looking valid; then clear both banks.
        let mut first_err: Option<StorageError> = None;
        if let Some(a) = self.active.take() {
            if let Err(e) = self.erase_bank(a.bank) {
                first_err.get_or_insert(e);
            }
        }
        for bank in 0..BANKS {
            if let Err(e) = self.erase_bank(bank) {
                first_err.get_or_insert(e);
            }
        }
        if let Err(e) = self.erase_hot_region() {
            first_err.get_or_insert(e);
        }
        self.seq = 0;
        self.state_len = 0;
        self.cursor_bank = 0;
        self.cursor_page = 0;
        self.hot = None;
        self.hot_cursor = 0;
        match first_err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn supports_hot(&self) -> bool {
        true
    }

    fn write_hot(&mut self, data: &[u8; HOT_DATA_LEN]) -> Result<(), StorageError> {
        let base = self.flash.hot_offset();
        let mut raw = [0u8; FLASH_PAGE_SIZE];
        let mut page = self.hot_cursor;
        while page < F::HOT_PAGES {
            self.flash
                .read(base + page * FLASH_PAGE_SIZE, &mut raw);
            if is_erased(&raw) {
                let mut encoded = [0u8; FLASH_PAGE_SIZE];
                encode_hot_page(data, &mut encoded);
                self.flash
                    .program(base + page * FLASH_PAGE_SIZE, &encoded)?;
                self.hot = Some(*data);
                self.hot_cursor = page + 1;
                return Ok(());
            }
            page += 1;
        }
        Err(StorageError::Full)
    }

    fn read_hot(&mut self, out: &mut [u8; HOT_DATA_LEN]) -> bool {
        match self.hot {
            Some(h) => {
                *out = h;
                true
            }
            None => false,
        }
    }

    fn clear_hot(&mut self) -> Result<(), StorageError> {
        let r = self.erase_hot_region();
        self.hot = None;
        self.hot_cursor = 0;
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    extern crate std;
    use std::vec;
    use std::vec::Vec;

    /// Host fake: 8 KiB of pages with CH32V203's 0xE339_E339 erased pattern.
    /// Programming a non-erased page fails, mirroring NOR flash semantics.
    struct FakeFlash {
        pages: Vec<[u8; FLASH_PAGE_SIZE]>,
        erases: usize,
        programs: usize,
    }

    impl FakeFlash {
        fn new() -> Self {
            let mut erased = [0u8; FLASH_PAGE_SIZE];
            for chunk in erased.chunks_exact_mut(4) {
                chunk.copy_from_slice(&0xE339_E339u32.to_le_bytes());
            }
            Self {
                pages: vec![erased; STORE_PAGES],
                erases: 0,
                programs: 0,
            }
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

        fn program(
            &mut self,
            offset: usize,
            data: &[u8; FLASH_PAGE_SIZE],
        ) -> Result<(), StorageError> {
            assert_eq!(offset % FLASH_PAGE_SIZE, 0);
            let page = &mut self.pages[offset / FLASH_PAGE_SIZE];
            assert!(
                is_erased(page),
                "program to non-erased page {}",
                offset / FLASH_PAGE_SIZE
            );
            *page = *data;
            self.programs += 1;
            Ok(())
        }

        fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
            assert_eq!(offset % FLASH_PAGE_SIZE, 0);
            let mut erased = [0u8; FLASH_PAGE_SIZE];
            for chunk in erased.chunks_exact_mut(4) {
                chunk.copy_from_slice(&0xE339_E339u32.to_le_bytes());
            }
            self.pages[offset / FLASH_PAGE_SIZE] = erased;
            self.erases += 1;
            Ok(())
        }
    }

    fn commit<F: PageFlash>(store: &mut FlashStore<F>, data: &[u8]) {
        store.begin_commit(data.len()).unwrap();
        let mut page = [0u8; PAGE_SIZE];
        for (i, chunk) in data.chunks(PAGE_SIZE).enumerate() {
            page.fill(0);
            page[..chunk.len()].copy_from_slice(chunk);
            store.write_page(i, &page).unwrap();
        }
        store.finish_commit().unwrap();
    }

    fn read_all<F: PageFlash>(store: &mut FlashStore<F>) -> Vec<u8> {
        let len = store.state_len();
        let mut out = vec![0u8; len];
        // Read in awkward chunk sizes to cross page boundaries.
        let mut off = 0;
        while off < len {
            let n = core::cmp::min(37, len - off);
            let got = store.read_state(off, &mut out[off..off + n]).unwrap();
            assert_eq!(got, n);
            off += n;
        }
        assert_eq!(store.read_state(len, &mut [0u8; 8]).unwrap(), 0);
        out
    }

    /// Drop the store and create a fresh one from the same flash: simulates a
    /// reboot / power cycle.
    fn reboot<F: PageFlash>(flash: F) -> FlashStore<F> {
        FlashStore::new(flash)
    }

    #[test]
    fn empty_store_reads_nothing() {
        let mut s = FlashStore::new(FakeFlash::new());
        assert_eq!(s.capacity(), STORE_CAPACITY);
        assert!(STORE_CAPACITY >= librekey_core::state::MAX_STATE_LEN);
        assert_eq!(s.state_len(), 0);
        let mut buf = [0u8; 16];
        assert_eq!(s.read_state(0, &mut buf).unwrap(), 0);
    }

    #[test]
    fn commit_and_recover_across_reboot() {
        let mut s = FlashStore::new(FakeFlash::new());
        let data: Vec<u8> = (0..600u32).map(|i| (i * 7) as u8).collect();
        commit(&mut s, &data);
        assert_eq!(s.state_len(), 600);
        assert_eq!(read_all(&mut s), data);

        let mut s = reboot(s.into_inner());
        assert_eq!(s.state_len(), 600);
        assert_eq!(read_all(&mut s), data);
    }

    #[test]
    fn exact_capacity_roundtrip() {
        // STORE_CAPACITY covers the core maximum; also test byte counts on the
        // 240-byte flash page boundary and the full store capacity.
        for len in [librekey_core::state::MAX_STATE_LEN, 240, 480, STORE_CAPACITY] {
            let data: Vec<u8> = (0..len).map(|i| (i % 251) as u8).collect();
            let mut s = FlashStore::new(FakeFlash::new());
            commit(&mut s, &data);
            assert_eq!(s.state_len(), len);
            assert_eq!(read_all(&mut s), data);
            let mut s = reboot(s.into_inner());
            assert_eq!(s.state_len(), len);
            assert_eq!(read_all(&mut s), data);
        }

        // One byte over capacity is rejected.
        let mut s = FlashStore::new(FakeFlash::new());
        assert_eq!(s.begin_commit(STORE_CAPACITY + 1), Err(StorageError::Full));
        assert_eq!(s.begin_commit(0), Err(StorageError::Full));
    }

    #[test]
    fn multiple_commits_keep_newest() {
        let mut s = FlashStore::new(FakeFlash::new());
        for i in 0..5u8 {
            let data = vec![i; 100 + i as usize * 50];
            commit(&mut s, &data);
            assert_eq!(read_all(&mut s), data);
        }
        let last = vec![9u8; 300];
        commit(&mut s, &last);
        let mut s = reboot(s.into_inner());
        assert_eq!(read_all(&mut s), last);
    }

    #[test]
    fn torn_commit_keeps_previous_snapshot() {
        let mut s = FlashStore::new(FakeFlash::new());
        let old = vec![0x11u8; 500];
        commit(&mut s, &old);

        // Start a new snapshot, write one core page, then lose power (reboot
        // from the same flash without finish_commit).
        let new = vec![0x22u8; 700];
        s.begin_commit(new.len()).unwrap();
        let mut page = [0u8; PAGE_SIZE];
        page.copy_from_slice(&new[..PAGE_SIZE]);
        s.write_page(0, &page).unwrap();
        let mut s = reboot(s.into_inner());
        assert_eq!(read_all(&mut s), old);

        // The store skips past the torn pages and can still commit.
        commit(&mut s, &new);
        assert_eq!(read_all(&mut s), new);
        let mut s = reboot(s.into_inner());
        assert_eq!(read_all(&mut s), new);
    }

    #[test]
    fn abort_commit_leaves_previous_and_allows_next() {
        let mut s = FlashStore::new(FakeFlash::new());
        let old = vec![1u8; 400];
        commit(&mut s, &old);

        let rejected = vec![2u8; 800];
        s.begin_commit(rejected.len()).unwrap();
        let mut page = [0u8; PAGE_SIZE];
        for i in 0..3 {
            page.copy_from_slice(&rejected[i * PAGE_SIZE..(i + 1) * PAGE_SIZE]);
            s.write_page(i, &page).unwrap();
        }
        s.abort_commit();
        assert_eq!(read_all(&mut s), old);

        let next = vec![3u8; 450];
        commit(&mut s, &next);
        assert_eq!(read_all(&mut s), next);

        let mut s = reboot(s.into_inner());
        assert_eq!(read_all(&mut s), next);
    }

    #[test]
    fn bank_rotation_keeps_atomicity() {
        let mut s = FlashStore::new(FakeFlash::new());
        // Each commit is 7 flash pages (1600 bytes) so two fit per bank and
        // the third forces a bank switch.
        let mut snapshots = Vec::new();
        for i in 0..12u8 {
            let data: Vec<u8> = (0..1600)
                .map(|j| i.wrapping_mul(31).wrapping_add(j as u8))
                .collect();
            commit(&mut s, &data);
            assert_eq!(read_all(&mut s), data);

            // Simulate a reboot at every step: the newest snapshot must win.
            let s2 = reboot(s.into_inner());
            s = s2;
            assert_eq!(read_all(&mut s), data);
            snapshots.push(data);
        }
        assert!(s.into_inner().erases > 0);
        assert!(!snapshots.is_empty());
    }

    #[test]
    fn power_loss_while_switching_bank_keeps_old_snapshot() {
        let mut s = FlashStore::new(FakeFlash::new());
        // Fill bank 0 with a 14-page snapshot, then leave room for only one
        // more small commit which does not fit -> switch erases bank 1 first.
        let big: Vec<u8> = (0..3300).map(|i| i as u8).collect();
        commit(&mut s, &big);
        assert_eq!(read_all(&mut s), big);

        // New commit must go to bank 1 (erasing it), but we cut power after
        // the first page: old snapshot must still be recoverable.
        let new_data: Vec<u8> = vec![0x5A; 500];
        s.begin_commit(new_data.len()).unwrap();
        let mut page = [0u8; PAGE_SIZE];
        page[..PAGE_SIZE].copy_from_slice(&new_data[..PAGE_SIZE]);
        s.write_page(0, &page).unwrap();
        let mut s = reboot(s.into_inner());
        assert_eq!(read_all(&mut { s }), big);
    }

    #[test]
    fn wipe_clears_everything() {
        let mut s = FlashStore::new(FakeFlash::new());
        let data = vec![7u8; 1000];
        commit(&mut s, &data);
        s.wipe().unwrap();
        assert_eq!(s.state_len(), 0);
        assert_eq!(read_all(&mut s), Vec::<u8>::new());
        let mut s = reboot(s.into_inner());
        assert_eq!(s.state_len(), 0);
        let again = vec![8u8; 300];
        commit(&mut s, &again);
        assert_eq!(read_all(&mut s), again);
        let mut s = reboot(s.into_inner());
        assert_eq!(read_all(&mut s), again);
    }

    #[test]
    fn corrupted_last_page_rejects_new_snapshot() {
        let mut s = FlashStore::new(FakeFlash::new());
        let old = vec![0xAAu8; 300];
        commit(&mut s, &old);
        let new = vec![0xBBu8; 600];
        commit(&mut s, &new);
        // New snapshot occupies pages 2..4 of bank 0 (300 bytes = 2 pages,
        // 600 bytes = 3 pages); flip one payload byte in its last page.
        let mut flash = s.into_inner();
        flash.pages[4][200] ^= 0xFF;
        let mut s = reboot(flash);
        assert_eq!(read_all(&mut s), old);
    }

    /// Fake for flashes with 4 KiB erase sectors where bank 0 and bank 1 live
    /// in separate sectors (bank_stride = 2 sectors, leaving a gap between
    /// them like STM32F4's 128 KiB sectors reserved for the store).
    struct SectorFlash {
        units: Vec<[u8; SECTOR]>, // 4 KiB erase units, 32 pages each
        erases: usize,
    }

    const SECTOR: usize = 4096;
    const BANK_STRIDE: usize = SECTOR * 2;

    impl SectorFlash {
        fn new() -> Self {
            // 4 sector units for the two separated banks + 2 for the hot region.
            Self { units: vec![[0xFFu8; SECTOR]; 6], erases: 0 }
        }
        fn unit_of(&self, offset: usize) -> usize {
            offset / SECTOR
        }
        fn span(&self) -> usize {
            self.units.len() * SECTOR
        }
    }

    impl PageFlash for SectorFlash {
        fn hot_offset(&self) -> usize {
            // Two bank strides in, in its own sector(s).
            BANK_STRIDE * 2
        }

        fn read(&mut self, offset: usize, out: &mut [u8]) {
            assert!(offset + out.len() <= self.span());
            let mut done = 0;
            while done < out.len() {
                let pos = offset + done;
                let unit = self.unit_of(pos);
                let within = pos % SECTOR;
                let n = core::cmp::min(SECTOR - within, out.len() - done);
                out[done..done + n].copy_from_slice(&self.units[unit][within..within + n]);
                done += n;
            }
        }

        fn program(&mut self, offset: usize, data: &[u8; FLASH_PAGE_SIZE]) -> Result<(), StorageError> {
            assert_eq!(offset % FLASH_PAGE_SIZE, 0);
            let unit = self.unit_of(offset);
            let within = offset % SECTOR;
            let page: &mut [u8] = &mut self.units[unit][within..within + FLASH_PAGE_SIZE];
            assert!(page.iter().all(|&b| b == 0xFF), "program to non-erased page");
            page.copy_from_slice(data);
            Ok(())
        }

        fn erase(&mut self, offset: usize) -> Result<(), StorageError> {
            assert_eq!(offset % SECTOR, 0, "erase must hit a sector start");
            let unit = self.unit_of(offset);
            self.units[unit] = [0xFFu8; SECTOR];
            self.erases += 1;
            Ok(())
        }

        fn bank_offset(&self, bank: usize) -> usize {
            bank * BANK_STRIDE
        }

        fn erase_size(&self) -> usize {
            SECTOR
        }
    }

    #[test]
    fn separated_sector_banks_erase_once_per_bank() {
        let mut s = FlashStore::new(SectorFlash::new());
        let mut erases_seen = 0;
        for i in 0..10u8 {
            let data: Vec<u8> = (0..1500)
                .map(|j| i.wrapping_mul(29).wrapping_add(j as u8))
                .collect();
            commit(&mut s, &data);
            assert_eq!(read_all(&mut s), data);
            // Reboot every step: the newest snapshot must always be intact.
            let flash = s.into_inner();
            assert!(flash.erases - erases_seen <= 1, "a bank switch erases one sector");
            erases_seen = flash.erases;
            s = reboot(flash);
            assert_eq!(read_all(&mut s), data);
        }
        assert!(erases_seen >= 3, "snapshots must rotate banks");
        s.wipe().unwrap();
        assert_eq!(s.state_len(), 0);
        let data = vec![0x42u8; 500];
        commit(&mut s, &data);
        assert_eq!(read_all(&mut s), data);
        assert_eq!(read_all(&mut reboot(s.into_inner())), data);
    }

    fn hot_data(v: u32, retries: u8, epoch: u32) -> [u8; HOT_DATA_LEN] {
        let mut d = [0u8; HOT_DATA_LEN];
        d[0..4].copy_from_slice(&v.to_le_bytes());
        d[4] = retries;
        d[8..12].copy_from_slice(&epoch.to_le_bytes());
        d
    }

    #[test]
    fn hot_appends_survive_reboot_and_pick_newest() {
        let mut s = FlashStore::new(FakeFlash::new());
        let mut out = [0u8; HOT_DATA_LEN];
        assert!(!s.read_hot(&mut out));

        let a = hot_data(1, 8, 2);
        let b = hot_data(9, 3, 2);
        s.write_hot(&a).unwrap();
        s.write_hot(&b).unwrap();
        assert!(s.read_hot(&mut out));
        assert_eq!(out, b);

        // Rebooting rescans the hot region and keeps the newest record; the
        // snapshot banks are untouched by hot writes.
        let mut s = reboot(s.into_inner());
        assert_eq!(s.state_len(), 0);
        assert!(s.read_hot(&mut out));
        assert_eq!(out, b);
        let c = hot_data(10, 2, 2);
        s.write_hot(&c).unwrap();
        let mut s = reboot(s.into_inner());
        assert!(s.read_hot(&mut out));
        assert_eq!(out, c);
    }

    #[test]
    fn hot_region_full_returns_full_without_losing_latest() {
        let mut s = FlashStore::new(FakeFlash::new());
        for i in 1..=HOT_PAGES as u32 {
            s.write_hot(&hot_data(i, 5, 1)).unwrap();
        }
        // Full: write_hot refuses instead of erasing; the latest record stays.
        assert_eq!(s.write_hot(&hot_data(99, 1, 1)), Err(StorageError::Full));
        let mut s = reboot(s.into_inner());
        let mut out = [0u8; HOT_DATA_LEN];
        assert!(s.read_hot(&mut out));
        assert_eq!(out, hot_data(HOT_PAGES as u32, 5, 1));

        // Only an explicit clear (after a full snapshot commit) frees the region.
        s.clear_hot().unwrap();
        assert!(!s.read_hot(&mut out));
        s.write_hot(&hot_data(100, 7, 2)).unwrap();
        assert!(s.read_hot(&mut out));
        assert_eq!(out, hot_data(100, 7, 2));
    }

    #[test]
    fn hot_skips_torn_page_and_keeps_previous_record() {
        let mut s = FlashStore::new(FakeFlash::new());
        let a = hot_data(3, 8, 1);
        let b = hot_data(4, 2, 1);
        s.write_hot(&a).unwrap();
        // Tear the next write: program garbage into the next hot page.
        let mut flash = s.into_inner();
        let hot_base = flash.hot_offset();
        let bad = [0xAAu8; FLASH_PAGE_SIZE];
        flash.program(hot_base + FLASH_PAGE_SIZE, &bad).unwrap();
        let mut s = reboot(flash);
        let mut out = [0u8; HOT_DATA_LEN];
        assert!(s.read_hot(&mut out));
        assert_eq!(out, a);
        // The next write skips the torn page instead of failing.
        s.write_hot(&b).unwrap();
        let mut s = reboot(s.into_inner());
        assert!(s.read_hot(&mut out));
        assert_eq!(out, b);
    }

    #[test]
    fn wipe_clears_hot_record_too() {
        let mut s = FlashStore::new(FakeFlash::new());
        s.write_hot(&hot_data(7, 4, 1)).unwrap();
        s.wipe().unwrap();
        let mut out = [0u8; HOT_DATA_LEN];
        assert!(!s.read_hot(&mut out));
        let mut s = reboot(s.into_inner());
        assert!(!s.read_hot(&mut out));
    }
}
