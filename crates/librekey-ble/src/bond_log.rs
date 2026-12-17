//! Persistent bond store for a native BLE backend.
//!
//! Stores the local IRK and up to [`MAX_BONDS`] bonded peers in a small
//! append-only log inside one flash erase sector (4 KiB). Each record is a
//! complete snapshot tagged with a monotonically increasing sequence number
//! and a CRC32, so a torn write falls back to the previous valid record.
//! When the sector fills, it is erased and the next record starts at slot 0
//! (the caller re-saves the latest state once, so nothing is lost unless
//! power fails exactly during that erase).
//!
//! The module is `no_std`, allocation-free and host-testable via the
//! [`BondFlash`] trait.

use crate::policy::MAX_BONDS;

/// Number of bond slots (kept in sync with [`crate::policy::MAX_BONDS`]).
pub const MAX_BONDS_USIZE: usize = MAX_BONDS as usize;

/// Flash erase sector size used by the bond log.
pub const BOND_SECTOR_SIZE: usize = 4096;

const HEADER_SIZE: usize = 28;
const ENTRY_SIZE: usize = 40;
const CRC_OFFSET: usize = HEADER_SIZE + MAX_BONDS_USIZE * ENTRY_SIZE;
/// Size of one full snapshot record (multiple of 4 for NOR programming).
pub const RECORD_SIZE: usize = CRC_OFFSET + 4;
/// Records that fit in one erase sector.
pub const SLOTS_PER_SECTOR: usize = BOND_SECTOR_SIZE / RECORD_SIZE;

const MAGIC: [u8; 4] = *b"LB01";
const FORMAT_VERSION: u8 = 1;

/// One bonded BLE peer in a backend-neutral form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct BleBond {
    /// Peer identity address (6 bytes, as reported by the BLE stack).
    pub address: [u8; 6],
    /// Address kind: `0` = public, `1` = random (static/identity).
    pub address_kind: u8,
    /// Long Term Key (little-endian bytes, as used by trouble-host).
    pub ltk: [u8; 16],
    /// Peer Identity Resolving Key, if the peer distributed one.
    pub irk: Option<[u8; 16]>,
    /// Security level: `0` none, `1` encrypted, `2` encrypted+authenticated.
    pub security_level: u8,
    /// True when the bond came from a bonded pairing.
    pub is_bonded: bool,
}

impl BleBond {
    /// Whether two bond records refer to the same peer identity.
    ///
    /// Matches on the identity address or (when both carry one) on the peer
    /// IRK, mirroring `trouble_host::Identity::match_identity`.
    pub fn same_identity(&self, other: &BleBond) -> bool {
        if self.address == other.address && self.address_kind == other.address_kind {
            return true;
        }
        match (self.irk, other.irk) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }
}

/// Full persisted BLE state: the device's local IRK plus its bonds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BondData {
    /// Local Identity Resolving Key (must be non-zero).
    pub local_irk: [u8; 16],
    /// Bonded peers (valid entries are `0..count`).
    pub bonds: [BleBond; MAX_BONDS_USIZE],
    /// Number of valid entries in `bonds`.
    pub count: u8,
}

impl Default for BondData {
    fn default() -> Self {
        Self {
            local_irk: [0; 16],
            bonds: [BleBond::default(); MAX_BONDS_USIZE],
            count: 0,
        }
    }
}

impl BondData {
    /// Find a bond index with the same peer identity.
    pub fn find(&self, bond: &BleBond) -> Option<usize> {
        self.bonds[..self.count.min(MAX_BONDS as u8) as usize]
            .iter()
            .position(|b| b.same_identity(bond))
    }

    /// Insert or replace a bond, returning its slot index.
    ///
    /// When all slots are full the oldest entry (index 0) is evicted and the
    /// remaining entries shift down.
    pub fn insert(&mut self, bond: BleBond) -> usize {
        if let Some(i) = self.find(&bond) {
            self.bonds[i] = bond;
            return i;
        }
        let count = (self.count as usize).min(MAX_BONDS_USIZE);
        if count < MAX_BONDS_USIZE {
            self.bonds[count] = bond;
            self.count = (count + 1) as u8;
            return count;
        }
        for i in 0..MAX_BONDS_USIZE - 1 {
            self.bonds[i] = self.bonds[i + 1];
        }
        let last = MAX_BONDS_USIZE - 1;
        self.bonds[last] = bond;
        last
    }
}

/// Minimal NOR-flash operations needed by [`BleBondLog`].
pub trait BondFlash {
    /// Read `out.len()` bytes at `offset` relative to the bond area.
    fn bond_read(&mut self, offset: usize, out: &mut [u8]) -> bool;
    /// Program `data` at `offset` (area must already be erased; multiple of 4).
    fn bond_program(&mut self, offset: usize, data: &[u8]) -> bool;
    /// Erase the bond area's whole erase sector back to `0xFF`.
    fn bond_erase(&mut self) -> bool;
}

/// Append-only log of [`BondData`] snapshots in one flash erase sector.
pub struct BleBondLog<F: BondFlash> {
    flash: F,
    seq: u32,
}

impl<F: BondFlash> BleBondLog<F> {
    pub fn new(flash: F) -> Self {
        Self { flash, seq: 0 }
    }

