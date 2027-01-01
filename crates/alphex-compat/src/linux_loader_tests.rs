use super::*;

#[path = "linux_loader_tests/helpers.rs"]
mod helpers;
#[path = "linux_loader_tests/more.rs"]
mod more;
use helpers::*;

#[test]
fn valid_image_produces_sorted_load_plan() {
    let bytes = valid_image();
    let plan = parse_load_plan(&bytes).unwrap();
    assert_eq!(plan.entry, 0x40_0000);
    assert_eq!(plan.phoff, 64);
    assert_eq!(plan.phentsize, 56);
    assert_eq!(plan.phnum, 2);
    assert_eq!(plan.phdr_vaddr, None);
    assert_eq!(plan.segments.len(), 2);

    let first = plan.segments[0];
    assert_eq!(first.vaddr, 0x40_0000);
    assert_eq!(first.file_offset, 0x1000);
    assert_eq!(first.filesz, 0x200);
    assert_eq!(first.memsz, 0x300);
    assert_eq!(first.pages, 1);
    assert_eq!(first.permissions, Permissions::from_raw(RX));
    assert!(first.permissions.readable());
    assert!(first.permissions.executable());
    assert!(!first.permissions.writable());
    assert_eq!(first.zero_fill_bytes, 0x100);
    assert_eq!(first.mapped_bytes(), Some(4096));
    assert_eq!(first.memory_end(), Some(0x40_0300));
    assert_eq!(first.page_end(), Some(0x40_1000));

    let second = plan.segments[1];
    assert_eq!(second.vaddr, 0x40_1000);
    assert_eq!(second.pages, 2);
    assert_eq!(second.zero_fill_bytes, 0x1f00);

    assert_eq!(plan.total_pages, 3);
    assert_eq!(plan.total_mapped_bytes, 3 * PAGE_SIZE);
    assert_eq!(plan.brk_start, 0x40_3000);
    assert_eq!(plan, parse_load_plan(&bytes).unwrap());
}

#[test]
fn rejects_malformed_ident_version_type_and_machine() {
    assert_eq!(parse_load_plan(&[]), Err(LoadError::TooSmall));
    let valid = valid_image();
    assert_eq!(
        parse_load_plan(&valid[..ELF64_HEADER_SIZE - 1]),
        Err(LoadError::TooSmall)
    );

    let mut bad = valid.clone();
    bad[1] = b'X';
    assert_eq!(parse_load_plan(&bad), Err(LoadError::BadMagic));

    let mut bad = valid.clone();
    bad[4] = 1;
    assert_eq!(parse_load_plan(&bad), Err(LoadError::NotElf64));

    let mut bad = valid.clone();
    bad[5] = 2;
    assert_eq!(parse_load_plan(&bad), Err(LoadError::NotLittleEndian));

    let mut bad = valid.clone();
    bad[6] = 2;
    assert_eq!(parse_load_plan(&bad), Err(LoadError::UnsupportedVersion));

    let mut bad = valid.clone();
    patch_u32(&mut bad, 20, 2);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::UnsupportedVersion));

    for bad_type in [0u16, 1, 3, 4] {
        let mut bad = valid.clone();
        patch_u16(&mut bad, 16, bad_type);
        assert_eq!(
            parse_load_plan(&bad),
            Err(LoadError::UnsupportedType),
            "e_type {bad_type}"
        );
    }

    let mut bad = valid.clone();
    patch_u16(&mut bad, 18, 0x00B7);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::UnsupportedMachine));
}

#[test]
fn rejects_bad_program_header_tables() {
    let mut bad = valid_image();
    patch_u16(&mut bad, E_PHNUM_OFFSET, 0);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::NoProgramHeaders));

    let mut bad = valid_image();
    patch_u16(&mut bad, E_PHNUM_OFFSET, (MAX_PROGRAM_HEADERS + 1) as u16);
    assert_eq!(
        parse_load_plan(&bad),
        Err(LoadError::TooManyProgramHeaders)
    );

    let mut bad = valid_image();
    patch_u16(&mut bad, E_PHENTSIZE_OFFSET, 55);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::BadProgramHeaderSize));

    let mut bad = valid_image();
    patch_u64(&mut bad, E_PHOFF_OFFSET, u64::MAX);
    assert_eq!(
        parse_load_plan(&bad),
        Err(LoadError::ProgramHeadersOutOfBounds)
    );

    let bad = &valid_image()[..ELF64_HEADER_SIZE + 10];
    assert_eq!(
        parse_load_plan(bad),
        Err(LoadError::ProgramHeadersOutOfBounds)
    );
}

