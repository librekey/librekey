use super::*;

struct FakeFlash {
    sector: [u8; BOND_SECTOR_SIZE],
    erases: u32,
}

impl FakeFlash {
    fn new() -> Self {
        Self {
            sector: [0xFF; BOND_SECTOR_SIZE],
            erases: 0,
        }
    }

    fn fill_garbage(&mut self, offset: usize, len: usize) {
        for b in &mut self.sector[offset..offset + len] {
            *b = 0x00;
        }
    }
}

impl BondFlash for FakeFlash {
    fn bond_read(&mut self, offset: usize, out: &mut [u8]) -> bool {
        let Some(end) = offset.checked_add(out.len()) else {
            return false;
        };
        if end > self.sector.len() {
            return false;
        }
        out.copy_from_slice(&self.sector[offset..end]);
        true
    }

    fn bond_program(&mut self, offset: usize, data: &[u8]) -> bool {
        let Some(end) = offset.checked_add(data.len()) else {
            return false;
        };
        if end > self.sector.len() || !data.len().is_multiple_of(4) {
            return false;
        }
        for (dst, &src) in self.sector[offset..end].iter_mut().zip(data) {
            if *dst != 0xFF {
                return false;
            }
            *dst = src;
        }
        true
    }

    fn bond_erase(&mut self) -> bool {
        self.sector = [0xFF; BOND_SECTOR_SIZE];
        self.erases += 1;
        true
    }
}

fn sample_bond(addr: [u8; 6], irk: bool) -> BleBond {
    BleBond {
        address: addr,
        address_kind: 1,
        ltk: [0x11; 16],
        irk: irk.then_some([0x22; 16]),
        security_level: 2,
        is_bonded: true,
    }
}

#[test]
fn record_fits_sector_with_multiple_slots() {
    assert_eq!(RECORD_SIZE, 352);
    assert_eq!(SLOTS_PER_SECTOR, 11);
}

#[test]
fn save_and_load_roundtrip() {
    let mut log = BleBondLog::new(FakeFlash::new());
    assert!(log.load().is_none());
    let mut data = BondData {
        local_irk: [0x33; 16],
        ..Default::default()
    };
    let slot = data.insert(sample_bond([1, 2, 3, 4, 5, 6], true));
    assert_eq!(slot, 0);
    let slot = data.insert(sample_bond([9, 8, 7, 6, 5, 4], false));
    assert_eq!(slot, 1);
    assert!(log.save(&data));

    let mut log2 = BleBondLog::new(FakeFlash::new());
    // Use the same flash by swapping it back for the second load.
    let flash = core::mem::replace(&mut log.flash, FakeFlash::new());
    log2.flash = flash;
    let loaded = log2.load().unwrap();
    assert_eq!(loaded, data);
}

#[test]
fn full_sector_compacts_and_keeps_latest() {
    let mut log = BleBondLog::new(FakeFlash::new());
    let mut data = BondData {
        local_irk: [0x44; 16],
        ..Default::default()
    };
    for i in 0..(SLOTS_PER_SECTOR + 3) {
        data.insert(sample_bond([i as u8, 0, 0, 0, 0, i as u8], false));
        assert!(log.save(&data));
    }
    assert_eq!(log.flash.erases, 1);
    assert_eq!(
        log.flash.sector.iter().filter(|&&b| b == 0xFF).count(),
        BOND_SECTOR_SIZE - 3 * RECORD_SIZE
    );
    // Reload from the same flash.
    let mut fresh = BleBondLog::new(log.flash);
    assert_eq!(fresh.load().unwrap(), data);
    // Next save appends after the compacted record.
    let mut next = data;
    next.insert(sample_bond([7, 7, 7, 7, 7, 7], true));
    assert!(fresh.save(&next));
    assert_eq!(fresh.flash.erases, 1);
}

#[test]
fn torn_or_corrupt_slots_are_skipped() {
    let mut log = BleBondLog::new(FakeFlash::new());
    let data = BondData {
        local_irk: [0x55; 16],
        ..Default::default()
    };
    assert!(log.save(&data));
    // Tear the next slot with garbage, then append after it.
    log.flash.fill_garbage(RECORD_SIZE, 64);
    let mut data2 = data;
    data2.insert(sample_bond([1, 1, 1, 1, 1, 1], false));
    assert!(log.save(&data2));
    let loaded = log.load().unwrap();
    assert_eq!(loaded, data2);

    // Corrupt the CRC of the second valid record (slot 2): slot 0 remains.
    log.flash.sector[2 * RECORD_SIZE + CRC_OFFSET] ^= 0xFF;
    let loaded = log.load().unwrap();
    assert_eq!(loaded, data);
}

#[test]
fn insert_replaces_and_evicts_oldest() {
    let mut data = BondData {
        local_irk: [0x66; 16],
        ..Default::default()
    };
    for i in 0..MAX_BONDS_USIZE {
        let slot = data.insert(sample_bond([i as u8, 1, 1, 1, 1, 1], false));
        assert_eq!(slot, i);
    }
    // Same identity replaces in place (matching address + kind).
    let mut replacement = sample_bond([0, 1, 1, 1, 1, 1], false);
    replacement.ltk = [0x99; 16];
    let slot = data.insert(replacement);
    assert_eq!(slot, 0);
    assert_eq!(data.count as usize, MAX_BONDS_USIZE);
    assert_eq!(data.bonds[0].ltk, [0x99; 16]);

    // A ninth distinct peer evicts the oldest (slot 0 -> shifted out).
    let slot = data.insert(sample_bond([42, 42, 42, 42, 42, 42], false));
    assert_eq!(slot, MAX_BONDS_USIZE - 1);
    assert_eq!(data.count as usize, MAX_BONDS_USIZE);
    assert!(data.find(&sample_bond([0, 1, 1, 1, 1, 1], false)).is_none());
    assert_eq!(
        data.find(&sample_bond([42, 42, 42, 42, 42, 42], false)),
        Some(MAX_BONDS_USIZE - 1)
    );
}

#[test]
fn same_identity_matches_peer_irk() {
    let mut with_irk = sample_bond([1, 1, 1, 1, 1, 1], true);
    with_irk.irk = Some([0xAA; 16]);
    let mut same_irk_new_addr = sample_bond([2, 2, 2, 2, 2, 2], true);
    same_irk_new_addr.irk = Some([0xAA; 16]);
    let mut other_irk = sample_bond([3, 3, 3, 3, 3, 3], true);
    other_irk.irk = Some([0xBB; 16]);
    assert!(with_irk.same_identity(&same_irk_new_addr));
    assert!(!with_irk.same_identity(&other_irk));
}

#[test]
fn invalid_data_is_rejected_by_encode() {
    let mut log = BleBondLog::new(FakeFlash::new());
    let zero_irk = BondData::default();
    assert!(!log.save(&zero_irk));
    let mut too_many = BondData {
        local_irk: [1; 16],
        ..Default::default()
    };
    too_many.count = (MAX_BONDS_USIZE + 1) as u8;
    assert!(!log.save(&too_many));
}

#[test]
fn erase_clears_log_and_allows_fresh_start() {
    let mut log = BleBondLog::new(FakeFlash::new());
    let data = BondData {
        local_irk: [0x77; 16],
        ..Default::default()
    };
    assert!(log.save(&data));
    assert!(log.erase());
    assert!(log.load().is_none());
    assert_eq!(log.flash.erases, 1);
    // Saving after erase starts from slot 0 again (no extra erase).
    assert!(log.save(&data));
    assert_eq!(log.flash.erases, 1);
    assert_eq!(log.load().unwrap(), data);
}
