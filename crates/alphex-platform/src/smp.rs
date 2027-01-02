//! CPU topology summary derived from a validated MADT.
//!
//! This is a pure model: no AP startup, no SIPI sequence, no per-CPU stacks
//! and no scheduler integration. It only counts the processor entries that
//! `acpi::parse_madt` has already validated.

use crate::acpi::{Madt, MadtEntry};

/// MADT LAPIC entry flag: processor is enabled.
pub const LAPIC_FLAG_ENABLED: u32 = 1 << 0;
/// MADT LAPIC entry flag: processor is online-capable (can be enabled later).
pub const LAPIC_FLAG_ONLINE_CAPABLE: u32 = 1 << 1;

/// Summary of CPU entries found in a validated MADT.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub struct CpuTopology {
    /// Total number of Processor Local APIC entries.
    pub total_cpus: usize,
    /// Entries with the enabled flag set.
    pub enabled_cpus: usize,
    /// Entries without the enabled flag set.
    pub disabled_cpus: usize,
    /// Entries with the online-capable flag set (may overlap `enabled_cpus`).
    pub online_capable_cpus: usize,
    /// APIC id of the first enabled entry, if any.
    ///
    /// MADT does not guarantee which entry is the bootstrap processor; this
    /// is only the first enabled entry in table order and must not be assumed
    /// to be the BSP.
    pub first_enabled_apic_id: Option<u8>,
}

impl CpuTopology {
    /// Builds a topology summary from a validated MADT.
    pub fn from_madt(madt: &Madt<'_>) -> Self {
        let mut topology = CpuTopology::default();
        for entry in madt.entries() {
            if let MadtEntry::Lapic { apic_id, flags, .. } = entry {
                topology.total_cpus += 1;
                accumulate_entry(&mut topology, apic_id, flags);
            }
        }
        topology
    }

    /// Returns `true` when at least one CPU is enabled in the MADT.
    pub fn has_enabled_cpu(&self) -> bool {
        self.enabled_cpus > 0
    }
}

fn accumulate_entry(topology: &mut CpuTopology, apic_id: u8, flags: u32) {
    if flags & LAPIC_FLAG_ENABLED != 0 {
        topology.enabled_cpus += 1;
        if topology.first_enabled_apic_id.is_none() {
            topology.first_enabled_apic_id = Some(apic_id);
        }
    } else {
        topology.disabled_cpus += 1;
    }
    if flags & LAPIC_FLAG_ONLINE_CAPABLE != 0 {
        topology.online_capable_cpus += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acpi::{MADT_HEADER_LEN, parse_madt};

    fn fix_checksum(bytes: &mut [u8]) {
        bytes[9] = 0;
        let mut sum = 0u8;
        for &b in bytes.iter() {
            sum = sum.wrapping_add(b);
        }
        bytes[9] = 0u8.wrapping_sub(sum);
    }

    fn lapic_entry(uid: u8, apic_id: u8, flags: u32) -> Vec<u8> {
        let mut e = vec![0u8; 8];
        e[0] = 0;
        e[1] = 8;
        e[2] = uid;
        e[3] = apic_id;
        e[4..8].copy_from_slice(&flags.to_le_bytes());
        e
    }

    fn build_madt(entries: &[Vec<u8>]) -> Vec<u8> {
        let mut table = vec![0u8; MADT_HEADER_LEN];
        table[0..4].copy_from_slice(b"APIC");
        table[8] = 3;
        table[10..16].copy_from_slice(b"ALPHEX");
        table[16..24].copy_from_slice(b"PLATFORM");
        table[36..40].copy_from_slice(&0xFEE0_0000u32.to_le_bytes());
        table[40..44].copy_from_slice(&1u32.to_le_bytes());
        for e in entries {
            table.extend_from_slice(e);
        }
        let len = table.len() as u32;
        table[4..8].copy_from_slice(&len.to_le_bytes());
        fix_checksum(&mut table);
        table
    }

    #[test]
    fn topology_counts_enabled_and_disabled_cpus() {
        let table = build_madt(&[
            lapic_entry(0, 0, 1),
            lapic_entry(1, 2, 1),
            lapic_entry(2, 4, 0),
            lapic_entry(3, 6, 3),
        ]);
        let madt = parse_madt(&table).unwrap();
        let topo = CpuTopology::from_madt(&madt);
        assert_eq!(topo.total_cpus, 4);
        assert_eq!(topo.enabled_cpus, 3);
        assert_eq!(topo.disabled_cpus, 1);
        assert_eq!(topo.online_capable_cpus, 1);
        assert_eq!(topo.first_enabled_apic_id, Some(0));
        assert!(topo.has_enabled_cpu());
        // Enabled processors are also accessible through the MADT iterator.
        let enabled: Vec<u8> = madt
            .processors()
            .filter(|(_, _, flags)| flags & LAPIC_FLAG_ENABLED != 0)
            .map(|(_, apic_id, _)| apic_id)
            .collect();
        assert_eq!(enabled, vec![0, 2, 6]);
    }

    #[test]
    fn topology_first_enabled_skips_disabled_prefix() {
        let table = build_madt(&[
            lapic_entry(0, 8, 0),
            lapic_entry(1, 10, 2),
            lapic_entry(2, 12, 1),
            lapic_entry(3, 14, 1),
        ]);
        let madt = parse_madt(&table).unwrap();
        let topo = CpuTopology::from_madt(&madt);
        assert_eq!(topo.total_cpus, 4);
        assert_eq!(topo.enabled_cpus, 2);
        assert_eq!(topo.disabled_cpus, 2);
        assert_eq!(topo.online_capable_cpus, 1);
        assert_eq!(topo.first_enabled_apic_id, Some(12));
    }

    #[test]
    fn topology_empty_madt_has_no_enabled_cpu() {
        let table = build_madt(&[]);
        let madt = parse_madt(&table).unwrap();
        let topo = CpuTopology::from_madt(&madt);
        assert_eq!(topo, CpuTopology::default());
        assert_eq!(topo.total_cpus, 0);
        assert_eq!(topo.enabled_cpus, 0);
        assert_eq!(topo.disabled_cpus, 0);
        assert_eq!(topo.online_capable_cpus, 0);
        assert_eq!(topo.first_enabled_apic_id, None);
        assert!(!topo.has_enabled_cpu());
    }

    #[test]
    fn topology_ignores_non_lapic_entries() {
        let mut ioapic = vec![0u8; 12];
        ioapic[0] = 1;
        ioapic[1] = 12;
        ioapic[2] = 8;
        ioapic[4..8].copy_from_slice(&0xFEC0_0000u32.to_le_bytes());
        ioapic[8..12].copy_from_slice(&0u32.to_le_bytes());
        let table = build_madt(&[lapic_entry(0, 0, 1), ioapic]);
        let madt = parse_madt(&table).unwrap();
        let topo = CpuTopology::from_madt(&madt);
        assert_eq!(topo.total_cpus, 1);
        assert_eq!(topo.enabled_cpus, 1);
        assert_eq!(topo.first_enabled_apic_id, Some(0));
    }
}
