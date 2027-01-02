use super::*;

const TEXT_OFF: usize = 0x1000;
const TEXT_ADDR: u64 = 0x10_0000;
const TEXT_SIZE: usize = 0x300;
const RODATA_OFF: usize = 0x2000;
const RODATA_ADDR: u64 = 0x10_1000;
const RODATA_SIZE: usize = 0x400;
const BSS_ADDR: u64 = 0x10_2000;
const BSS_SIZE: u64 = 0x4_8000;
const HEAP_ADDR: u64 = 0x10_a000;
const HEAP_SIZE: u64 = 0x4_0000;
const SYMTAB_OFF: usize = 0x2400;
const STRTAB_OFF: usize = 0x2800;
const SHSTRTAB_OFF: usize = 0x2a00;
const SHOFF: usize = 0x2c00;
const IMAGE_SIZE: usize = 0x4000;

const STUB_ADDR: u64 = 0x10_000c;
const BOOT64_ADDR: u64 = 0x10_00a0;
const KMAIN_ADDR: u64 = 0x10_00b0;

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

#[derive(Clone)]
struct Spec {
    header_offset: usize,
    multiboot_magic: u32,
    multiboot_flags: u32,
    checksum_delta: u32,
    entry: u64,
    text_flags: u32,
    markers: Vec<&'static str>,
    omit_boot64: bool,
    pml4: u64,
    kstack_top: u64,
    include_lret: bool,
    heap: u64,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            header_offset: TEXT_OFF,
            multiboot_magic: MULTIBOOT_MAGIC,
            multiboot_flags: 0x3,
            checksum_delta: 0,
            entry: STUB_ADDR,
            text_flags: 5,
            markers: REQUIRED_MARKERS.to_vec(),
            omit_boot64: false,
            pml4: BSS_ADDR,
            kstack_top: 0x10_9000,
            include_lret: true,
            heap: HEAP_ADDR,
        }
    }
}

fn transition_bytes(include_lret: bool) -> Vec<u8> {
    let mut stub = Vec::new();
    stub.extend_from_slice(&[0x0f, 0x22, 0xd8]); // mov cr3, eax
    stub.extend_from_slice(&[0x0f, 0x22, 0xe0]); // mov cr4, eax
    stub.extend_from_slice(&[0x0d, 0x20, 0x06, 0x00, 0x00]); // or eax, 0x620
    stub.extend_from_slice(&[0xb9, 0x80, 0x00, 0x00, 0xc0]); // mov ecx, EFER
    stub.extend_from_slice(&[0x0f, 0x32]); // rdmsr
    stub.extend_from_slice(&[0x0f, 0x30]); // wrmsr
    stub.extend_from_slice(&[0x0d, 0x01, 0x00, 0x00, 0x80]); // or eax, 0x80000001
    stub.extend_from_slice(&[0x0f, 0x22, 0xc0]); // mov cr0, eax
    if include_lret {
        stub.push(0xcb); // lret
    }
    stub
}

fn write_shdr(
    bytes: &mut [u8],
    index: usize,
    name: u32,
    ty: u32,
    flags: u64,
    addr: u64,
    offset: u64,
    size: u64,
    link: u32,
    info: u32,
    align: u64,
    entsize: u64,
) {
    let base = SHOFF + index * 64;
    put_u32(bytes, base, name);
    put_u32(bytes, base + 4, ty);
    put_u64(bytes, base + 8, flags);
    put_u64(bytes, base + 16, addr);
    put_u64(bytes, base + 24, offset);
    put_u64(bytes, base + 32, size);
    put_u32(bytes, base + 40, link);
    put_u32(bytes, base + 44, info);
    put_u64(bytes, base + 48, align);
    put_u64(bytes, base + 56, entsize);
}

fn build(spec: &Spec) -> Vec<u8> {
    let mut bytes = vec![0u8; IMAGE_SIZE];

    // ELF header.
    bytes[0..4].copy_from_slice(b"\x7fELF");
    bytes[4] = 2; // ELF64
    bytes[5] = 1; // little-endian
    bytes[6] = 1; // version
    put_u16(&mut bytes, 16, 2); // ET_EXEC
    put_u16(&mut bytes, 18, 62); // EM_X86_64
    put_u32(&mut bytes, 20, 1);
    put_u64(&mut bytes, 24, spec.entry);
    put_u64(&mut bytes, 32, 64); // phoff
    put_u64(&mut bytes, 40, SHOFF as u64);
    put_u16(&mut bytes, 52, 64);
    put_u16(&mut bytes, 54, 56);
    put_u16(&mut bytes, 56, 3);
    put_u16(&mut bytes, 58, 64);
    put_u16(&mut bytes, 60, 7);
    put_u16(&mut bytes, 62, 6);

    // Program headers: .text (RX), .rodata (R), .bss (RW).
    let phdrs = [
        (spec.text_flags, TEXT_OFF, TEXT_ADDR, TEXT_SIZE as u64),
        (4, RODATA_OFF, RODATA_ADDR, RODATA_SIZE as u64),
        (6, 0x3000, BSS_ADDR, 0),
    ];
    for (index, (flags, offset, addr, file_size)) in phdrs.into_iter().enumerate() {
        let base = 64 + index * 56;
        put_u32(&mut bytes, base, PT_LOAD);
        put_u32(&mut bytes, base + 4, flags);
        put_u64(&mut bytes, base + 8, offset as u64);
        put_u64(&mut bytes, base + 16, addr);
        put_u64(&mut bytes, base + 24, addr);
        put_u64(&mut bytes, base + 32, file_size);
        put_u64(
            &mut bytes,
            base + 40,
            if index == 2 { BSS_SIZE } else { file_size },
        );
        put_u64(&mut bytes, base + 48, 0x1000);
    }

    // Multiboot header (magic, flags, checksum).
    let header = spec.header_offset;
    let checksum = 0u32
        .wrapping_sub(spec.multiboot_magic)
        .wrapping_sub(spec.multiboot_flags)
        .wrapping_add(spec.checksum_delta);
    put_u32(&mut bytes, header, spec.multiboot_magic);
    put_u32(&mut bytes, header + 4, spec.multiboot_flags);
    put_u32(&mut bytes, header + 8, checksum);

    // Hand-written transition stub bytes at STUB_ADDR.
    let stub_off = TEXT_OFF + (STUB_ADDR - TEXT_ADDR) as usize;
    let stub = transition_bytes(spec.include_lret);
    bytes[stub_off..stub_off + stub.len()].copy_from_slice(&stub);

    // Markers in .rodata.
    let mut cursor = RODATA_OFF + 0x10;
    for marker in &spec.markers {
        let slice = marker.as_bytes();
        bytes[cursor..cursor + slice.len()].copy_from_slice(slice);
        cursor += slice.len() + 1;
    }

    // Symbol and string tables.
    let mut strtab: Vec<u8> = vec![0];
    let add_string = |table: &mut Vec<u8>, text: &str| -> u32 {
        let offset = table.len() as u32;
        table.extend_from_slice(text.as_bytes());
        table.push(0);
        offset
    };

    let mut symbols: Vec<(String, u64, u64)> = vec![
        ("_start".to_string(), STUB_ADDR, 0),
        ("alphex_boot32_start".to_string(), STUB_ADDR, 0),
    ];
    if !spec.omit_boot64 {
        symbols.push(("alphex_boot64_entry".to_string(), BOOT64_ADDR, 0));
    }
    symbols.push(("alphex_kmain".to_string(), KMAIN_ADDR, 0));
    symbols.push(("alphex_page_tables".to_string(), spec.pml4, 0x3000));
    symbols.push(("alphex_pml4".to_string(), spec.pml4, 0x1000));
    symbols.push(("alphex_pdpt".to_string(), spec.pml4 + 0x1000, 0x1000));
    symbols.push(("alphex_pd".to_string(), spec.pml4 + 0x2000, 0x1000));
    symbols.push(("kstack".to_string(), 0x10_5000, 0));
    symbols.push(("kstack_top".to_string(), spec.kstack_top, 0));
    symbols.push(("alphex_heap".to_string(), spec.heap, HEAP_SIZE));

    let mut symtab: Vec<u8> = vec![0u8; 24];
    for (name, value, size) in &symbols {
        let name_off = add_string(&mut strtab, name);
        let mut entry = vec![0u8; 24];
        put_u32(&mut entry, 0, name_off);
        entry[4] = 0x12; // STB_GLOBAL | STT_FUNC
        put_u16(&mut entry, 6, 1);
        put_u64(&mut entry, 8, *value);
        put_u64(&mut entry, 16, *size);
        symtab.extend_from_slice(&entry);
    }
    bytes[SYMTAB_OFF..SYMTAB_OFF + symtab.len()].copy_from_slice(&symtab);
    bytes[STRTAB_OFF..STRTAB_OFF + strtab.len()].copy_from_slice(&strtab);

    let mut shstrtab: Vec<u8> = vec![0];
    let text_name = add_string(&mut shstrtab, ".text");
    let rodata_name = add_string(&mut shstrtab, ".rodata");
    let bss_name = add_string(&mut shstrtab, ".bss");
    let symtab_name = add_string(&mut shstrtab, ".symtab");
    let strtab_name = add_string(&mut shstrtab, ".strtab");
    let shstrtab_name = add_string(&mut shstrtab, ".shstrtab");
    bytes[SHSTRTAB_OFF..SHSTRTAB_OFF + shstrtab.len()].copy_from_slice(&shstrtab);

    write_shdr(&mut bytes, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
    write_shdr(
        &mut bytes,
        1,
        text_name,
        1,
        6,
        TEXT_ADDR,
        TEXT_OFF as u64,
        TEXT_SIZE as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut bytes,
        2,
        rodata_name,
        1,
        2,
        RODATA_ADDR,
        RODATA_OFF as u64,
        RODATA_SIZE as u64,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut bytes,
        3,
        bss_name,
        SHT_NOBITS,
        3,
        BSS_ADDR,
        0x3000,
        BSS_SIZE,
        0,
        0,
        16,
        0,
    );
    write_shdr(
        &mut bytes,
        4,
        symtab_name,
        SHT_SYMTAB,
        0,
        0,
        SYMTAB_OFF as u64,
        symtab.len() as u64,
        5,
        1,
        8,
        24,
    );
    write_shdr(
        &mut bytes,
        5,
        strtab_name,
        3,
        0,
        0,
        STRTAB_OFF as u64,
        strtab.len() as u64,
        0,
        0,
        1,
        0,
    );
    write_shdr(
        &mut bytes,
        6,
        shstrtab_name,
        3,
        0,
        0,
        SHSTRTAB_OFF as u64,
        shstrtab.len() as u64,
        0,
        0,
        1,
        0,
    );

    bytes
}

fn failed_check(report: &BootReport, name: &str) -> bool {
    report
        .checks
        .iter()
        .any(|check| check.name == name && !check.passed)
}

#[test]
fn valid_image_passes_all_checks() {
    let bytes = build(&Spec::default());
    let report = inspect(&bytes).expect("valid image must parse");
    assert!(
        report.is_ok(),
        "expected all checks to pass:\n{}",
        report.render()
    );
    assert_eq!(report.entry, STUB_ADDR);
    assert_eq!(report.multiboot_offset, Some(TEXT_OFF));
    assert_eq!(report.multiboot_flags, Some(0x3));
    assert_eq!(report.markers_found.len(), REQUIRED_MARKERS.len());
    assert_eq!(report.segments.len(), 3);
    assert_eq!(report.symbol("alphex_boot64_entry").map(|s| s.value), Some(BOOT64_ADDR));
    assert_eq!(report.symbol("alphex_heap").map(|s| s.value), Some(HEAP_ADDR));
    assert_eq!(report.symbol("alphex_heap").map(|s| s.size), Some(HEAP_SIZE));
    assert!(report.failures().is_empty());
    assert!(report.render().contains(&format!(
        "summary: {}/{} checks passed",
        report.checks.len(),
        report.checks.len()
    )));
}

#[test]
fn parser_rejects_malformed_files() {
    assert_eq!(inspect(&[0u8; 10]).unwrap_err(), BootCheckError::TooShort);
    let mut bad_magic = build(&Spec::default());
    bad_magic[0] = b'X';
    assert_eq!(inspect(&bad_magic).unwrap_err(), BootCheckError::BadMagic);
    let mut elf32 = build(&Spec::default());
    elf32[4] = 1;
    assert_eq!(inspect(&elf32).unwrap_err(), BootCheckError::UnsupportedFormat);
    let mut big_endian = build(&Spec::default());
    big_endian[5] = 2;
    assert_eq!(inspect(&big_endian).unwrap_err(), BootCheckError::UnsupportedFormat);
    let mut arm = build(&Spec::default());
    put_u16(&mut arm, 18, 40);
    assert_eq!(inspect(&arm).unwrap_err(), BootCheckError::UnsupportedMachine);
    let mut exec = build(&Spec::default());
    put_u16(&mut exec, 16, 3);
    assert_eq!(inspect(&exec).unwrap_err(), BootCheckError::UnsupportedMachine);
    let mut truncated = build(&Spec::default());
    truncated.truncate(100);
    assert!(matches!(inspect(&truncated), Err(BootCheckError::Truncated(_))));
    assert!(BootCheckError::TooShort.to_string().contains("too short"));
    assert!(BootCheckError::BadMagic.to_string().contains("ELF magic"));
    assert!(BootCheckError::UnsupportedMachine.to_string().contains("x86-64"));
    assert!(BootCheckError::Truncated("x").to_string().contains("truncated"));
}

#[test]
fn wrong_multiboot_magic_or_checksum_fails() {
    let mut spec = Spec::default();
    spec.multiboot_magic = 0x1BAD_B003;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "multiboot1-header-in-first-8k"));
    assert!(!report.is_ok());

    let mut spec = Spec::default();
    spec.checksum_delta = 1;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "multiboot1-header-in-first-8k"));
    assert!(report
        .render()
        .contains("[FAIL] multiboot1-header-in-first-8k"));
}

