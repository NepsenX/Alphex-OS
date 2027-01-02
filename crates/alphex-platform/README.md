# alphex-platform

Host-tested, allocation-free, `#![forbid(unsafe_code)]` models of firmware and
platform data structures for Alphex OS bring-up work. The crate is
`#![cfg_attr(not(test), no_std)]` and has no dependencies.

## Important scope statement

**Only the ACPI parser is linked into the M9 Alphex boot kernel (boot-time
table discovery/validation, fail-closed); the other modules remain models and
no hardware is programmed by this crate.**

- The current Alphex kernel boots through **Multiboot1/BIOS** (GRUB2) and has
  **no UEFI handoff** and no UEFI memory-map handoff.
- **ACPI** RSDP/RSDT/XSDT/MADT are parsed at boot in the M9 kernel
  (`ALPHEX_ACPI_OK rev=... tables=... lapic=... cpus=...`), but the result is
  diagnostic only: the kernel still uses the 8259 PIC/PIT and does not
  program the IOAPIC/LAPIC.
- **UEFI, APIC, SMP and virtio are not enabled** in the boot kernel by this
  crate.
- There is no MMIO, port I/O, MSR access, DMA, page-table manipulation,
  interrupt delivery, IPI send, device status/feature negotiation, or actual
  virtqueue device I/O.
- All parsers and helpers operate on caller-provided byte slices and plain
  integer values. They are deterministic and host-testable. The boot kernel
  performs the physical-memory reads through its identity map and calls the
  safe parsers.
- The crate is a workspace member and is compiled directly with `rustc`
  (as a host-test crate and as a `no_std` rlib linked into the kernel build);
  the full Cargo workspace build is not exercised offline in this
  environment.

## Modules

### `acpi`

- `parse_rsdp`: ACPI 1.0 (20-byte, revision 0) and ACPI 2.0+ (36-byte,
  revision 2) RSDP validation. Verifies signature, v1 checksum, extended
  length (must be 36), extended checksum, revision and non-zero
  RSDT/XSDT addresses. Other revisions are rejected.
- `parse_rsdt` / `parse_xsdt`: validates SDT signature (`RSDT`/`XSDT`),
  declared length (>= 36 and fully within the input buffer), table checksum
  over the declared length, whole-entry body length (4-byte or 8-byte
  entries) and rejects zero table addresses. Table entries are exposed via a
  bounds-checked iterator.
- `parse_madt`: validates `APIC` signature, declared length (>= 44 and within
  input), checksum, and every entry's header/bounds. Parses Processor Local
  APIC (type 0), I/O APIC (type 1), Interrupt Source Override (type 2) and
  LAPIC Address Override (type 5) entries, skipping unknown entry types after
  length/bounds validation. Rejects truncated/overflowing entries, known
  entries with non-canonical lengths, reserved fields set, zero/misaligned
  override addresses, and duplicate LAPIC ids, I/O APIC ids, ISO sources or
  LAPIC override entries. `Madt::entries()` and `Madt::processors()` expose
  the parsed data without allocation.

Limits: no AML, DSDT/SSDT, MCFG, SRAT, SLIT, DMAR or other ACPI tables; no
RSDP physical-memory search; no table checksum repair; table physical
addresses are not dereferenced.

### `uefi`

- `parse_memory_map(bytes, stride)`: decodes fixed-field
  `EFI_MEMORY_DESCRIPTOR` records (type, physical start, virtual start, pages,
  attributes; 40-byte minimum layout) from raw bytes with a firmware-supplied
  stride.
- Rejects strides smaller than 40 bytes, strides not aligned to 8 bytes,
  empty or truncated buffers (length not an exact multiple of stride),
  descriptors with undefined memory types, zero page counts, and
  `pages * 4096` or `physical_start + pages * 4096` overflow.
- `MemoryClass` / `classify_memory_type` classify standard types into
  `Usable`, `BootServices`, `Runtime`, `AcpiReclaim`, `AcpiNvs` and
  `Reserved`.

