use super::helpers::*;
use super::super::*;

fn hex_args<'a>(
    argv: &'a [&'a [u8]],
    envp: &'a [&'a [u8]],
) -> StackArgs<'a> {
    StackArgs { argv, envp }
}

#[test]
fn stack_layout_contains_argc_argv_envp_and_auxv() {
    let argv: [&[u8]; 2] = [b"init", b"--flag"];
    let envp: [&[u8]; 2] = [b"PATH=/bin", b"TERM=linux"];
    let args = hex_args(&argv, &envp);
    let entry = 0x40_0000;
    let stack = build_stack(&args, entry, Some(0x40_0040), 2).unwrap();

    assert_eq!(stack.stack_top, DEFAULT_STACK_TOP);
    assert_eq!(stack.initial_rsp % 16, 0);
    assert_eq!(stack.region_base % PAGE_SIZE, 0);
    assert_eq!(stack.region_len % PAGE_SIZE, 0);
    assert_eq!(stack.region_base + stack.region_len, stack.stack_top);
    assert_eq!(stack.image.len() as u64, stack.region_len);
    assert!(stack.initial_rsp >= stack.region_base);
    assert!(stack.initial_rsp < stack.stack_top);
    assert_eq!(stack.argc, 2);
    assert_eq!(stack.envc, 2);

    let rsp = stack.initial_rsp;
    let mut cursor = rsp;
    assert_eq!(stack.read_u64(cursor), Some(2));
    cursor += 8;
    let argv0 = stack.read_u64(cursor).unwrap();
    cursor += 8;
    let argv1 = stack.read_u64(cursor).unwrap();
    cursor += 8;
    assert_eq!(stack.read_u64(cursor), Some(0));
    cursor += 8;
    let env0 = stack.read_u64(cursor).unwrap();
    cursor += 8;
    let env1 = stack.read_u64(cursor).unwrap();
    cursor += 8;
    assert_eq!(stack.read_u64(cursor), Some(0));
    cursor += 8;

    assert_eq!(cstr_at(&stack, argv0).as_deref(), Some(&b"init"[..]));
    assert_eq!(cstr_at(&stack, argv1).as_deref(), Some(&b"--flag"[..]));
    assert_eq!(cstr_at(&stack, env0).as_deref(), Some(&b"PATH=/bin"[..]));
    assert_eq!(cstr_at(&stack, env1).as_deref(), Some(&b"TERM=linux"[..]));

    let expected_auxv = [
        (AT_PAGESZ, PAGE_SIZE),
        (AT_ENTRY, entry),
        (AT_PHDR, 0x40_0040),
        (AT_PHNUM, 2),
        (AT_NULL, 0),
    ];
    for (tag, value) in expected_auxv {
        assert_eq!(stack.read_u64(cursor), Some(tag));
        cursor += 8;
        assert_eq!(stack.read_u64(cursor), Some(value));
        cursor += 8;
    }
    assert_eq!(stack.auxv.len(), 5);
    assert_eq!(stack.auxv[0], AuxvEntry { tag: AT_PAGESZ, value: PAGE_SIZE });
    assert_eq!(stack.auxv[1], AuxvEntry { tag: AT_ENTRY, value: entry });
    assert_eq!(stack.auxv[2], AuxvEntry { tag: AT_PHDR, value: 0x40_0040 });
    assert_eq!(stack.auxv[3], AuxvEntry { tag: AT_PHNUM, value: 2 });
    assert_eq!(stack.auxv[4], AuxvEntry { tag: AT_NULL, value: 0 });

    // Table ends at or before the string block, which ends at stack_top.
    assert!(cursor <= stack.region_base + stack.region_len);
    assert_eq!(
        stack.read_u64(stack.stack_top),
        None,
        "reads past stack top must fail"
    );
    assert_eq!(stack.read_u64(stack.region_base), Some(0));
}