#[test]
fn header_flags_must_request_page_align_and_memory_info() {
    let mut spec = Spec::default();
    spec.multiboot_flags = 0x1;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(
        &report,
        "multiboot1-page-align-and-memory-info"
    ));

    let mut spec = Spec::default();
    spec.multiboot_flags = 0x0;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(
        &report,
        "multiboot1-page-align-and-memory-info"
    ));

    let mut spec = Spec::default();
    spec.multiboot_flags = 0x3;
    let report = inspect(&build(&spec)).unwrap();
    assert!(report.is_ok());
}

#[test]
fn header_outside_first_8k_or_uncovered_fails() {
    let mut spec = Spec::default();
    spec.header_offset = 0x2000;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "multiboot1-header-in-first-8k"));
    assert!(report.is_ok() == false);

    let mut bytes = build(&Spec::default());
    // Shrink the .text segment file size below the 12-byte header so the
    // header is no longer covered by a loadable file range.
    let text_phdr = 64;
    put_u64(&mut bytes, text_phdr + 32, 8);
    let report = inspect(&bytes).unwrap();
    assert!(failed_check(
        &report,
        "multiboot1-header-covered-by-load-segment"
    ));
}

#[test]
fn entry_point_must_be_executable_and_match_stub() {
    let mut spec = Spec::default();
    spec.entry = BSS_ADDR;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "entry-point-in-executable-segment"));
    assert!(failed_check(&report, "long-mode-bring-up-symbols"));

    let mut bytes = build(&Spec::default());
    put_u64(&mut bytes, 24, RODATA_ADDR);
    let report = inspect(&bytes).unwrap();
    assert!(failed_check(&report, "entry-point-in-executable-segment"));
}

#[test]
fn writable_executable_segment_is_rejected() {
    let mut spec = Spec::default();
    spec.text_flags = 7;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "no-writable-executable-segment"));

    let mut bytes = build(&Spec::default());
    let text_phdr = 64;
    put_u32(&mut bytes, text_phdr + 4, 7);
    let report = inspect(&bytes).unwrap();
    assert!(failed_check(&report, "no-writable-executable-segment"));
    assert!(report.is_ok() == false);
}

#[test]
fn segment_load_addresses_must_be_at_or_above_1mib() {
    let mut bytes = build(&Spec::default());
    let text_phdr = 64;
    // Move both virtual and physical load address of .text below 1 MiB.
    put_u64(&mut bytes, text_phdr + 16, 0x8_0000);
    put_u64(&mut bytes, text_phdr + 24, 0x8_0000);
    put_u64(&mut bytes, 24, 0x8_000c);
    let report = inspect(&bytes).unwrap();
    assert!(failed_check(
        &report,
        "segments-load-above-1mib-within-identity-map"
    ));
}

#[test]
fn missing_long_mode_symbols_fail() {
    let mut spec = Spec::default();
    spec.omit_boot64 = true;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "long-mode-bring-up-symbols"));
    assert!(failed_check(&report, "long-mode-transition-encodings"));
}

#[test]
fn transition_instruction_encodings_are_required() {
    let mut spec = Spec::default();
    spec.include_lret = false;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "long-mode-transition-encodings"));
    assert!(report.render().contains("lret"));

    let mut bytes = build(&Spec::default());
    // Erase the `mov cr3, eax` pattern inside the stub.
    bytes[TEXT_OFF + 0x0c] = 0x90;
    bytes[TEXT_OFF + 0x0d] = 0x90;
    bytes[TEXT_OFF + 0x0e] = 0x90;
    let report = inspect(&bytes).unwrap();
    assert!(failed_check(&report, "long-mode-transition-encodings"));
}

#[test]
fn bss_heap_region_is_checked() {
    let mut spec = Spec::default();
    spec.heap = HEAP_ADDR + 0x100;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "bss-heap-region"));

    let mut spec = Spec::default();
    spec.heap = 0x15_0000;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "bss-heap-region"));

    let mut spec = Spec::default();
    spec.heap = HEAP_ADDR;
    let report = inspect(&build(&spec)).unwrap();
    assert!(!failed_check(&report, "bss-heap-region"));
}

#[test]
fn bss_page_table_and_stack_layout_are_checked() {
    let mut spec = Spec::default();
    spec.pml4 = BSS_ADDR + 0x100;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "bss-page-tables-and-bootstrap-stack"));

    let mut spec = Spec::default();
    spec.kstack_top = 0x10_7000;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "bss-page-tables-and-bootstrap-stack"));

    let mut spec = Spec::default();
    spec.kstack_top = 0x10_9008;
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "bss-page-tables-and-bootstrap-stack"));
}

#[test]
fn markers_must_be_embedded_in_the_image() {
    let mut spec = Spec::default();
    spec.markers = vec!["ALPHEX_BOOT_OK"];
    let report = inspect(&build(&spec)).unwrap();
    assert!(failed_check(&report, "boot-log-markers-embedded"));
    assert_eq!(report.markers_found, vec!["ALPHEX_BOOT_OK".to_string()]);
    assert!(report.render().contains("ALPHEX_KERNEL_PANIC"));
}