    /// Scan the sector and return the newest valid snapshot, if any.
    pub fn load(&mut self) -> Option<BondData> {
        let mut best: Option<(u32, BondData)> = None;
        let mut buf = [0u8; RECORD_SIZE];
        for slot in 0..SLOTS_PER_SECTOR {
            if !self.flash.bond_read(slot * RECORD_SIZE, &mut buf) {
                continue;
            }
            if buf.iter().all(|&b| b == 0xFF) {
                continue;
            }
            let Some((seq, data)) = decode_record(&buf) else {
                continue;
            };
            if best.map_or(true, |(best_seq, _)| seq > best_seq) {
                best = Some((seq, data));
            }
        }
        match best {
            Some((seq, data)) => {
                self.seq = seq;
                Some(data)
            }
            None => None,
        }
    }

    /// Append a full snapshot. Returns `false` if no valid data or flash
    /// programming/erase failed (the previous record, if any, stays intact
    /// unless the sector had to be erased and programming then failed).
    pub fn save(&mut self, data: &BondData) -> bool {
        let seq = match self.seq.wrapping_add(1) {
            0 => 1,
            s => s,
        };
        let mut record = [0u8; RECORD_SIZE];
        if !encode_record(data, seq, &mut record) {
            return false;
        }
        let mut scratch = [0u8; RECORD_SIZE];
        let mut free_slot = None;
        for slot in 0..SLOTS_PER_SECTOR {
            if self.flash.bond_read(slot * RECORD_SIZE, &mut scratch)
                && scratch.iter().all(|&b| b == 0xFF)
            {
                free_slot = Some(slot);
                break;
            }
        }
        let slot = match free_slot {
            Some(slot) => slot,
            None => {
                if !self.flash.bond_erase() {
                    return false;
                }
                0
            }
        };
        if !self.flash.bond_program(slot * RECORD_SIZE, &record) {
            return false;
        }
        self.seq = seq;
        true
    }

    /// Erase the whole bond sector (factory reset / unbind all).
    pub fn erase(&mut self) -> bool {
        if self.flash.bond_erase() {
            self.seq = 0;
            true
        } else {
            false
        }
    }
}

fn encode_record(data: &BondData, seq: u32, out: &mut [u8; RECORD_SIZE]) -> bool {
    if data.count as usize > MAX_BONDS_USIZE || data.local_irk.iter().all(|&b| b == 0) {
        return false;
    }
    out.fill(0);
    out[0..4].copy_from_slice(&MAGIC);
    out[4] = FORMAT_VERSION;
    out[5] = data.count;
    out[8..12].copy_from_slice(&seq.to_le_bytes());
    out[12..28].copy_from_slice(&data.local_irk);
    for i in 0..data.count as usize {
        let bond = &data.bonds[i];
        if bond.address_kind > 1 || bond.security_level > 2 {
            return false;
        }
        let off = HEADER_SIZE + i * ENTRY_SIZE;
        out[off..off + 6].copy_from_slice(&bond.address);
        out[off + 6] = bond.address_kind;
        let mut flags = (bond.security_level & 0x03) << 4;
        if bond.irk.is_some() {
            flags |= 1;
        }
        if bond.is_bonded {
            flags |= 2;
        }
        out[off + 7] = flags;
        out[off + 8..off + 24].copy_from_slice(&bond.ltk);
        if let Some(irk) = bond.irk {
            out[off + 24..off + 40].copy_from_slice(&irk);
        }
    }
    let crc = crc32(&out[..CRC_OFFSET]);
    out[CRC_OFFSET..CRC_OFFSET + 4].copy_from_slice(&crc.to_le_bytes());
    true
}

fn decode_record(buf: &[u8; RECORD_SIZE]) -> Option<(u32, BondData)> {
    if buf[0..4] != MAGIC || buf[4] != FORMAT_VERSION {
        return None;
    }
    let stored_crc = u32::from_le_bytes(buf[CRC_OFFSET..CRC_OFFSET + 4].try_into().ok()?);
    if crc32(&buf[..CRC_OFFSET]) != stored_crc {
        return None;
    }
    let count = buf[5] as usize;
    if count > MAX_BONDS_USIZE {
        return None;
    }
    let mut local_irk = [0u8; 16];
    local_irk.copy_from_slice(&buf[12..28]);
    if local_irk.iter().all(|&b| b == 0) {
        return None;
    }
    let seq = u32::from_le_bytes(buf[8..12].try_into().ok()?);
    let mut data = BondData {
        local_irk,
        ..Default::default()
    };
    data.count = count as u8;
    for i in 0..count {
        let off = HEADER_SIZE + i * ENTRY_SIZE;
        let address_kind = buf[off + 6];
        let flags = buf[off + 7];
        let security_level = (flags >> 4) & 0x03;
        if address_kind > 1 || security_level > 2 {
            return None;
        }
        let mut address = [0u8; 6];
        address.copy_from_slice(&buf[off..off + 6]);
        let mut ltk = [0u8; 16];
        ltk.copy_from_slice(&buf[off + 8..off + 24]);
        let irk = if flags & 1 != 0 {
            let mut irk = [0u8; 16];
            irk.copy_from_slice(&buf[off + 24..off + 40]);
            if irk.iter().all(|&b| b == 0) {
                return None;
            }
            Some(irk)
        } else {
            None
        };
        data.bonds[i] = BleBond {
            address,
            address_kind,
            ltk,
            irk,
            security_level,
            is_bonded: flags & 2 != 0,
        };
    }
    Some((seq, data))
}

/// CRC-32 (IEEE 802.3, polynomial 0xEDB88320), tableless.
fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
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
            if end > self.sector.len() || data.len() % 4 != 0 {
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
        assert_eq!(log.flash.sector.iter().filter(|&&b| b == 0xFF).count(), BOND_SECTOR_SIZE - 3 * RECORD_SIZE);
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
        assert_eq!(data.find(&sample_bond([42, 42, 42, 42, 42, 42], false)), Some(MAX_BONDS_USIZE - 1));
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
}