#[test]
fn stack_layout_handles_empty_args_and_strings() {
    let args = hex_args(&[], &[]);
    let stack = build_stack(&args, 0x40_0000, None, 1).unwrap();
    assert_eq!(stack.argc, 0);
    assert_eq!(stack.envc, 0);
    assert_eq!(stack.initial_rsp % 16, 0);
    let rsp = stack.initial_rsp;
    assert_eq!(stack.read_u64(rsp), Some(0)); // argc = 0
    assert_eq!(stack.read_u64(rsp + 8), Some(0)); // argv terminator
    assert_eq!(stack.read_u64(rsp + 16), Some(0)); // envp terminator
    assert_eq!(stack.read_u64(rsp + 24), Some(AT_PAGESZ));
    assert_eq!(stack.read_u64(rsp + 32), Some(PAGE_SIZE));
    assert_eq!(stack.auxv[2], AuxvEntry { tag: AT_PHDR, value: 0 });

    let argv: [&[u8]; 1] = [b""];
    let empty = build_stack(&hex_args(&argv, &[]), 0x40_0000, None, 1).unwrap();
    let ptr = empty.read_u64(empty.initial_rsp + 8).unwrap();
    assert_eq!(cstr_at(&empty, ptr), Some(Vec::new()));
}

#[test]
fn stack_rejects_nul_and_argument_limits() {
    let with_nul: [&[u8]; 1] = [b"bad\0arg"];
    assert_eq!(
        build_stack(&hex_args(&with_nul, &[]), 0x40_0000, None, 1),
        Err(LoadError::NulByteInString)
    );
    let env_nul: [&[u8]; 1] = [b"A=B\0C"];
    assert_eq!(
        build_stack(&hex_args(&[], &env_nul), 0x40_0000, None, 1),
        Err(LoadError::NulByteInString)
    );

    let many_storage: Vec<Vec<u8>> = (0..=MAX_ARGS).map(|_| b"x".to_vec()).collect();
    let many: Vec<&[u8]> = many_storage.iter().map(Vec::as_slice).collect();
    assert_eq!(
        build_stack(&hex_args(&many, &[]), 0x40_0000, None, 1),
        Err(LoadError::TooManyArguments)
    );

    let env_storage: Vec<Vec<u8>> = (0..=MAX_ENV).map(|_| b"x".to_vec()).collect();
    let env_many: Vec<&[u8]> = env_storage.iter().map(Vec::as_slice).collect();
    assert_eq!(
        build_stack(&hex_args(&[], &env_many), 0x40_0000, None, 1),
        Err(LoadError::TooManyEnvironment)
    );

    let huge = vec![b'a'; MAX_STACK_STRING_BYTES + 1];
    let huge_refs: [&[u8]; 1] = [huge.as_slice()];
    assert_eq!(
        build_stack(&hex_args(&huge_refs, &[]), 0x40_0000, None, 1),
        Err(LoadError::StackStringsTooLarge)
    );
}

#[test]
fn stack_rejects_region_above_size_cap() {
    // MAX_ARGS strings of 1023 bytes + NUL fill the string byte budget
    // exactly, but the pointer table plus page rounding exceed MAX_STACK_BYTES.
    let storage: Vec<Vec<u8>> = (0..MAX_ARGS)
        .map(|_| vec![b'a'; 1023])
        .collect();
    let args_vec: Vec<&[u8]> = storage.iter().map(Vec::as_slice).collect();
    assert_eq!(
        build_stack(&hex_args(&args_vec, &[]), 0x40_0000, None, 1),
        Err(LoadError::StackTooLarge)
    );
}