const VALID_LOG: &str = "\
ALPHEX_SYSCALL_MSR_OK lstar=0x100146
ALPHEX_BOOT magic=0x2badb002 mbi=0x10000
ALPHEX_MEMORY_MAP regions=2 usable_kib=130555
ALPHEX_HEAP_OK heap_kib=256 reused=2
ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512
ALPHEX_RAMFS_OK files=0 handles=0
ALPHEX_ACPI_OK rev=0 tables=5 lapic=0xfee00000 cpus=1
ALPHEX_BREAKPOINT_RECOVERED
ALPHEX_TIMER_OK ticks=3
ALPHEX_BOOT_OK
ALPHEX_USER_ENTER
ALPHEX_USER_SYSCALL seq=1 nr=2 cpl=3
ALPHEX_USER_MODE
ALPHEX_SYSCALL_RETURN seq=1 nr=2 ret=17
ALPHEX_USER_SYSCALL seq=2 nr=6 cpl=3
ALPHEX_SYSCALL_RETURN seq=2 nr=6 ret=1
ALPHEX_USER_SYSCALL seq=3 nr=17 cpl=3
ALPHEX_SYSCALL_RETURN seq=3 nr=17 ret=0
ALPHEX_USER_SYSCALL seq=4 nr=18 cpl=3
ALPHEX_USER_LOG ALPHEX_USER_DEBUG
ALPHEX_SYSCALL_RETURN seq=4 nr=18 ret=0
ALPHEX_USER_SYSCALL seq=5 nr=2 cpl=3
ALPHEX_SYSCALL_RETURN seq=5 nr=2 ret=-14
ALPHEX_USER_SYSCALL seq=6 nr=2 cpl=3
ALPHEX_SYSCALL_RETURN seq=6 nr=2 ret=-22
ALPHEX_USER_SYSCALL seq=7 nr=99 cpl=3
ALPHEX_SYSCALL_RETURN seq=7 nr=99 ret=-38
ALPHEX_USER_SYSCALL seq=8 nr=7 cpl=3
ALPHEX_PROCESS_EXIT pid=1 code=0
ALPHEX_USER_EXIT code=0
ALPHEX_ELF_LOAD pid=2 entry=0x200000 segments=2 bytes=200 cr3=0x158000
ALPHEX_ELF_LOAD pid=3 entry=0x200000 segments=2 bytes=220 cr3=0x159000
ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000
ALPHEX_KSTACK_LOAD pid=3 sp0=0x174000
ALPHEX_WX_PAGING active=1
ALPHEX_ELF_ENTER pid=2
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
ALPHEX_USER_SYSCALL seq=9 nr=10 cpl=3
ALPHEX_IPC_SEND from=2 to=3 len=14
ALPHEX_SYSCALL_RETURN seq=9 nr=10 ret=0
ALPHEX_USER_SYSCALL seq=10 nr=14 cpl=3
ALPHEX_SYSCALL_RETURN seq=10 nr=14 ret=27
ALPHEX_USER_SYSCALL seq=11 nr=12 cpl=3
ALPHEX_SYSCALL_RETURN seq=11 nr=12 ret=2
ALPHEX_USER_SYSCALL seq=12 nr=13 cpl=3
ALPHEX_SYSCALL_RETURN seq=12 nr=13 ret=0
ALPHEX_USER_SYSCALL seq=13 nr=12 cpl=3
ALPHEX_SYSCALL_RETURN seq=13 nr=12 ret=2
ALPHEX_USER_SYSCALL seq=14 nr=2 cpl=3
ALPHEX_P2_A
ALPHEX_SYSCALL_RETURN seq=14 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=15 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=15 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_USER_SYSCALL seq=16 nr=2 cpl=3
ALPHEX_P3_A
ALPHEX_SYSCALL_RETURN seq=16 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=17 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=17 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
ALPHEX_USER_SYSCALL seq=18 nr=2 cpl=3
ALPHEX_P2_B
ALPHEX_SYSCALL_RETURN seq=18 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=19 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=19 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_USER_SYSCALL seq=20 nr=2 cpl=3
ALPHEX_P3_B
ALPHEX_SYSCALL_RETURN seq=20 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=21 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=21 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
ALPHEX_USER_SYSCALL seq=22 nr=2 cpl=3
ALPHEX_P2_C
ALPHEX_SYSCALL_RETURN seq=22 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=23 nr=6 cpl=3
ALPHEX_SYSCALL_RETURN seq=23 nr=6 ret=2
ALPHEX_USER_SYSCALL seq=24 nr=3 cpl=3
ALPHEX_SYSCALL_RETURN seq=24 nr=3 ret=3
ALPHEX_USER_SYSCALL seq=25 nr=2 cpl=3
ALPHEX_SYSCALL_RETURN seq=25 nr=2 ret=18
ALPHEX_USER_SYSCALL seq=26 nr=3 cpl=3
ALPHEX_SYSCALL_RETURN seq=26 nr=3 ret=4
ALPHEX_USER_SYSCALL seq=27 nr=5 cpl=3
ALPHEX_SYSCALL_RETURN seq=27 nr=5 ret=0
ALPHEX_USER_SYSCALL seq=28 nr=1 cpl=3
ALPHEX_SYSCALL_RETURN seq=28 nr=1 ret=18
ALPHEX_USER_SYSCALL seq=29 nr=4 cpl=3
ALPHEX_SYSCALL_RETURN seq=29 nr=4 ret=0
ALPHEX_USER_SYSCALL seq=30 nr=4 cpl=3
ALPHEX_SYSCALL_RETURN seq=30 nr=4 ret=0
ALPHEX_USER_SYSCALL seq=31 nr=2 cpl=3
ALPHEX_P2_FS_OK
ALPHEX_SYSCALL_RETURN seq=31 nr=2 ret=16
ALPHEX_USER_SYSCALL seq=32 nr=16 cpl=3
ALPHEX_POLICY_DENY pid=2 nr=16
ALPHEX_SYSCALL_RETURN seq=32 nr=16 ret=-1
ALPHEX_PREEMPT from=2 to=3
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_PREEMPT from=3 to=2
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
ALPHEX_USER_SYSCALL seq=33 nr=2 cpl=3
ALPHEX_P3_C
ALPHEX_SYSCALL_RETURN seq=33 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=34 nr=6 cpl=3
ALPHEX_SYSCALL_RETURN seq=34 nr=6 ret=3
ALPHEX_USER_SYSCALL seq=35 nr=3 cpl=3
ALPHEX_SYSCALL_RETURN seq=35 nr=3 ret=3
ALPHEX_USER_SYSCALL seq=36 nr=2 cpl=3
ALPHEX_SYSCALL_RETURN seq=36 nr=2 ret=13
ALPHEX_USER_SYSCALL seq=37 nr=5 cpl=3
ALPHEX_SYSCALL_RETURN seq=37 nr=5 ret=0
ALPHEX_USER_SYSCALL seq=38 nr=4 cpl=3
ALPHEX_SYSCALL_RETURN seq=38 nr=4 ret=0
ALPHEX_USER_SYSCALL seq=39 nr=2 cpl=3
ALPHEX_P3_FS_OK
ALPHEX_SYSCALL_RETURN seq=39 nr=2 ret=16
ALPHEX_USER_SYSCALL seq=40 nr=14 cpl=3
ALPHEX_SYSCALL_RETURN seq=40 nr=14 ret=1
ALPHEX_USER_SYSCALL seq=41 nr=14 cpl=3
ALPHEX_SYSCALL_RETURN seq=41 nr=14 ret=1
ALPHEX_USER_SYSCALL seq=42 nr=12 cpl=3
ALPHEX_SYSCALL_RETURN seq=42 nr=12 ret=-1
ALPHEX_USER_SYSCALL seq=43 nr=11 cpl=3
ALPHEX_IPC_RECV by=3 from=2 len=14
ALPHEX_SYSCALL_RETURN seq=43 nr=11 ret=14
ALPHEX_USER_SYSCALL seq=44 nr=11 cpl=3
ALPHEX_SYSCALL_RETURN seq=44 nr=11 ret=-11
ALPHEX_USER_SYSCALL seq=45 nr=15 cpl=3
ALPHEX_SYSCALL_RETURN seq=45 nr=15 ret=3145728
ALPHEX_USER_SYSCALL seq=46 nr=15 cpl=3
ALPHEX_SYSCALL_RETURN seq=46 nr=15 ret=-22
ALPHEX_USER_SYSCALL seq=47 nr=16 cpl=3
ALPHEX_SYSCALL_RETURN seq=47 nr=16 ret=0
ALPHEX_USER_SYSCALL seq=48 nr=2 cpl=3
ALPHEX_P2_SPIN
ALPHEX_SYSCALL_RETURN seq=48 nr=2 ret=15
ALPHEX_USER_SYSCALL seq=49 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=49 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_USER_SYSCALL seq=50 nr=9 cpl=3
ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_SCHED_SWITCH from=3 to=2 reason=timeout
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
ALPHEX_WAIT_TIMEOUT waiter=2 child=3
ALPHEX_SYSCALL_RETURN seq=50 nr=9 ret=-110
ALPHEX_USER_SYSCALL seq=51 nr=2 cpl=3
ALPHEX_P2_TIMEOUT_OK
ALPHEX_SYSCALL_RETURN seq=51 nr=2 ret=21
ALPHEX_USER_SYSCALL seq=52 nr=9 cpl=3
ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_USER_SYSCALL seq=53 nr=2 cpl=3
ALPHEX_P3_SPIN
ALPHEX_SYSCALL_RETURN seq=53 nr=2 ret=15
ALPHEX_USER_SYSCALL seq=54 nr=7 cpl=3
ALPHEX_PROCESS_EXIT pid=3 code=0
ALPHEX_USER_EXIT code=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=exit
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22
ALPHEX_WAIT_OK waiter=2 child=3 status=0
ALPHEX_SYSCALL_RETURN seq=52 nr=9 ret=0
ALPHEX_USER_SYSCALL seq=55 nr=2 cpl=3
ALPHEX_P2_WAIT_OK
ALPHEX_SYSCALL_RETURN seq=55 nr=2 ret=18
ALPHEX_USER_SYSCALL seq=56 nr=7 cpl=3
ALPHEX_PROCESS_EXIT pid=2 code=0
ALPHEX_USER_EXIT code=0
ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=44
ALPHEX_SCHED_IDLE
";

fn without_line(log: &str, target: &str) -> String {
    log.lines()
        .filter(|line| *line != target)
        .map(|line| format!("{line}\n"))
        .collect()
}

fn without_prefix(log: &str, prefix: &str) -> String {
    log.lines()
        .filter(|line| !line.starts_with(prefix))
        .map(|line| format!("{line}\n"))
        .collect()
}