#[test]
fn rejects_wx_segments() {
    let mut bad = single_rx();
    patch_u32(&mut bad, PH0 + 4, RX | Permissions::WRITE.bits());
    assert_eq!(parse_load_plan(&bad), Err(LoadError::WxSegment));

    let mut bad = single_rx();
    patch_u32(&mut bad, PH0 + 4, Permissions::READ.bits() | Permissions::WRITE.bits());
    // Non-executable RW is fine on its own, but then entry is not executable.
    assert_eq!(parse_load_plan(&bad), Err(LoadError::EntryOutOfRange));

    let mut bad = single_rx();
    patch_u32(&mut bad, PH0 + 4, Permissions::WRITE.bits() | Permissions::EXECUTE.bits());
    assert_eq!(parse_load_plan(&bad), Err(LoadError::WxSegment));
}

#[test]
fn rejects_invalid_entry_point() {
    let mut bad = single_rx();
    patch_u64(&mut bad, E_ENTRY_OFFSET, 0x40_1000);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::EntryOutOfRange));

    let mut bad = single_rx();
    patch_u64(&mut bad, E_ENTRY_OFFSET, 0x40_0100);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::EntryOutOfRange));

    let mut bad = single_rx();
    patch_u64(&mut bad, E_ENTRY_OFFSET, 0x40_00ff);
    assert!(parse_load_plan(&bad).is_ok());

    // Entry inside a non-executable segment is rejected.
    let mut bad = valid_image();
    patch_u64(&mut bad, E_ENTRY_OFFSET, 0x40_1000);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::EntryOutOfRange));
}

#[test]
fn rejects_missing_load_segments_and_interpreter() {
    let no_load = build_elf(
        0x40_0000,
        &[Phdr {
            p_type: 0x6474_e551, // PT_GNU_STACK
            flags: RW,
            offset: 0,
            vaddr: 0,
            filesz: 0,
            memsz: 0,
        }],
    );
    assert_eq!(parse_load_plan(&no_load), Err(LoadError::NoLoadSegments));

    let mut with_interp = single_rx();
    with_interp.extend_from_slice(&[0u8; ELF64_PHDR_SIZE]);
    let mut phdrs = vec![load(RX, 0x1000, 0x40_0000, 0x100, 0x100)];
    phdrs.push(Phdr {
        p_type: PT_INTERP,
        flags: R,
        offset: 0x100,
        vaddr: 0,
        filesz: 0,
        memsz: 0,
    });
    let interp_image = build_elf(0x40_0000, &phdrs);
    assert_eq!(
        parse_load_plan(&interp_image),
        Err(LoadError::UnsupportedInterpreter)
    );
}