Limits: no UEFI services/table parsing, no virtual-address translation, no
UEFI handoff, no loader integration. Descriptor padding beyond 40 bytes is
ignored.

### `apic`

- `decode_timer_divisor`: maps the 8 valid LAPIC timer divide encodings to
  1, 2, 4, 8, 16, 32, 64 or 128; rejects reserved encodings and upper bits.
- `lapic_timer_frequency_hz` and `lapic_timer_initial_count`: checked timer
  math using `u128` intermediates, with explicit errors for zero
  frequency/count/divisor, invalid divisor encoding and out-of-range results.
- `DeliveryMode`, `IpiTarget`, `IpiRequest`, `validate_ipi` and `encode_ipi`:
  validation of delivery-mode bits, vector rules (Fixed/LowestPriority
  `0x10..=0xFE`; Startup non-zero; NMI/SMI/INIT vector 0), xAPIC 8-bit vs
  x2APIC 32-bit physical destination ids, shorthand encodings and ICR
  low/high word generation.

Limits: model only. No MMIO/MSR access, LAPIC register reads/writes, timer
calibration, EOI handling, spurious-interrupt handling, logical destination
mode, interrupt remapping or actual IPI delivery.

### `smp`

- `CpuTopology::from_madt`: counts total/enabled/disabled/online-capable
  LAPIC entries from a validated MADT and records the first enabled APIC id
  in table order (documented as not necessarily the BSP).

Limits: no AP startup, SIPI/INIT sequence, per-CPU stacks, scheduler or
locking. It assumes the caller has already validated the MADT through
`acpi::parse_madt`.

### `virtio`

Split virtqueue model (legacy/modern split rings), not packed rings:

- `QueueLayout::new`: validates queue size (non-zero, power of two,
  `<= 32768`), descriptor table 16-byte alignment, available ring 2-byte
  alignment, used ring 4-byte alignment, and checked region-end address
  arithmetic. Ring sizes include the 2-byte optional event field:
  descriptor table `16 * size`, available ring `4 + 2 * size + 2`, used ring
  `4 + 8 * size + 2`.
- `Descriptor` / `DescriptorTable`: parses 16-byte descriptors, rejects
  reserved flags and `NEXT | INDIRECT`, and checks `addr + len` overflow.
- `walk_chain`: bounded chain walking with a 64-descriptor depth limit,
  cycle detection, out-of-range `next` rejection, device-writable ordering
  checks (no readable descriptor after a writable one), length sums and
  overflow checks; rejects indirect descriptors.
- `AvailRing` / `UsedRing`: validate flags, sizes, slot bounds and wrapped
  free-running indices; used elements must reference descriptor ids smaller
  than the queue size.

Limits: no device I/O, no DMA/IOMMU mapping, no feature negotiation, no
notification suppression, no indirect-descriptor table traversal, and no
packed virtqueue support.

## Verification

Compiled directly with the stable toolchain (`rustc --edition=2024`, no Cargo,
no network):

```sh
rustc --edition=2024 --crate-name alphex_platform --crate-type rlib \
  -D warnings -o /tmp/platform-libs/libalphex_platform.rlib \
  crates/alphex-platform/src/lib.rs

rustc --edition=2024 --test --crate-name alphex_platform \
  -D warnings -o /tmp/platform-tests/alphex_platform_tests \
  crates/alphex-platform/src/lib.rs
/tmp/platform-tests/alphex_platform_tests
```

Result at the time of writing: `no_std` rlib built cleanly with `-D warnings`;
test binary built cleanly with `-D warnings` and ran **80 tests, all passed**.
The tests use synthetic RSDP/RSDT/XSDT/MADT tables, UEFI memory maps, IPI and
timer values, and split virtqueue descriptor/avail/used rings, including
corrupted checksums, truncation, misalignment, overflow, duplicate entries
and bad descriptor chains.