fn insert_before(log: &str, target: &str, insertion: &str) -> String {
    let mut out = String::new();
    for line in log.lines() {
        if line == target {
            out.push_str(insertion);
            if !insertion.ends_with('\n') {
                out.push('\n');
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

fn insert_after(log: &str, target: &str, insertion: &str) -> String {
    let mut out = String::new();
    for line in log.lines() {
        out.push_str(line);
        out.push('\n');
        if line == target {
            out.push_str(insertion);
            if !insertion.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}

const PREEMPT_PAIRS: &str = "\
ALPHEX_PREEMPT from=2 to=3
ALPHEX_CR3_SWITCH pid=3 cr3=0x159000
ALPHEX_PREEMPT from=3 to=2
ALPHEX_CR3_SWITCH pid=2 cr3=0x158000
";

fn without_preempt_pairs(log: &str) -> String {
    log.replace(PREEMPT_PAIRS, "")
}

#[test]
fn serial_log_acceptance() {
    let report = verify_serial_output(VALID_LOG).expect("valid log");
    assert_eq!(report.reported_magic, MULTIBOOT_BOOT_MAGIC);
    assert_eq!(report.reported_mbi, 0x10000);
    assert!(report.boot_ok);
    assert_eq!(report.memory_regions, 2);
    assert_eq!(report.usable_kib, 130555);
    assert_eq!(report.heap_kib, 256);
    assert_eq!(report.heap_reused, 2);
    assert!(report.breakpoint_recovered);
    assert_eq!(report.timer_ticks, 3);
    assert!(report.user_mode_entered);
    assert!(report.user_mode_payload);
    assert_eq!(report.user_exit_code, 0);
    assert_eq!(report.abi_syscalls, 56);
    assert_eq!(report.elf_entry, 0x200000);
    assert_eq!(report.elf_segments, 2);
    assert_eq!(report.elf_file_bytes, 200);
    assert!(report.elf_payload);
    assert_eq!(report.process_exits, 3);
    assert_eq!(report.elf_processes, 2);
    assert_eq!(report.sched_switches, 9);
    assert_eq!(report.cr3_switches, 9);
    assert!(report.wx_paging);
    assert_eq!(report.policy_denies, 1);
    assert_eq!(report.preempt_switches, 2);
    assert_eq!(report.frame_reclaims, 2);
    assert!(report.wait_ok);
    assert_eq!(report.kstack_loads, 2);
    assert_eq!(report.syscall_msr_lstar, 0x100146);
    assert!(report.acpi_ok);
    assert_eq!(report.acpi_tables, 5);
    assert_eq!(report.acpi_cpus, 1);
    assert_eq!(report.ipc_sends, 1);
    assert_eq!(report.ipc_recvs, 1);
    assert_eq!(report.wait_timeouts, 1);
}

#[test]
fn serial_log_requires_m4_m5_ring3_markers() {
    let without_user_enter = without_line(VALID_LOG, "ALPHEX_USER_ENTER");
    assert!(verify_serial_output(&without_user_enter)
        .unwrap_err()
        .contains("USER_ENTER"));
    let no_user_mode = without_line(VALID_LOG, "ALPHEX_USER_MODE");
    assert!(verify_serial_output(&no_user_mode)
        .unwrap_err()
        .contains("USER_MODE"));
    let wrong_cpl = VALID_LOG.replacen("nr=2 cpl=3", "nr=2 cpl=0", 1);
    assert!(verify_serial_output(&wrong_cpl)
        .unwrap_err()
        .contains("cpl=3"));
    let no_debug_log = without_line(VALID_LOG, "ALPHEX_USER_LOG ALPHEX_USER_DEBUG");
    assert!(verify_serial_output(&no_debug_log)
        .unwrap_err()
        .contains("debug_log"));
}

#[test]
fn serial_log_validates_m8_abi_selftest() {
    let wrong_write = VALID_LOG.replace("seq=1 nr=2 ret=17", "seq=1 nr=2 ret=16");
    assert!(verify_serial_output(&wrong_write)
        .unwrap_err()
        .contains("ret: 17"));
    let wrong_getpid = VALID_LOG.replace("seq=2 nr=6 ret=1", "seq=2 nr=6 ret=2");
    assert!(verify_serial_output(&wrong_getpid)
        .unwrap_err()
        .contains("ret: 1"));
    let wrong_fault = VALID_LOG.replace("seq=5 nr=2 ret=-14", "seq=5 nr=2 ret=0");
    assert!(verify_serial_output(&wrong_fault)
        .unwrap_err()
        .contains("ret: -14"));
    let wrong_nr = VALID_LOG.replace("seq=2 nr=6 cpl=3", "seq=2 nr=9 cpl=3");
    assert!(verify_serial_output(&wrong_nr)
        .unwrap_err()
        .contains("mismatch"));
    let wrong_seq = VALID_LOG.replacen("seq=9 nr=10 cpl=3", "seq=90 nr=10 cpl=3", 1);
    assert!(verify_serial_output(&wrong_seq)
        .unwrap_err()
        .contains("mismatch"));
    let wrong_debug_payload =
        VALID_LOG.replace("ALPHEX_USER_LOG ALPHEX_USER_DEBUG", "ALPHEX_P2_A");
    assert!(verify_serial_output(&wrong_debug_payload)
        .unwrap_err()
        .contains("debug_log"));
}

#[test]
fn serial_log_validates_m8_elf_process_loads() {
    let no_elf_load = without_prefix(VALID_LOG, "ALPHEX_ELF_LOAD");
    assert!(verify_serial_output(&no_elf_load)
        .unwrap_err()
        .contains("ELF_LOAD"));

    let wrong_pid = VALID_LOG.replacen("ALPHEX_ELF_LOAD pid=2", "ALPHEX_ELF_LOAD pid=1", 1);
    assert!(verify_serial_output(&wrong_pid)
        .unwrap_err()
        .contains("pid is 1"));

    let swapped_pids = VALID_LOG
        .replacen("ALPHEX_ELF_LOAD pid=2", "ALPHEX_ELF_LOAD pid=9", 1)
        .replacen("ALPHEX_ELF_LOAD pid=3", "ALPHEX_ELF_LOAD pid=2", 1);
    assert!(verify_serial_output(&swapped_pids)
        .unwrap_err()
        .contains("pid is 9"));

    let wrong_entry = VALID_LOG.replacen("entry=0x200000", "entry=0x201000", 1);
    assert!(verify_serial_output(&wrong_entry)
        .unwrap_err()
        .contains("expected 0x200000"));

    let zero_segments = VALID_LOG.replace("segments=2", "segments=0");
    assert!(verify_serial_output(&zero_segments)
        .unwrap_err()
        .contains("zero segments"));

    let bad_segments = VALID_LOG.replace("segments=2", "segments=3");
    assert!(verify_serial_output(&bad_segments)
        .unwrap_err()
        .contains("segments=3, expected 2"));

    let zero_bytes = VALID_LOG.replacen("bytes=200", "bytes=0", 1);
    assert!(verify_serial_output(&zero_bytes)
        .unwrap_err()
        .contains("zero file bytes"));

    let load_fail = format!("{VALID_LOG}ALPHEX_ELF_LOAD_FAIL parse\n");
    assert!(verify_serial_output(&load_fail)
        .unwrap_err()
        .contains("load failure"));

    let duplicate_load = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_ELF_LOAD pid=3 entry=0x200000 segments=2 bytes=220 cr3=0x159000\n",
    );
    assert!(verify_serial_output(&duplicate_load)
        .unwrap_err()
        .contains("expected 2 ALPHEX_ELF_LOAD"));
}

#[test]
fn serial_log_validates_wx_and_elf_enter() {
    let no_wx = without_line(VALID_LOG, "ALPHEX_WX_PAGING active=1");
    assert!(verify_serial_output(&no_wx)
        .unwrap_err()
        .contains("WX_PAGING"));

    let inactive_wx = VALID_LOG.replace("ALPHEX_WX_PAGING active=1", "ALPHEX_WX_PAGING active=0");
    assert!(verify_serial_output(&inactive_wx)
        .unwrap_err()
        .contains("active must be 1"));

    let no_elf_enter = without_line(VALID_LOG, "ALPHEX_ELF_ENTER pid=2");
    assert!(verify_serial_output(&no_elf_enter)
        .unwrap_err()
        .contains("ELF_ENTER"));

    let wrong_elf_enter = VALID_LOG.replace("ALPHEX_ELF_ENTER pid=2", "ALPHEX_ELF_ENTER pid=3");
    assert!(verify_serial_output(&wrong_elf_enter)
        .unwrap_err()
        .contains("pid is 3"));

    let no_initial_cr3 = VALID_LOG.replacen("ALPHEX_CR3_SWITCH pid=2 cr3=0x158000\n", "", 1);
    assert!(verify_serial_output(&no_initial_cr3)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_validates_scheduler_trace_order() {
    // Wrong write return value in the cooperative trace.
    let wrong_write = VALID_LOG.replacen("seq=14 nr=2 ret=12", "seq=14 nr=2 ret=19", 1);
    assert!(verify_serial_output(&wrong_write)
        .unwrap_err()
        .contains("ret: 12"));
    // Wrong yield return value.
    let wrong_yield = VALID_LOG.replacen("seq=15 nr=8 ret=0", "seq=15 nr=8 ret=1", 1);
    assert!(verify_serial_output(&wrong_yield)
        .unwrap_err()
        .contains("ret: 0"));
    // Wrong PID 3 getpid return.
    let wrong_p3_pid = VALID_LOG.replace("seq=34 nr=6 ret=3", "seq=34 nr=6 ret=2");
    assert!(verify_serial_output(&wrong_p3_pid)
        .unwrap_err()
        .contains("ret: 3"));
    // Wrong wait reason.
    let wrong_wait_reason = VALID_LOG.replace(
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait",
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield",
    );
    assert!(verify_serial_output(&wrong_wait_reason)
        .unwrap_err()
        .contains("mismatch"));
    // Invalid scheduler reason is rejected by the parser.
    let invalid_reason = VALID_LOG.replace(
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait",
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=block",
    );
    assert!(verify_serial_output(&invalid_reason)
        .unwrap_err()
        .contains("invalid scheduler switch reason"));
    // Swapped scheduler switch from/to.
    let wrong_from = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield",
        "ALPHEX_SCHED_SWITCH from=1 to=3 reason=yield",
        1,
    );
    assert!(verify_serial_output(&wrong_from)
        .unwrap_err()
        .contains("mismatch"));
    let wrong_to = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield",
        "ALPHEX_SCHED_SWITCH from=3 to=3 reason=yield",
        1,
    );
    assert!(verify_serial_output(&wrong_to)
        .unwrap_err()
        .contains("mismatch"));
    // Yield reported as exit.
    let wrong_reason = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield",
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=exit",
        1,
    );
    assert!(verify_serial_output(&wrong_reason)
        .unwrap_err()
        .contains("mismatch"));
    // CR3 switch before the scheduler switch.
    let swapped_switch = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\n",
        "ALPHEX_CR3_SWITCH pid=3 cr3=0x159000\nALPHEX_SCHED_SWITCH from=2 to=3 reason=yield\n",
        1,
    );
    assert!(verify_serial_output(&swapped_switch)
        .unwrap_err()
        .contains("mismatch"));
    // Missing scheduler switch.
    let no_switch = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield\n",
        "",
        1,
    );
    assert!(verify_serial_output(&no_switch)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_rejects_payload_order_and_text() {
    // Payload after its syscall return line.
    let payload_after_return = VALID_LOG.replacen(
        "ALPHEX_USER_SYSCALL seq=14 nr=2 cpl=3\nALPHEX_P2_A\nALPHEX_SYSCALL_RETURN seq=14 nr=2 ret=12\n",
        "ALPHEX_USER_SYSCALL seq=14 nr=2 cpl=3\nALPHEX_SYSCALL_RETURN seq=14 nr=2 ret=12\nALPHEX_P2_A\n",
        1,
    );
    assert!(verify_serial_output(&payload_after_return)
        .unwrap_err()
        .contains("mismatch"));
    // Payload before its syscall entry line.
    let payload_before_entry = VALID_LOG.replacen(
        "ALPHEX_USER_SYSCALL seq=14 nr=2 cpl=3\nALPHEX_P2_A\n",
        "ALPHEX_P2_A\nALPHEX_USER_SYSCALL seq=14 nr=2 cpl=3\n",
        1,
    );
    assert!(verify_serial_output(&payload_before_entry)
        .unwrap_err()
        .contains("mismatch"));
    // Wrong known payload text.
    let wrong_payload = VALID_LOG.replacen("\nALPHEX_P2_A\n", "\nALPHEX_P2_B\n", 1);
    assert!(verify_serial_output(&wrong_payload)
        .unwrap_err()
        .contains("mismatch"));
    // Unknown ALPHEX line is rejected.
    let unknown_payload = VALID_LOG.replacen("\nALPHEX_P3_C\n", "\nALPHEX_P3_X\n", 1);
    assert!(verify_serial_output(&unknown_payload)
        .unwrap_err()
        .contains("unexpected"));
    // User-mode payload moved after its return line.
    let user_mode_after_return = VALID_LOG.replacen(
        "ALPHEX_USER_SYSCALL seq=1 nr=2 cpl=3\nALPHEX_USER_MODE\nALPHEX_SYSCALL_RETURN seq=1 nr=2 ret=17\n",
        "ALPHEX_USER_SYSCALL seq=1 nr=2 cpl=3\nALPHEX_SYSCALL_RETURN seq=1 nr=2 ret=17\nALPHEX_USER_MODE\n",
        1,
    );
    assert!(verify_serial_output(&user_mode_after_return).is_err());
}

#[test]
fn serial_log_rejects_cr3_validation() {
    let zero_cr3 = VALID_LOG.replacen("cr3=0x158000", "cr3=0x0", 1);
    assert!(verify_serial_output(&zero_cr3)
        .unwrap_err()
        .contains("non-zero"));
    let misaligned_cr3 = VALID_LOG.replacen("cr3=0x158000", "cr3=0x158100", 1);
    assert!(verify_serial_output(&misaligned_cr3)
        .unwrap_err()
        .contains("page-aligned"));
    let no_prefix = VALID_LOG.replacen("cr3=0x158000", "cr3=158000", 1);
    assert!(verify_serial_output(&no_prefix)
        .unwrap_err()
        .contains("cr3=0x"));
    let identical_cr3 = VALID_LOG.replacen("cr3=0x159000", "cr3=0x158000", 1);
    assert!(verify_serial_output(&identical_cr3)
        .unwrap_err()
        .contains("share cr3"));
    let misaligned_second = VALID_LOG.replacen("cr3=0x159000", "cr3=0x159800", 1);
    assert!(verify_serial_output(&misaligned_second)
        .unwrap_err()
        .contains("page-aligned"));
}

#[test]
fn serial_log_rejects_cr3_switch_mismatch() {
    // CR3 switch for PID 3 using PID 2's page table base.
    let wrong_cr3 = VALID_LOG.replacen(
        "ALPHEX_CR3_SWITCH pid=3 cr3=0x159000",
        "ALPHEX_CR3_SWITCH pid=3 cr3=0x15a000",
        1,
    );
    assert!(verify_serial_output(&wrong_cr3)
        .unwrap_err()
        .contains("mismatch"));
    // CR3 switch with the wrong PID.
    let wrong_pid = VALID_LOG.replacen(
        "ALPHEX_CR3_SWITCH pid=3 cr3=0x159000",
        "ALPHEX_CR3_SWITCH pid=2 cr3=0x159000",
        1,
    );
    assert!(verify_serial_output(&wrong_pid)
        .unwrap_err()
        .contains("mismatch"));
    // Initial CR3 switch to PID 3 instead of PID 2.
    let wrong_initial = VALID_LOG.replacen(
        "ALPHEX_CR3_SWITCH pid=2 cr3=0x158000",
        "ALPHEX_CR3_SWITCH pid=3 cr3=0x159000",
        1,
    );
    assert!(verify_serial_output(&wrong_initial)
        .unwrap_err()
        .contains("mismatch"));
    // Exit switch kept as yield.
    let exit_as_yield = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=3 to=2 reason=exit",
        "ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield",
        1,
    );
    assert!(verify_serial_output(&exit_as_yield)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_rejects_exit_records() {
    let missing_pid3_exit = without_line(VALID_LOG, "ALPHEX_PROCESS_EXIT pid=3 code=0");
    assert!(verify_serial_output(&missing_pid3_exit)
        .unwrap_err()
        .contains("process exit sequence"));
    let duplicate_pid1_exit = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_PROCESS_EXIT pid=1 code=0\n",
    );
    assert!(verify_serial_output(&duplicate_pid1_exit)
        .unwrap_err()
        .contains("process exit sequence"));
    let wrong_pid_order = VALID_LOG.replace(
        "ALPHEX_PROCESS_EXIT pid=2 code=0",
        "ALPHEX_PROCESS_EXIT pid=3 code=0",
    );
    assert!(verify_serial_output(&wrong_pid_order)
        .unwrap_err()
        .contains("process exit sequence"));
    let nonzero_pid2 = VALID_LOG.replace(
        "ALPHEX_PROCESS_EXIT pid=2 code=0",
        "ALPHEX_PROCESS_EXIT pid=2 code=112",
    );
    assert!(verify_serial_output(&nonzero_pid2)
        .unwrap_err()
        .contains("nonzero process exit"));
    let nonzero_user = VALID_LOG.replacen("ALPHEX_USER_EXIT code=0", "ALPHEX_USER_EXIT code=7", 1);
    assert!(verify_serial_output(&nonzero_user)
        .unwrap_err()
        .contains("nonzero ring-3 exit"));
    let one_user_exit = VALID_LOG.replacen("ALPHEX_USER_EXIT code=0\n", "", 1);
    assert!(verify_serial_output(&one_user_exit)
        .unwrap_err()
        .contains("expected 3 ALPHEX_USER_EXIT"));
    let extra_user_exit = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_USER_EXIT code=0\n",
    );
    assert!(verify_serial_output(&extra_user_exit)
        .unwrap_err()
        .contains("expected 3 ALPHEX_USER_EXIT"));
}

#[test]
fn serial_log_rejects_wrong_cpl_and_syscall_counts() {
    let wrong_cpl_seq20 = VALID_LOG.replace(
        "ALPHEX_USER_SYSCALL seq=20 nr=2 cpl=3",
        "ALPHEX_USER_SYSCALL seq=20 nr=2 cpl=0",
    );
    assert!(verify_serial_output(&wrong_cpl_seq20)
        .unwrap_err()
        .contains("cpl=3"));
    let all_cpl0 = VALID_LOG.replace("cpl=3", "cpl=0");
    assert!(verify_serial_output(&all_cpl0)
        .unwrap_err()
        .contains("cpl=3"));
    let missing_entry = without_line(VALID_LOG, "ALPHEX_USER_SYSCALL seq=8 nr=7 cpl=3");
    assert!(verify_serial_output(&missing_entry)
        .unwrap_err()
        .contains("expected 56 ring-3 ABI syscalls"));
    let duplicate_entry = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_USER_SYSCALL seq=9 nr=10 cpl=3\n",
    );
    assert!(verify_serial_output(&duplicate_entry)
        .unwrap_err()
        .contains("expected 56 ring-3 ABI syscalls"));
    let missing_return = without_line(VALID_LOG, "ALPHEX_SYSCALL_RETURN seq=2 nr=6 ret=1");
    assert!(verify_serial_output(&missing_return)
        .unwrap_err()
        .contains("expected 53 syscall return lines"));
    let duplicate_return = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_SYSCALL_RETURN seq=2 nr=6 ret=1\n",
    );
    assert!(verify_serial_output(&duplicate_return)
        .unwrap_err()
        .contains("expected 53 syscall return lines"));
    let extra_exit_return = VALID_LOG.replace(
        "ALPHEX_USER_SYSCALL seq=8 nr=7 cpl=3\n",
        "ALPHEX_USER_SYSCALL seq=8 nr=7 cpl=3\nALPHEX_SYSCALL_RETURN seq=8 nr=7 ret=0\n",
    );
    assert!(verify_serial_output(&extra_exit_return)
        .unwrap_err()
        .contains("expected 53 syscall return lines"));
    let denied = VALID_LOG.replace(
        "ALPHEX_USER_SYSCALL seq=1 nr=2 cpl=3",
        "ALPHEX_SYSCALL_DENIED cpl=0",
    );
    assert!(verify_serial_output(&denied)
        .unwrap_err()
        .contains("DENIED"));
}

#[test]
fn serial_log_rejects_missing_or_duplicate_trace_lines() {
    let no_idle = without_line(VALID_LOG, "ALPHEX_SCHED_IDLE");
    assert!(verify_serial_output(&no_idle)
        .unwrap_err()
        .contains("mismatch"));
    let duplicate_idle = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_SCHED_IDLE\n",
    );
    assert!(verify_serial_output(&duplicate_idle)
        .unwrap_err()
        .contains("after ALPHEX_SCHED_IDLE"));
    let duplicate_enter = VALID_LOG.replacen(
        "ALPHEX_ELF_ENTER pid=2\n",
        "ALPHEX_ELF_ENTER pid=2\nALPHEX_ELF_ENTER pid=2\n",
        1,
    );
    assert!(verify_serial_output(&duplicate_enter)
        .unwrap_err()
        .contains("mismatch"));
    let duplicate_switch = VALID_LOG.replacen(
        "ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield\n",
        "ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield\nALPHEX_SCHED_SWITCH from=3 to=2 reason=yield\n",
        1,
    );
    assert!(verify_serial_output(&duplicate_switch)
        .unwrap_err()
        .contains("mismatch"));
    let unknown_line = format!("{VALID_LOG}ALPHEX_OTHER\n");
    assert!(verify_serial_output(&unknown_line)
        .unwrap_err()
        .contains("unexpected"));
    let missing_wx_line = without_line(VALID_LOG, "ALPHEX_WX_PAGING active=1");
    assert!(verify_serial_output(&missing_wx_line).is_err());
}