#[test]
fn loader_plan_derives_registers_and_phdr_address() {
    let phdrs = [
        load(RX, 0, 0x40_0000, 0x1000, 0x1000),
        load(RW, 0x1000, 0x40_1000, 0x100, 0x100),
    ];
    let bytes = build_elf(0x40_0100, &phdrs);
    let argv: [&[u8]; 1] = [b"prog"];
    let envp: [&[u8]; 2] = [b"A=B", b"C=D"];
    let plan = build_loader_plan(&bytes, &hex_args(&argv, &envp)).unwrap();

    assert_eq!(plan.image.entry, 0x40_0100);
    assert_eq!(plan.image.phdr_vaddr, Some(0x40_0040));
    assert_eq!(plan.image.total_pages, 2);
    assert_eq!(plan.image.brk_start, 0x40_2000);
    assert_eq!(plan.stack.argc, 1);
    assert_eq!(plan.stack.envc, 2);
    assert_eq!(plan.stack.auxv[1], AuxvEntry { tag: AT_ENTRY, value: 0x40_0100 });
    assert_eq!(plan.stack.auxv[2], AuxvEntry { tag: AT_PHDR, value: 0x40_0040 });
    assert_eq!(plan.stack.auxv[3], AuxvEntry { tag: AT_PHNUM, value: 2 });
    assert_eq!(plan.registers, InitialRegisters::new(0x40_0100, plan.stack.initial_rsp));
    assert_eq!(plan.registers.rip, 0x40_0100);
    assert_eq!(plan.registers.rsp, plan.stack.initial_rsp);
    assert_eq!(plan.registers.rax, 0);
    assert_eq!(plan.registers.rbx, 0);
    assert_eq!(plan.registers.rcx, 0);
    assert_eq!(plan.registers.rdx, 0);
    assert_eq!(plan.registers.rsi, 0);
    assert_eq!(plan.registers.rdi, 0);
    assert_eq!(plan.registers.rbp, 0);
    assert_eq!(plan.registers.r8, 0);
    assert_eq!(plan.registers.r9, 0);
    assert_eq!(plan.registers.r10, 0);
    assert_eq!(plan.registers.r11, 0);
    assert_eq!(plan.registers.r12, 0);
    assert_eq!(plan.registers.r13, 0);
    assert_eq!(plan.registers.r14, 0);
    assert_eq!(plan.registers.r15, 0);
    assert_eq!(plan.registers.rflags, 0);
}

#[test]
fn loader_plan_rejects_stack_overlapping_image() {
    let overlap_vaddr = 0x0000_7FFF_FFFF_E000;
    let phdrs = [load(RX, 0x1000, overlap_vaddr, 0x100, 0x2000)];
    let bytes = build_elf(overlap_vaddr, &phdrs);
    let argv: [&[u8]; 1] = [b"x"];
    assert_eq!(
        build_loader_plan(&bytes, &hex_args(&argv, &[])),
        Err(LoadError::StackOverlapsImage)
    );
}

#[test]
fn loader_plan_is_deterministic_across_runs_and_header_order() {
    let first = build_loader_plan(&valid_image(), &hex_args(&[b"prog"], &[b"X=1"])).unwrap();
    let second = build_loader_plan(&valid_image(), &hex_args(&[b"prog"], &[b"X=1"])).unwrap();
    assert_eq!(first, second);

    let reversed = build_elf(
        0x40_0000,
        &[
            load(RW, 0x2000, 0x40_1000, 0x100, 0x2000),
            load(RX, 0x1000, 0x40_0000, 0x200, 0x300),
        ],
    );
    let third = build_loader_plan(&reversed, &hex_args(&[b"prog"], &[b"X=1"])).unwrap();
    assert_eq!(first.image, third.image);
    assert_eq!(first.stack, third.stack);
    assert_eq!(first.registers, third.registers);

    let phdrs = [
        load(RW, 0x1000, 0x40_1000, 0x100, 0x100),
        load(RX, 0, 0x40_0000, 0x1000, 0x1000),
    ];
    let unsorted = build_elf(0x40_0100, &phdrs);
    let sorted = build_elf(
        0x40_0100,
        &[
            load(RX, 0, 0x40_0000, 0x1000, 0x1000),
            load(RW, 0x1000, 0x40_1000, 0x100, 0x100),
        ],
    );
    let a = build_loader_plan(&unsorted, &hex_args(&[b"p"], &[])).unwrap();
    let b = build_loader_plan(&sorted, &hex_args(&[b"p"], &[])).unwrap();
    assert_eq!(a, b);
}

