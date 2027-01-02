#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

//! Host-tested, allocation-free firmware and platform table models.
//!
//! This crate contains pure validation and arithmetic helpers for pieces of
//! firmware that Alphex OS platform bring-up needs:
//!
//! - [`acpi`]: RSDP (v1/v2), RSDT/XSDT and MADT parsing with strict bounds,
//!   checksum and duplicate-entry validation. **Linked into the M9 boot
//!   kernel** as a `no_std` rlib to parse the real firmware tables at boot
//!   (fail-closed `ALPHEX_ACPI_OK`/`ALPHEX_ACPI_FAIL`); the kernel only logs
//!   the table count, LAPIC address and enabled CPU count, and still uses
//!   the 8259 PIC/PIT.
//! - [`uefi`]: UEFI memory-map descriptor decoding and classification.
//! - [`apic`]: LAPIC timer divisor/frequency arithmetic and IPI ICR
//!   validation/encoding (no MMIO, no register writes).
//! - [`smp`]: CPU topology summary derived from a validated MADT.
//! - [`virtio`]: split virtqueue layout, descriptor/avail/used ring parsing
//!   and bounded descriptor-chain walking (no device I/O).
//!
//! ## Scope and honesty
//!
//! Only the ACPI parser is linked into the boot kernel. UEFI, APIC timer/IPI,
//! SMP and virtio remain **host-tested models only**: no hardware support is
//! enabled for them. The current kernel still boots via Multiboot1/BIOS and
//! has no UEFI handoff. The crate performs no MMIO, port I/O, DMA or
//! allocation and contains no `unsafe`; every parser works on
//! caller-provided byte slices and rejects malformed, truncated or
//! overflowing input with a typed error. The kernel itself performs the
//! identity-mapped physical-memory reads and passes the bytes in.
//!
//! On the host the crate is tested with `rustc --test` (which enables `std`
//! for tests only); without `cfg(test)` it builds as `no_std`.

pub mod acpi;
pub mod apic;
pub mod smp;
pub mod uefi;
pub mod virtio;