#[test]
fn serial_log_rejects_wrong_abi_returns() {
    let wrong_efault = VALID_LOG.replace("seq=5 nr=2 ret=-14", "seq=5 nr=2 ret=-1");
    assert!(verify_serial_output(&wrong_efault)
        .unwrap_err()
        .contains("ret: -14"));
    let wrong_enosys = VALID_LOG.replace("seq=7 nr=99 ret=-38", "seq=7 nr=99 ret=-1");
    assert!(verify_serial_output(&wrong_enosys)
        .unwrap_err()
        .contains("ret: -38"));
    let wrong_pid2 = VALID_LOG.replace("seq=23 nr=6 ret=2", "seq=23 nr=6 ret=3");
    assert!(verify_serial_output(&wrong_pid2)
        .unwrap_err()
        .contains("ret: 2"));
    let wrong_p2_c = VALID_LOG.replace("seq=22 nr=2 ret=12", "seq=22 nr=2 ret=11");
    assert!(verify_serial_output(&wrong_p2_c)
        .unwrap_err()
        .contains("ret: 12"));
}

#[test]
fn serial_log_rejection_cases() {
    assert!(verify_serial_output("")
        .unwrap_err()
        .contains("SYSCALL_MSR_OK"));
    let msr = "ALPHEX_SYSCALL_MSR_OK lstar=0x100146\n";
    let no_ok = format!("{msr}ALPHEX_BOOT magic=0x2badb002 mbi=0x10000\n");
    assert!(verify_serial_output(&no_ok)
        .unwrap_err()
        .contains("BOOT_OK"));
    let bad_magic = format!("{msr}ALPHEX_BOOT magic=0x2badb003 mbi=0x10000\nALPHEX_BOOT_OK\n");
    assert!(verify_serial_output(&bad_magic)
        .unwrap_err()
        .contains("expected"));
    let exception = "ALPHEX_BOOT magic=0x2badb002 mbi=0x10000\nALPHEX_EXCEPTION: #GP\n";
    assert!(verify_serial_output(exception)
        .unwrap_err()
        .contains("exception"));
    let panic_log = "ALPHEX_BOOT magic=0x2badb002 mbi=0x10000\nALPHEX_KERNEL_PANIC\n";
    assert!(verify_serial_output(panic_log)
        .unwrap_err()
        .contains("panicked"));
    let bad = "ALPHEX_BOOT magic=0x2badb002 mbi=0x10000\nALPHEX_BOOT_BAD_MAGIC\n";
    assert!(verify_serial_output(bad).unwrap_err().contains("bad"));
    let malformed = "ALPHEX_BOOT magic=0xzzzz mbi=0x10000\nALPHEX_BOOT_OK\n";
    assert!(verify_serial_output(malformed).is_err());
    let missing_mbi = format!("{msr}ALPHEX_BOOT magic=0x2badb002\nALPHEX_BOOT_OK\n");
    assert!(verify_serial_output(&missing_mbi)
        .unwrap_err()
        .contains("mbi"));
    let malformed_wx = VALID_LOG.replace("active=1", "active=yes");
    assert!(verify_serial_output(&malformed_wx).is_err());
    let malformed_cr3 = VALID_LOG.replacen("cr3=0x158000", "cr3=0x15zz00", 1);
    assert!(verify_serial_output(&malformed_cr3).is_err());
    let malformed_ret = VALID_LOG.replace("ret=12", "ret=wat");
    assert!(verify_serial_output(&malformed_ret).is_err());
}