#[test]
fn parser_never_panics_on_truncated_or_mutated_images() {
    let bytes = valid_image();
    for len in 0..=bytes.len() {
        let slice = &bytes[..len];
        let result = parse_load_plan(slice);
        if len < ELF64_HEADER_SIZE {
            assert_eq!(result, Err(LoadError::TooSmall));
        } else if len == bytes.len() {
            assert!(result.is_ok());
        }
    }

    let mut mutated = bytes.clone();
    let mut state = 0x1234_5678_u32;
    for _ in 0..1024 {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let index = (state as usize) % mutated.len();
        mutated[index] ^= (state >> 24) as u8;
        let _ = parse_load_plan(&mutated);
    }

    for fake in [vec![0u8; 64], vec![0xFFu8; 64], vec![0u8; 200]] {
        assert_eq!(parse_load_plan(&fake), Err(LoadError::BadMagic));
    }
    let mut hostile = vec![0u8; ELF64_HEADER_SIZE];
    hostile[0..4].copy_from_slice(&ELF_MAGIC);
    hostile[4] = ELFCLASS64;
    hostile[5] = ELFDATA2LSB;
    hostile[6] = 1;
    patch_u16(&mut hostile, E_TYPE_OFFSET, ET_EXEC);
    patch_u16(&mut hostile, E_MACHINE_OFFSET, EM_X86_64);
    patch_u32(&mut hostile, E_VERSION_OFFSET, 1);
    patch_u64(&mut hostile, E_PHOFF_OFFSET, u64::MAX);
    patch_u16(&mut hostile, E_PHENTSIZE_OFFSET, u16::MAX);
    patch_u16(&mut hostile, E_PHNUM_OFFSET, u16::MAX);
    assert_eq!(
        parse_load_plan(&hostile),
        Err(LoadError::TooManyProgramHeaders)
    );
}

#[test]
fn errors_have_stable_labels_and_display() {
    fn assert_error<E: std::error::Error>() {}
    assert_error::<LoadError>();
    let errors = [
        LoadError::TooSmall,
        LoadError::BadMagic,
        LoadError::NotElf64,
        LoadError::NotLittleEndian,
        LoadError::UnsupportedVersion,
        LoadError::UnsupportedType,
        LoadError::UnsupportedMachine,
        LoadError::NoProgramHeaders,
        LoadError::TooManyProgramHeaders,
        LoadError::BadProgramHeaderSize,
        LoadError::ProgramHeadersOutOfBounds,
        LoadError::SegmentOutOfBounds,
        LoadError::SegmentMisaligned,
        LoadError::SegmentOverflow,
        LoadError::FileSizeExceedsMemorySize,
        LoadError::EmptySegment,
        LoadError::WxSegment,
        LoadError::UnsupportedInterpreter,
        LoadError::TooManyLoadSegments,
        LoadError::SegmentTooLarge,
        LoadError::TotalMemoryTooLarge,
        LoadError::AddressOutOfRange,
        LoadError::OverlappingSegments,
        LoadError::EntryOutOfRange,
        LoadError::NoLoadSegments,
        LoadError::TooManyArguments,
        LoadError::TooManyEnvironment,
        LoadError::StackStringsTooLarge,
        LoadError::NulByteInString,
        LoadError::StackTooLarge,
        LoadError::StackOverlapsImage,
    ];
    for error in errors {
        let label = error.as_str();
        assert!(!label.is_empty());
        assert_eq!(error.to_string(), label);
    }
    assert_eq!(LoadError::WxSegment.to_string(), "wx-segment");
    assert_eq!(LoadError::UnsupportedInterpreter.to_string(), "unsupported-interpreter");
}
