use super::*;
use crate::testutil::FakeFlash;
extern crate std;
use std::vec;
use std::vec::Vec;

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
    const { assert!(STORE_CAPACITY >= librekey_core::state::MAX_STATE_LEN) };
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
    for len in [
        librekey_core::state::MAX_STATE_LEN,
        240,
        480,
        STORE_CAPACITY,
    ] {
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
    assert!(s.into_inner().erases() > 0);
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
    flash.page_mut(4)[200] ^= 0xFF;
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
        // Two separated bank strides + hot sector + two large-blob sectors.
        Self {
            units: vec![[0xFFu8; SECTOR]; 7],
            erases: 0,
        }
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
        assert!(
            page.iter().all(|&b| b == 0xFF),
            "program to non-erased page"
        );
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
        assert!(
            flash.erases - erases_seen <= 1,
            "a bank switch erases one sector"
        );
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

#[test]
fn large_blob_uses_dedicated_ping_pong_banks_and_falls_back() {
    let mut store = FlashStore::new(FakeFlash::new());
    assert!(store.supports_large_blobs());
    assert_eq!(store.read_large_blob(&mut [0u8; 8]).unwrap(), 0);

    let first = vec![0x11u8; 32];
    store.commit_large_blob(&first).unwrap();
    let mut out = [0u8; 64];
    assert_eq!(store.read_large_blob(&mut out).unwrap(), first.len());
    assert_eq!(&out[..first.len()], first.as_slice());

    // A full-size update goes to the other bank and survives a reboot.
    let second: Vec<u8> = (0..1024u32).map(|i| (i % 251) as u8).collect();
    store.commit_large_blob(&second).unwrap();
    let mut flash = store.into_inner();
    // Corrupt the newest blob record (bank 1) -> reboot must fall back to
    // the previous complete record in bank 0.
    let blob_bank1_page = BANK_PAGES * 2 + HOT_PAGES + LARGE_BLOB_BANK_PAGES;
    flash.page_mut(blob_bank1_page)[100] ^= 0xFF;
    let mut s = reboot(flash);
    out.fill(0);
    assert_eq!(s.read_large_blob(&mut out).unwrap(), first.len());
    assert_eq!(&out[..first.len()], first.as_slice());
    // And a fresh commit can still move forward after the torn record.
    let third = vec![0x33u8; 17];
    s.commit_large_blob(&third).unwrap();
    out.fill(0);
    assert_eq!(s.read_large_blob(&mut out).unwrap(), third.len());
    assert_eq!(&out[..third.len()], third.as_slice());
    // Wipe clears the dedicated blob region too.
    s.wipe().unwrap();
    assert_eq!(s.read_large_blob(&mut out).unwrap(), 0);
}

#[test]
fn damaged_pages_without_a_snapshot_are_flagged() {
    let mut s = FlashStore::new(FakeFlash::new());
    assert!(!s.snapshot_corrupt());
    commit(&mut s, &vec![0x11u8; 500]);
    let s = reboot(s.into_inner());
    assert!(!s.snapshot_corrupt());

    // The only snapshot loses a page: no complete record is left.
    let mut flash = s.into_inner();
    flash.page_mut(0)[100] ^= 0xFF;
    let mut s = reboot(flash);
    assert_eq!(s.state_len(), 0);
    assert!(s.snapshot_corrupt());

    // A successful commit clears the flag, as does a wipe after fresh damage.
    commit(&mut s, &vec![0x22u8; 300]);
    assert!(!s.snapshot_corrupt());
    let mut flash = s.into_inner();
    flash.page_mut(3)[100] ^= 0xFF;
    let mut s = reboot(flash);
    assert!(s.snapshot_corrupt());
    s.wipe().unwrap();
    assert!(!s.snapshot_corrupt());
    assert!(!reboot(s.into_inner()).snapshot_corrupt());
}

#[test]
fn damaged_newest_snapshot_falls_back_until_both_are_damaged() {
    let mut s = FlashStore::new(FakeFlash::new());
    let big: Vec<u8> = (0..3300).map(|i| i as u8).collect();
    commit(&mut s, &big);
    let small = vec![0x5Au8; 500];
    commit(&mut s, &small);

    // The newer record (bank 1) is unreadable, the older one is complete.
    let mut flash = s.into_inner();
    flash.page_mut(BANK_PAGES)[100] ^= 0xFF;
    let mut s = reboot(flash);
    assert_eq!(read_all(&mut s), big);
    assert!(!s.snapshot_corrupt());

    // Damage the older record too: now nothing is readable.
    let mut flash = s.into_inner();
    flash.page_mut(0)[100] ^= 0xFF;
    let mut s = reboot(flash);
    assert_eq!(s.state_len(), 0);
    assert!(s.snapshot_corrupt());
}

#[test]
fn interrupted_first_commit_is_a_fresh_device_unless_a_page_is_torn() {
    let mut s = FlashStore::new(FakeFlash::new());
    s.begin_commit(700).unwrap();
    s.write_page(0, &[0x22u8; PAGE_SIZE]).unwrap();
    let mut s = reboot(s.into_inner());
    assert_eq!(s.state_len(), 0);
    assert!(!s.snapshot_corrupt());
    commit(&mut s, &vec![0x33u8; 300]);
    assert_eq!(read_all(&mut s), vec![0x33u8; 300]);

    // The same commit cut inside a flash page (torn page, CRC mismatch).
    let mut s = FlashStore::new(FakeFlash::new());
    s.begin_commit(700).unwrap();
    s.write_page(0, &[0x22u8; PAGE_SIZE]).unwrap();
    let mut flash = s.into_inner();
    flash.page_mut(1)[200] ^= 0xFF;
    let s = reboot(flash);
    assert!(s.snapshot_corrupt());
}