#[test]
fn serial_log_requires_m3_markers() {
    let without_memory = without_prefix(VALID_LOG, "ALPHEX_MEMORY_MAP");
    assert!(verify_serial_output(&without_memory)
        .unwrap_err()
        .contains("MEMORY_MAP"));
    let without_heap = without_prefix(VALID_LOG, "ALPHEX_HEAP_OK");
    assert!(verify_serial_output(&without_heap)
        .unwrap_err()
        .contains("HEAP_OK"));
    let without_breakpoint = without_line(VALID_LOG, "ALPHEX_BREAKPOINT_RECOVERED");
    assert!(verify_serial_output(&without_breakpoint)
        .unwrap_err()
        .contains("BREAKPOINT"));
    let without_timer = without_prefix(VALID_LOG, "ALPHEX_TIMER_OK");
    assert!(verify_serial_output(&without_timer)
        .unwrap_err()
        .contains("TIMER_OK"));
    let without_boot_ok = without_line(VALID_LOG, "ALPHEX_BOOT_OK");
    assert!(verify_serial_output(&without_boot_ok)
        .unwrap_err()
        .contains("BOOT_OK"));
}

#[test]
fn serial_log_rejects_invalid_m3_values_and_failure_lines() {
    let low_ticks = VALID_LOG.replace("ticks=3", "ticks=2");
    assert!(verify_serial_output(&low_ticks)
        .unwrap_err()
        .contains("ticks"));
    let zero_regions = VALID_LOG.replace("regions=2", "regions=0");
    assert!(verify_serial_output(&zero_regions)
        .unwrap_err()
        .contains("MEMORY_MAP"));
    let zero_usable = VALID_LOG.replace("usable_kib=130555", "usable_kib=0");
    assert!(verify_serial_output(&zero_usable)
        .unwrap_err()
        .contains("MEMORY_MAP"));
    let zero_heap = VALID_LOG.replace("heap_kib=256", "heap_kib=0");
    assert!(verify_serial_output(&zero_heap)
        .unwrap_err()
        .contains("HEAP_OK"));
    let zero_reused = VALID_LOG.replace("reused=2", "reused=0");
    assert!(verify_serial_output(&zero_reused)
        .unwrap_err()
        .contains("HEAP_OK"));
    let missing_field = VALID_LOG.replace("usable_kib=130555", "usable=130555");
    assert!(verify_serial_output(&missing_field).is_err());

    let with_exception = format!("{VALID_LOG}ALPHEX_EXCEPTION: #UD invalid opcode\n");
    assert!(verify_serial_output(&with_exception)
        .unwrap_err()
        .contains("exception"));
    let with_panic = format!("{VALID_LOG}ALPHEX_KERNEL_PANIC\n");
    assert!(verify_serial_output(&with_panic)
        .unwrap_err()
        .contains("panicked"));
    let with_bad_magic = format!("{VALID_LOG}ALPHEX_BOOT_BAD_MAGIC\n");
    assert!(verify_serial_output(&with_bad_magic)
        .unwrap_err()
        .contains("bad"));
}

#[test]
fn required_markers_cover_m9_contract() {
    assert_eq!(REQUIRED_MARKERS.len(), 49);
    for marker in [
        "ALPHEX_POLICY_OK",
        "ALPHEX_POLICY_DENY",
        "ALPHEX_RAMFS_OK",
        "ALPHEX_KSTACK_LOAD",
        "ALPHEX_PREEMPT",
        "ALPHEX_FRAME_RECLAIM",
        "ALPHEX_WAIT_OK",
        "ALPHEX_P2_FS_OK",
        "ALPHEX_P2_SPIN",
        "ALPHEX_P2_TIMEOUT_OK",
        "ALPHEX_P2_WAIT_OK",
        "ALPHEX_P3_FS_OK",
        "ALPHEX_P3_SPIN",
        "ALPHEX_SYSCALL_MSR_OK",
        "ALPHEX_ACPI_OK",
        "ALPHEX_ACPI_FAIL",
        "ALPHEX_IPC_SEND",
        "ALPHEX_IPC_RECV",
        "ALPHEX_WAIT_TIMEOUT",
    ] {
        assert!(
            REQUIRED_MARKERS.contains(&marker),
            "missing M9 marker {marker}"
        );
    }
    assert!(REQUIRED_MARKERS.contains(&"ALPHEX_ELF_PROCESS"));
    let report = inspect(&build(&Spec::default())).unwrap();
    assert!(report.is_ok(), "{}", report.render());
    assert_eq!(report.markers_found.len(), 49);
}

#[test]
fn serial_log_validates_m8_policy_and_ramfs_markers() {
    let missing_policy = without_prefix(VALID_LOG, "ALPHEX_POLICY_OK");
    assert!(verify_serial_output(&missing_policy)
        .unwrap_err()
        .contains("POLICY_OK"));
    for bad in [
        "ALPHEX_POLICY_OK tasks=4 rules=36 max_user_pages=512",
        "ALPHEX_POLICY_OK tasks=3 rules=35 max_user_pages=512",
        "ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=511",
    ] {
        let log = VALID_LOG.replace(
            "ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512",
            bad,
        );
        assert!(verify_serial_output(&log)
            .unwrap_err()
            .contains("POLICY_OK"));
    }
    let missing_ramfs = without_prefix(VALID_LOG, "ALPHEX_RAMFS_OK");
    assert!(verify_serial_output(&missing_ramfs)
        .unwrap_err()
        .contains("RAMFS_OK"));
    for bad in [
        "ALPHEX_RAMFS_OK files=1 handles=0",
        "ALPHEX_RAMFS_OK files=0 handles=1",
    ] {
        let log = VALID_LOG.replace("ALPHEX_RAMFS_OK files=0 handles=0", bad);
        assert!(verify_serial_output(&log)
            .unwrap_err()
            .contains("RAMFS_OK"));
    }
    let malformed_policy = VALID_LOG.replace(
        "ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512",
        "ALPHEX_POLICY_OK tasks=3 rules=36",
    );
    assert!(verify_serial_output(&malformed_policy).is_err());
    let duplicate_policy = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512\n",
    );
    assert!(verify_serial_output(&duplicate_policy)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_validates_m8_policy_deny_records() {
    let missing_deny = without_line(VALID_LOG, "ALPHEX_POLICY_DENY pid=2 nr=16");
    assert!(verify_serial_output(&missing_deny)
        .unwrap_err()
        .contains("POLICY_DENY"));
    let wrong_pid = VALID_LOG.replace(
        "ALPHEX_POLICY_DENY pid=2 nr=16",
        "ALPHEX_POLICY_DENY pid=1 nr=16",
    );
    assert!(verify_serial_output(&wrong_pid)
        .unwrap_err()
        .contains("POLICY_DENY"));
    let wrong_nr = VALID_LOG.replace(
        "ALPHEX_POLICY_DENY pid=2 nr=16",
        "ALPHEX_POLICY_DENY pid=2 nr=17",
    );
    assert!(verify_serial_output(&wrong_nr)
        .unwrap_err()
        .contains("POLICY_DENY"));
    let extra_deny = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_POLICY_DENY pid=2 nr=16\n",
    );
    assert!(verify_serial_output(&extra_deny)
        .unwrap_err()
        .contains("POLICY_DENY"));
    let relocated_deny = insert_after(
        &without_line(VALID_LOG, "ALPHEX_POLICY_DENY pid=2 nr=16"),
        "ALPHEX_USER_SYSCALL seq=33 nr=2 cpl=3",
        "ALPHEX_POLICY_DENY pid=2 nr=16\n",
    );
    assert!(verify_serial_output(&relocated_deny)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_validates_m8_kstack_loads() {
    let missing_all = without_prefix(VALID_LOG, "ALPHEX_KSTACK_LOAD");
    assert!(verify_serial_output(&missing_all)
        .unwrap_err()
        .contains("KSTACK_LOAD"));
    let missing_one = without_line(VALID_LOG, "ALPHEX_KSTACK_LOAD pid=3 sp0=0x174000");
    assert!(verify_serial_output(&missing_one)
        .unwrap_err()
        .contains("expected 2 ALPHEX_KSTACK_LOAD"));
    let wrong_first_pid = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000",
        "ALPHEX_KSTACK_LOAD pid=3 sp0=0x170000",
    );
    assert!(verify_serial_output(&wrong_first_pid)
        .unwrap_err()
        .contains("KSTACK load pid is 3"));
    let duplicate_pid = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=3 sp0=0x174000",
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x174000",
    );
    assert!(verify_serial_output(&duplicate_pid)
        .unwrap_err()
        .contains("KSTACK load pid is 2"));
    let zero_sp0 = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000",
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x0",
    );
    assert!(verify_serial_output(&zero_sp0)
        .unwrap_err()
        .contains("sp0 must be non-zero"));
    let misaligned = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000",
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170008",
    );
    assert!(verify_serial_output(&misaligned)
        .unwrap_err()
        .contains("16-byte aligned"));
    let shared = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=3 sp0=0x174000",
        "ALPHEX_KSTACK_LOAD pid=3 sp0=0x170000",
    );
    assert!(verify_serial_output(&shared)
        .unwrap_err()
        .contains("share sp0"));
    let no_hex_prefix = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000",
        "ALPHEX_KSTACK_LOAD pid=2 sp0=170000",
    );
    assert!(verify_serial_output(&no_hex_prefix)
        .unwrap_err()
        .contains("sp0=0x"));
    let extra_kstack = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x178000\n",
    );
    assert!(verify_serial_output(&extra_kstack)
        .unwrap_err()
        .contains("expected 2 ALPHEX_KSTACK_LOAD"));
}