#[test]
fn rejects_out_of_bounds_and_overflowing_segments() {
    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 32, 0x200); // filesz
    patch_u64(&mut bad, PH0 + 40, 0x100); // memsz
    assert_eq!(
        parse_load_plan(&bad),
        Err(LoadError::FileSizeExceedsMemorySize)
    );

    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 8, 0x2000); // aligned offset
    patch_u64(&mut bad, PH0 + 32, 0x1000);
    patch_u64(&mut bad, PH0 + 40, 0x1000);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::SegmentOutOfBounds));

    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 16, 0xFFFF_FFFF_FFFF_F000);
    patch_u64(&mut bad, PH0 + 40, 0x2000);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::SegmentOverflow));

    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 16, 0);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::AddressOutOfRange));

    // A segment ending exactly at the exclusive upper bound is allowed.
    let mut boundary = single_rx();
    patch_u64(&mut boundary, PH0 + 16, USER_ADDR_MAX - PAGE_SIZE);
    patch_u64(&mut boundary, PH0 + 32, 1);
    patch_u64(&mut boundary, PH0 + 40, 1);
    patch_u64(&mut boundary, E_ENTRY_OFFSET, USER_ADDR_MAX - PAGE_SIZE);
    assert!(parse_load_plan(&boundary).is_ok());

    // One byte past the upper bound is rejected.
    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 16, USER_ADDR_MAX - PAGE_SIZE);
    patch_u64(&mut bad, PH0 + 32, 1);
    patch_u64(&mut bad, PH0 + 40, PAGE_SIZE + 1);
    patch_u64(&mut bad, E_ENTRY_OFFSET, USER_ADDR_MAX - PAGE_SIZE);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::AddressOutOfRange));

    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 16, USER_ADDR_MAX);
    patch_u64(&mut bad, E_ENTRY_OFFSET, USER_ADDR_MAX);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::AddressOutOfRange));
}

#[test]
fn rejects_misaligned_segments() {
    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 16, 0x40_0001);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::SegmentMisaligned));

    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 8, 0x1001);
    patch_u64(&mut bad, PH0 + 32, 1);
    patch_u64(&mut bad, PH0 + 40, 1);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::SegmentMisaligned));
}

#[test]
fn rejects_empty_oversized_and_excessive_segments() {
    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 32, 0);
    patch_u64(&mut bad, PH0 + 40, 0);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::EmptySegment));

    let mut bad = single_rx();
    patch_u64(&mut bad, PH0 + 32, 0x10);
    patch_u64(&mut bad, PH0 + 40, MAX_SEGMENT_BYTES + 1);
    assert_eq!(parse_load_plan(&bad), Err(LoadError::SegmentTooLarge));

    let mut phdrs = Vec::new();
    for index in 0..=MAX_LOAD_SEGMENTS {
        phdrs.push(load(
            RX,
            0x1000,
            0x40_0000 + (index as u64) * 0x1000,
            0x10,
            0x10,
        ));
    }
    let too_many = build_elf(0x40_0000, &phdrs);
    assert_eq!(
        parse_load_plan(&too_many),
        Err(LoadError::TooManyLoadSegments)
    );

    let huge = MAX_SEGMENT_BYTES; // 256 MiB = 65536 pages
    let phdrs = vec![
        load(RX, 0x1000, 0x40_0000, 0x10, huge),
        load(RW, 0x2000, 0x40_0000 + huge, 0x10, huge),
        load(RW, 0x3000, 0x40_0000 + 2 * huge, 0x10, huge),
    ];
    let too_large = build_elf(0x40_0000, &phdrs);
    assert_eq!(
        parse_load_plan(&too_large),
        Err(LoadError::TotalMemoryTooLarge)
    );
}

#[test]
fn rejects_overlapping_segments_and_sorts_unsorted_headers() {
    let overlap = build_elf(
        0x40_0000,
        &[
            load(RX, 0x1000, 0x40_0000, 0x100, 0x100),
            load(RW, 0x2000, 0x40_0000, 0x100, 0x100),
        ],
    );
    assert_eq!(parse_load_plan(&overlap), Err(LoadError::OverlappingSegments));

    let page_overlap = build_elf(
        0x40_0000,
        &[
            load(RX, 0x1000, 0x40_0000, 0x100, 0x1800),
            load(RW, 0x2000, 0x40_1000, 0x100, 0x100),
        ],
    );
    assert_eq!(
        parse_load_plan(&page_overlap),
        Err(LoadError::OverlappingSegments)
    );

    let sorted = valid_image();
    let reversed = build_elf(
        0x40_0000,
        &[
            load(RW, 0x2000, 0x40_1000, 0x100, 0x2000),
            load(RX, 0x1000, 0x40_0000, 0x200, 0x300),
        ],
    );
    assert_eq!(parse_load_plan(&sorted).unwrap(), parse_load_plan(&reversed).unwrap());
}
