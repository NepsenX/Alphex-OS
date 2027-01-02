#![forbid(unsafe_code)]
#![cfg_attr(not(test), no_std)]

//! Host-tested, allocation-free models of firmware and platform tables.
//!
//! This crate contains pure validation and arithmetic models for pieces of
//! firmware that a future Alphex OS platform bring-up may need:
//!
//! - [`acpi`]: RSDP (v1/v2), RSDT/XSDT and MADT parsing with strict bounds,
//!   checksum and duplicate-entry validation.
//! - [`uefi`]: UEFI memory-map descriptor decoding and classification.
//! - [`apic`]: LAPIC timer divisor/frequency arithmetic and IPI ICR
//!   validation/encoding (no MMIO, no register writes).
//! - [`smp`]: CPU topology summary derived from a validated MADT.
//! - [`virtio`]: split virtqueue layout, descriptor/avail/used ring parsing
//!   and bounded descriptor-chain walking (no device I/O).
//!
//! ## Scope and honesty
//!
//! These are **models only**. Nothing here is linked into the Alphex boot
//! kernel, and no ACPI, UEFI, APIC, SMP or virtio hardware support is enabled
//! by this crate. The current kernel boots via Multiboot1/BIOS and has no
//! UEFI handoff. There is no MMIO, no port I/O, no DMA, no allocator and no
//! `unsafe`; every parser works on caller-provided byte slices and rejects
//! malformed, truncated or overflowing input with a typed error.
//!
//! On the host the crate is tested with `rustc --test` (which enables `std`
//! for tests only); without `cfg(test)` it builds as `no_std`.

pub mod acpi;
pub mod apic;
pub mod smp;
pub mod uefi;
pub mod virtio;