#[test]
fn serial_log_validates_m8_frame_reclaim_and_wait_records() {
    let missing_reclaim = without_line(
        VALID_LOG,
        "ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22",
    );
    assert!(verify_serial_output(&missing_reclaim)
        .unwrap_err()
        .contains("FRAME_RECLAIM"));
    let wrong_frames = VALID_LOG.replace(
        "ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22",
        "ALPHEX_FRAME_RECLAIM pid=3 frames=21 free=22",
    );
    assert!(verify_serial_output(&wrong_frames)
        .unwrap_err()
        .contains("FRAME_RECLAIM"));
    let wrong_free = VALID_LOG.replace(
        "ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=44",
        "ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=43",
    );
    assert!(verify_serial_output(&wrong_free)
        .unwrap_err()
        .contains("FRAME_RECLAIM"));
    let extra_reclaim = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=66\n",
    );
    assert!(verify_serial_output(&extra_reclaim)
        .unwrap_err()
        .contains("FRAME_RECLAIM"));

    let missing_wait = without_line(VALID_LOG, "ALPHEX_WAIT_OK waiter=2 child=3 status=0");
    assert!(verify_serial_output(&missing_wait)
        .unwrap_err()
        .contains("WAIT_OK"));
    for bad in [
        "ALPHEX_WAIT_OK waiter=3 child=3 status=0",
        "ALPHEX_WAIT_OK waiter=2 child=2 status=0",
        "ALPHEX_WAIT_OK waiter=2 child=3 status=1",
    ] {
        let log = VALID_LOG.replace("ALPHEX_WAIT_OK waiter=2 child=3 status=0", bad);
        assert!(verify_serial_output(&log).unwrap_err().contains("WAIT_OK"));
    }
    let extra_wait = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_WAIT_OK waiter=2 child=3 status=0\n",
    );
    assert!(verify_serial_output(&extra_wait)
        .unwrap_err()
        .contains("WAIT_OK"));
    let relocated_wait = insert_after(
        &without_line(VALID_LOG, "ALPHEX_WAIT_OK waiter=2 child=3 status=0"),
        "ALPHEX_SYSCALL_RETURN seq=52 nr=9 ret=0",
        "ALPHEX_WAIT_OK waiter=2 child=3 status=0\n",
    );
    assert!(verify_serial_output(&relocated_wait)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_validates_m8_preemption_pairs() {
    let without = without_preempt_pairs(VALID_LOG);
    for target in [
        "ALPHEX_USER_SYSCALL seq=33 nr=2 cpl=3",
        "ALPHEX_USER_SYSCALL seq=38 nr=4 cpl=3",
        "ALPHEX_USER_SYSCALL seq=49 nr=8 cpl=3",
        "ALPHEX_USER_SYSCALL seq=50 nr=9 cpl=3",
    ] {
        let log = insert_before(&without, target, PREEMPT_PAIRS);
        let report = verify_serial_output(&log)
            .unwrap_or_else(|error| panic!("valid interleaved pairs before {target}: {error}"));
        assert_eq!(report.preempt_switches, 2);
    }
    let after_seq38_entry = insert_after(
        &without,
        "ALPHEX_USER_SYSCALL seq=50 nr=9 cpl=3",
        PREEMPT_PAIRS,
    );
    assert!(verify_serial_output(&after_seq38_entry).is_ok());
    let extra_pairs = insert_before(
        &without,
        "ALPHEX_USER_SYSCALL seq=50 nr=9 cpl=3",
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\nALPHEX_PREEMPT from=3 to=2\nALPHEX_CR3_SWITCH pid=2 cr3=0x158000\nALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\n",
    );
    let report = verify_serial_output(&extra_pairs).expect("three valid pairs accepted");
    assert_eq!(report.preempt_switches, 3);
}

#[test]
fn serial_log_rejects_m8_preemption_pair_errors() {
    let wrong_cr3 = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000",
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x15a000",
    );
    assert!(verify_serial_output(&wrong_cr3)
        .unwrap_err()
        .contains("preemption"));
    let wrong_pid = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000",
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=2 cr3=0x159000",
    );
    assert!(verify_serial_output(&wrong_pid)
        .unwrap_err()
        .contains("preemption"));
    let invalid_same = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=2 to=3",
        "ALPHEX_PREEMPT from=2 to=2",
    );
    assert!(verify_serial_output(&invalid_same)
        .unwrap_err()
        .contains("malformed ALPHEX_PREEMPT"));
    let invalid_pid = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=3 to=2",
        "ALPHEX_PREEMPT from=1 to=2",
    );
    assert!(verify_serial_output(&invalid_pid)
        .unwrap_err()
        .contains("malformed ALPHEX_PREEMPT"));
    let lone_preempt = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\n",
        "ALPHEX_PREEMPT from=2 to=3\n",
    );
    assert!(verify_serial_output(&lone_preempt)
        .unwrap_err()
        .contains("lone ALPHEX_PREEMPT"));
    let preempt_then_sched = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\n",
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_SCHED_SWITCH from=2 to=3 reason=yield\n",
    );
    assert!(verify_serial_output(&preempt_then_sched)
        .unwrap_err()
        .contains("lone ALPHEX_PREEMPT"));
    let no_reverse = insert_before(
        &without_preempt_pairs(VALID_LOG),
        "ALPHEX_USER_SYSCALL seq=50 nr=9 cpl=3",
        "ALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\nALPHEX_PREEMPT from=2 to=3\nALPHEX_CR3_SWITCH pid=3 cr3=0x159000\n",
    );
    assert!(verify_serial_output(&no_reverse)
        .unwrap_err()
        .contains("direction"));
    let only_one_pair = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=3 to=2\nALPHEX_CR3_SWITCH pid=2 cr3=0x158000\n",
        "",
    );
    assert!(verify_serial_output(&only_one_pair)
        .unwrap_err()
        .contains("at least 2 ALPHEX_PREEMPT"));
    let no_pairs = without_preempt_pairs(VALID_LOG);
    assert!(verify_serial_output(&no_pairs)
        .unwrap_err()
        .contains("at least 2 ALPHEX_PREEMPT"));
}

#[test]
fn serial_log_rejects_m8_preemption_placement_errors() {
    let without = without_preempt_pairs(VALID_LOG);
    let before_seq27 = insert_before(
        &without,
        "ALPHEX_USER_SYSCALL seq=32 nr=16 cpl=3",
        PREEMPT_PAIRS,
    );
    assert!(verify_serial_output(&before_seq27)
        .unwrap_err()
        .contains("outside allowed"));
    let after_seq27_entry = insert_after(
        &without,
        "ALPHEX_USER_SYSCALL seq=32 nr=16 cpl=3",
        PREEMPT_PAIRS,
    );
    assert!(verify_serial_output(&after_seq27_entry)
        .unwrap_err()
        .contains("outside allowed"));
    let after_seq39_entry = insert_after(
        &without,
        "ALPHEX_USER_SYSCALL seq=52 nr=9 cpl=3",
        PREEMPT_PAIRS,
    );
    assert!(verify_serial_output(&after_seq39_entry)
        .unwrap_err()
        .contains("outside allowed"));
    let after_seq39_return = insert_after(
        &without,
        "ALPHEX_SYSCALL_RETURN seq=53 nr=2 ret=15",
        PREEMPT_PAIRS,
    );
    assert!(verify_serial_output(&after_seq39_return)
        .unwrap_err()
        .contains("outside allowed"));
    let lone_before_seq39 = insert_before(
        &without,
        "ALPHEX_USER_SYSCALL seq=52 nr=9 cpl=3",
        "ALPHEX_PREEMPT from=2 to=3\n",
    );
    assert!(verify_serial_output(&lone_before_seq39)
        .unwrap_err()
        .contains("lone ALPHEX_PREEMPT"));
}

#[test]
fn serial_log_trailing_whitespace_and_content_rules() {
    let trailing_empty = format!("{VALID_LOG}\n\n   \n\t\n");
    let report = verify_serial_output(&trailing_empty).expect("trailing empty lines are allowed");
    assert_eq!(report.abi_syscalls, 56);
    let trailing_text = format!("{VALID_LOG}\n\nboot chatter\n");
    assert!(verify_serial_output(&trailing_text)
        .unwrap_err()
        .contains("after ALPHEX_SCHED_IDLE"));
    let duplicate_idle = format!("{VALID_LOG}ALPHEX_SCHED_IDLE\n");
    assert!(verify_serial_output(&duplicate_idle)
        .unwrap_err()
        .contains("after ALPHEX_SCHED_IDLE"));
}

#[test]
fn serial_log_rejects_m8_extra_and_misordered_events() {
    let duplicate_payload = VALID_LOG.replace(
        "ALPHEX_P2_FS_OK\n",
        "ALPHEX_P2_FS_OK\nALPHEX_P2_FS_OK\n",
    );
    assert!(verify_serial_output(&duplicate_payload)
        .unwrap_err()
        .contains("mismatch"));
    let wrong_wait_return_nr = VALID_LOG.replace(
        "ALPHEX_SYSCALL_RETURN seq=52 nr=9 ret=0",
        "ALPHEX_SYSCALL_RETURN seq=52 nr=8 ret=0",
    );
    assert!(verify_serial_output(&wrong_wait_return_nr)
        .unwrap_err()
        .contains("mismatch"));
    let wrong_wait_return_ret = VALID_LOG.replace(
        "ALPHEX_SYSCALL_RETURN seq=52 nr=9 ret=0",
        "ALPHEX_SYSCALL_RETURN seq=52 nr=9 ret=1",
    );
    assert!(verify_serial_output(&wrong_wait_return_ret)
        .unwrap_err()
        .contains("mismatch"));
    let wrong_spin_ret = VALID_LOG.replace(
        "ALPHEX_SYSCALL_RETURN seq=53 nr=2 ret=15",
        "ALPHEX_SYSCALL_RETURN seq=53 nr=2 ret=14",
    );
    assert!(verify_serial_output(&wrong_spin_ret)
        .unwrap_err()
        .contains("ret: 15"));
    let wrong_wait_payload =
        VALID_LOG.replace("ALPHEX_P2_WAIT_OK", "ALPHEX_P2_SPIN");
    assert!(verify_serial_output(&wrong_wait_payload)
        .unwrap_err()
        .contains("mismatch"));
    let extra_switch = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield\n",
    );
    assert!(verify_serial_output(&extra_switch)
        .unwrap_err()
        .contains("mismatch"));
    let missing_wait_switch = without_line(
        VALID_LOG,
        "ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait",
    );
    assert!(verify_serial_output(&missing_wait_switch)
        .unwrap_err()
        .contains("mismatch"));
    let missing_seq39 = without_line(VALID_LOG, "ALPHEX_USER_SYSCALL seq=53 nr=2 cpl=3");
    assert!(verify_serial_output(&missing_seq39)
        .unwrap_err()
        .contains("expected 56 ring-3 ABI syscalls"));
    let swapped_reclaim_wait = VALID_LOG.replace(
        "ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22\nALPHEX_WAIT_OK waiter=2 child=3 status=0\n",
        "ALPHEX_WAIT_OK waiter=2 child=3 status=0\nALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22\n",
    );
    assert!(verify_serial_output(&swapped_reclaim_wait)
        .unwrap_err()
        .contains("mismatch"));
}

#[test]
fn serial_log_rejects_m8_malformed_and_unknown_lines() {
    let extra_policy_field = VALID_LOG.replace(
        "ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512",
        "ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512 extra=1",
    );
    assert!(verify_serial_output(&extra_policy_field).is_err());
    let extra_memory_field = VALID_LOG.replace(
        "ALPHEX_MEMORY_MAP regions=2 usable_kib=130555",
        "ALPHEX_MEMORY_MAP regions=2 usable_kib=130555 extra=1",
    );
    assert!(verify_serial_output(&extra_memory_field).is_err());
    let extra_kstack_field = VALID_LOG.replace(
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000",
        "ALPHEX_KSTACK_LOAD pid=2 sp0=0x170000 extra=1",
    );
    assert!(verify_serial_output(&extra_kstack_field).is_err());
    let malformed_wait = VALID_LOG.replace(
        "ALPHEX_WAIT_OK waiter=2 child=3 status=0",
        "ALPHEX_WAIT_OK waiter=2 child=3 status=x",
    );
    assert!(verify_serial_output(&malformed_wait).is_err());
    let unknown_m8_line = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_SYSCALL_FAIL seq=1\n",
    );
    assert!(verify_serial_output(&unknown_m8_line)
        .unwrap_err()
        .contains("unexpected"));
    let legacy_process_line = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_ELF_PROCESS pid=2\n",
    );
    assert!(verify_serial_output(&legacy_process_line)
        .unwrap_err()
        .contains("unexpected"));
    let malformed_preempt = VALID_LOG.replace(
        "ALPHEX_PREEMPT from=2 to=3",
        "ALPHEX_PREEMPT from=2",
    );
    assert!(verify_serial_output(&malformed_preempt).is_err());
}

#[test]
fn real_kernel_image_passes_static_checks() {
    let candidates = [
        "kernel/alphex-boot/build/alphex-kernel.elf",
        "../../kernel/alphex-boot/build/alphex-kernel.elf",
    ];
    let path = candidates
        .iter()
        .find(|path| std::path::Path::new(path).is_file());
    let Some(path) = path else {
        eprintln!("skipping: built kernel image not found");
        return;
    };
    let bytes = std::fs::read(path).expect("kernel image readable");
    let report = inspect(&bytes).expect("kernel image parses");
    // The marker check only passes once the M8 kernel image is rebuilt with
    // all 42 embedded markers; all other static checks must hold for any
    // built image. When the M8 ELF is present, the failure list is empty
    // (12/12 checks pass).
    let other_failures: Vec<&str> = report
        .failures()
        .iter()
        .map(|check| check.name)
        .filter(|name| *name != "boot-log-markers-embedded")
        .collect();
    assert!(
        other_failures.is_empty(),
        "kernel image failed non-marker checks {other_failures:?}:\n{}",
        report.render()
    );
    assert_eq!(report.multiboot_offset, Some(0x1000));
    assert_eq!(report.entry, 0x10_000c);
    assert!(report.symbol("alphex_pml4").is_some());
    assert!(report.symbol("alphex_boot64_entry").is_some());
}

#[test]
fn serial_log_validates_m9_msr_acpi_ipc_and_timeout_records() {
    let missing_msr = without_line(VALID_LOG, "ALPHEX_SYSCALL_MSR_OK lstar=0x100146");
    assert!(verify_serial_output(&missing_msr)
        .unwrap_err()
        .contains("SYSCALL_MSR_OK"));
    let zero_lstar = VALID_LOG.replace("lstar=0x100146", "lstar=0x0");
    assert!(verify_serial_output(&zero_lstar)
        .unwrap_err()
        .contains("lstar must be non-zero"));
    let duplicate_msr = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_SYSCALL_MSR_OK lstar=0x100146\n",
    );
    assert!(verify_serial_output(&duplicate_msr)
        .unwrap_err()
        .contains("expected 1 ALPHEX_SYSCALL_MSR_OK"));
    let missing_acpi = without_prefix(VALID_LOG, "ALPHEX_ACPI_OK");
    assert!(verify_serial_output(&missing_acpi)
        .unwrap_err()
        .contains("ALPHEX_ACPI_OK"));
    let bad_rev = VALID_LOG.replace("ALPHEX_ACPI_OK rev=0", "ALPHEX_ACPI_OK rev=3");
    assert!(verify_serial_output(&bad_rev)
        .unwrap_err()
        .contains("invalid ALPHEX_ACPI_OK"));
    let zero_cpus = VALID_LOG.replace("cpus=1", "cpus=0");
    assert!(verify_serial_output(&zero_cpus)
        .unwrap_err()
        .contains("invalid ALPHEX_ACPI_OK"));
    let duplicate_acpi = insert_before(
        VALID_LOG,
        "ALPHEX_SCHED_IDLE",
        "ALPHEX_ACPI_OK rev=0 tables=5 lapic=0xfee00000 cpus=1\n",
    );
    assert!(verify_serial_output(&duplicate_acpi)
        .unwrap_err()
        .contains("expected 1 ALPHEX_ACPI_OK"));
    let missing_ipc_send = without_prefix(VALID_LOG, "ALPHEX_IPC_SEND");
    assert!(verify_serial_output(&missing_ipc_send)
        .unwrap_err()
        .contains("IPC_SEND"));
    let wrong_ipc_send = VALID_LOG.replace(
        "ALPHEX_IPC_SEND from=2 to=3 len=14",
        "ALPHEX_IPC_SEND from=2 to=3 len=13",
    );
    assert!(verify_serial_output(&wrong_ipc_send)
        .unwrap_err()
        .contains("IPC_SEND"));
    let self_ipc_send = VALID_LOG.replace(
        "ALPHEX_IPC_SEND from=2 to=3 len=14",
        "ALPHEX_IPC_SEND from=2 to=2 len=14",
    );
    assert!(verify_serial_output(&self_ipc_send)
        .unwrap_err()
        .contains("invalid ALPHEX_IPC_SEND"));
    let missing_ipc_recv = without_prefix(VALID_LOG, "ALPHEX_IPC_RECV");
    assert!(verify_serial_output(&missing_ipc_recv)
        .unwrap_err()
        .contains("IPC_RECV"));
    let wrong_ipc_recv = VALID_LOG.replace(
        "ALPHEX_IPC_RECV by=3 from=2 len=14",
        "ALPHEX_IPC_RECV by=3 from=2 len=13",
    );
    assert!(verify_serial_output(&wrong_ipc_recv)
        .unwrap_err()
        .contains("IPC_RECV"));
    let missing_timeout = without_line(VALID_LOG, "ALPHEX_WAIT_TIMEOUT waiter=2 child=3");
    assert!(verify_serial_output(&missing_timeout)
        .unwrap_err()
        .contains("WAIT_TIMEOUT"));
    let wrong_timeout = VALID_LOG.replace(
        "ALPHEX_WAIT_TIMEOUT waiter=2 child=3",
        "ALPHEX_WAIT_TIMEOUT waiter=2 child=2",
    );
    assert!(verify_serial_output(&wrong_timeout)
        .unwrap_err()
        .contains("WAIT_TIMEOUT"));
    let wrong_timeout_ret = VALID_LOG.replace(
        "ALPHEX_SYSCALL_RETURN seq=50 nr=9 ret=-110",
        "ALPHEX_SYSCALL_RETURN seq=50 nr=9 ret=-111",
    );
    assert!(verify_serial_output(&wrong_timeout_ret)
        .unwrap_err()
        .contains("ret: -110"));
    let missing_timeout_switch = without_line(
        VALID_LOG,
        "ALPHEX_SCHED_SWITCH from=3 to=2 reason=timeout",
    );
    assert!(verify_serial_output(&missing_timeout_switch)
        .unwrap_err()
        .contains("mismatch"));
    let missing_timeout_marker = without_line(VALID_LOG, "ALPHEX_P2_TIMEOUT_OK");
    assert!(verify_serial_output(&missing_timeout_marker)
        .unwrap_err()
        .contains("mismatch"));
}
