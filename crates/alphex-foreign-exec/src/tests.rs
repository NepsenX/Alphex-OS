//! Host tests for `alphex-foreign-exec`.

use super::*;
use crate::android::{classify_android, parse_android_elf64, plan_android};
use crate::linux::{classify_and_plan_linux, classify_linux, plan_linux_x86_64};
use crate::macos::{classify_macos, parse_macho64, plan_macos_macho};
use crate::syscall::{
    DispatchError, LINUX_EFAULT, LINUX_EINVAL, LINUX_ENOSYS, LINUX_EOVERFLOW, dispatch_linux,
    dispatch_linux_raw,
};
use crate::windows::{classify_windows, parse_pe64, plan_windows_pe64};
use alphex_abi::{
    AbiError, Access, ClockKind, Syscall, SyscallError, SyscallNumber, UserMemory,
    USER_ADDRESS_LIMIT,
};
use alphex_compat::linux_loader::{
    AT_ENTRY, AT_NULL, AT_PAGESZ, LoadError, MAX_ARGS, PAGE_SIZE, StackArgs,
};
use alphex_compat::{BinaryFormat, NativeArch, RuntimeRequirement};
use alphex_linux_abi::{
    LINUX_AT_FDCWD, LINUX_CLOCK_MONOTONIC, LinuxSyscallRequest, UnsupportedReason, linux_map_flags,
    linux_nr, linux_open_flags, linux_prot,
};

fn put_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_u32_be(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn put_u64_be(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_be_bytes());
}

#[derive(Clone, Copy)]
struct TestPhdr {
    p_type: u32,
    p_flags: u32,
    p_offset: u64,
    p_vaddr: u64,
    p_filesz: u64,
    p_memsz: u64,
}

fn build_elf_with(
    e_type: u16,
    e_machine: u16,
    e_entry: u64,
    phdrs: &[TestPhdr],
) -> Vec<u8> {
    let mut max_end = 0x3000u64;
    for phdr in phdrs {
        let end = phdr.p_offset.saturating_add(phdr.p_filesz);
        if end > max_end && end < 0x100_000 {
            max_end = end;
        }
    }
    let mut bytes = vec![0u8; max_end as usize];
    bytes[0..4].copy_from_slice(&[0x7F, b'E', b'L', b'F']);
    bytes[4] = 2; // ELFCLASS64
    bytes[5] = 1; // little-endian
    bytes[6] = 1; // EI_VERSION
    put_u16(&mut bytes, 16, e_type);
    put_u16(&mut bytes, 18, e_machine);
    put_u32(&mut bytes, 20, 1);
    put_u64(&mut bytes, 24, e_entry);
    put_u64(&mut bytes, 32, 64);
    put_u16(&mut bytes, 54, 56);
    put_u16(&mut bytes, 56, phdrs.len() as u16);
    for (index, phdr) in phdrs.iter().enumerate() {
        let offset = 64 + index * 56;
        put_u32(&mut bytes, offset, phdr.p_type);
        put_u32(&mut bytes, offset + 4, phdr.p_flags);
        put_u64(&mut bytes, offset + 8, phdr.p_offset);
        put_u64(&mut bytes, offset + 16, phdr.p_vaddr);
        put_u64(&mut bytes, offset + 24, phdr.p_vaddr);
        put_u64(&mut bytes, offset + 32, phdr.p_filesz);
        put_u64(&mut bytes, offset + 40, phdr.p_memsz);
        put_u64(&mut bytes, offset + 48, PAGE_SIZE);
    }
    bytes
}

fn base_phdrs() -> [TestPhdr; 2] {
    [
        TestPhdr {
            p_type: 1,
            p_flags: 5, // R|X
            p_offset: 0x1000,
            p_vaddr: 0x40_0000,
            p_filesz: 0x100,
            p_memsz: 0x100,
        },
        TestPhdr {
            p_type: 1,
            p_flags: 6, // R|W
            p_offset: 0x2000,
            p_vaddr: 0x40_1000,
            p_filesz: 0x100,
            p_memsz: 0x100,
        },
    ]
}

fn base_elf() -> Vec<u8> {
    let phdrs = base_phdrs();
    build_elf_with(2, 62, 0x40_0000, &phdrs)
}

fn empty_args() -> StackArgs<'static> {
    StackArgs {
        argv: &[],
        envp: &[],
    }
}

fn phdr_offset(index: usize) -> usize {
    64 + index * 56
}

fn base_pe64() -> Vec<u8> {
    let mut bytes = vec![0u8; 0x400];
    bytes[0..2].copy_from_slice(b"MZ");
    put_u32(&mut bytes, 0x3C, 0x80);
    bytes[0x80..0x84].copy_from_slice(b"PE\0\0");
    let coff = 0x84;
    put_u16(&mut bytes, coff, 0x8664);
    put_u16(&mut bytes, coff + 2, 1);
    put_u16(&mut bytes, coff + 16, 0xF0);
    let opt = 0x98;
    put_u16(&mut bytes, opt, 0x020B);
    put_u32(&mut bytes, opt + 16, 0x1000);
    put_u64(&mut bytes, opt + 24, 0x1_4000_0000);
    put_u32(&mut bytes, opt + 32, 0x1000);
    put_u32(&mut bytes, opt + 36, 0x200);
    put_u32(&mut bytes, opt + 56, 0x2000);
    put_u32(&mut bytes, opt + 60, 0x200);
    let sec = opt + 0xF0;
    bytes[sec..sec + 5].copy_from_slice(b".text");
    put_u32(&mut bytes, sec + 8, 0x100);
    put_u32(&mut bytes, sec + 12, 0x1000);
    put_u32(&mut bytes, sec + 16, 0x100);
    put_u32(&mut bytes, sec + 20, 0x200);
    put_u32(&mut bytes, sec + 36, 0x6000_0020);
    bytes
}

fn thin_macho64(cputype: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 32];
    bytes[0..4].copy_from_slice(&[0xCF, 0xFA, 0xED, 0xFE]);
    put_u32(&mut bytes, 4, cputype);
    put_u32(&mut bytes, 8, 3);
    put_u32(&mut bytes, 12, 2);
    bytes
}

fn thin_macho64_lc_main(entry_off: u64) -> Vec<u8> {
    let mut bytes = vec![0u8; 56];
    bytes[0..4].copy_from_slice(&[0xCF, 0xFA, 0xED, 0xFE]);
    put_u32(&mut bytes, 4, macos::CPU_TYPE_X86_64);
    put_u32(&mut bytes, 8, 3);
    put_u32(&mut bytes, 12, 2);
    put_u32(&mut bytes, 16, 1);
    put_u32(&mut bytes, 20, 24);
    put_u32(&mut bytes, 32, macos::LC_MAIN);
    put_u32(&mut bytes, 36, 24);
    put_u64(&mut bytes, 40, entry_off);
    bytes
}

fn apk_fixture() -> Vec<u8> {
    let mut bytes = b"PK\x03\x04".to_vec();
    bytes.extend_from_slice(&[0u8; 16]);
    bytes.extend_from_slice(b"AndroidManifest.xml");
    bytes.extend_from_slice(&[0u8; 32]);
    bytes
}

fn user_memory() -> InMemoryUserSpace {
    InMemoryUserSpace::new(0x1_0000, 0x1_0000).expect("valid user memory region")
}

const DATA: u64 = 0x1_0100;

// ---------------------------------------------------------------------------
// Linux static ELF64 loader/execution-plan tests
// ---------------------------------------------------------------------------

#[test]
fn linux_plan_valid_static_elf64() {
    let argv: [&[u8]; 2] = [b"prog", b"arg1"];
    let envp: [&[u8]; 1] = [b"PATH=/bin"];
    let args = StackArgs {
        argv: &argv,
        envp: &envp,
    };
    let plan = plan_linux_x86_64(&base_elf(), &args).expect("static ELF plan");
    assert_eq!(plan.entry(), 0x40_0000);
    assert_eq!(plan.segments().len(), 2);
    assert_eq!(plan.segments()[0].vaddr, 0x40_0000);
    assert!(plan.segments()[0].permissions.executable());
    assert!(!plan.segments()[0].permissions.writable());
    assert_eq!(plan.segments()[1].vaddr, 0x40_1000);
    assert!(plan.segments()[1].permissions.writable());
    assert!(!plan.segments()[1].permissions.executable());
    assert_eq!(plan.image().total_pages, 2);
    assert_eq!(plan.image().total_mapped_bytes, 2 * PAGE_SIZE);
    assert_eq!(plan.image().brk_start, 0x40_2000);
    assert_eq!(plan.image().phdr_vaddr, None);
    assert_eq!(plan.registers().rip, 0x40_0000);
    assert_eq!(plan.registers().rsp, plan.stack().initial_rsp);
    assert_eq!(plan.registers().rax, 0);
    assert_eq!(plan.stack().argc, 2);
    assert_eq!(plan.stack().envc, 1);
    assert_eq!(plan.stack().initial_rsp % 16, 0);
    assert_eq!(plan.stack().read_u64(plan.stack().initial_rsp), Some(2));
    let tags: Vec<u64> = plan.stack().auxv.iter().map(|entry| entry.tag).collect();
    assert!(tags.contains(&AT_PAGESZ));
    assert!(tags.contains(&AT_ENTRY));
    assert_eq!(tags.last(), Some(&AT_NULL));
    for entry in &plan.stack().auxv {
        if entry.tag == AT_ENTRY {
            assert_eq!(entry.value, 0x40_0000);
        }
    }
}

#[test]
fn linux_plan_rejects_pt_interp() {
    let mut phdrs = base_phdrs().to_vec();
    phdrs.push(TestPhdr {
        p_type: 3,
        p_flags: 4,
        p_offset: 0x100,
        p_vaddr: 0x40_0200,
        p_filesz: 0,
        p_memsz: 0,
    });
    let elf = build_elf_with(2, 62, 0x40_0000, &phdrs);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::DynamicLinkingUnsupported)
    );
}

#[test]
fn linux_plan_rejects_pt_dynamic() {
    let mut phdrs = base_phdrs().to_vec();
    phdrs.push(TestPhdr {
        p_type: linux::PT_DYNAMIC,
        p_flags: 6,
        p_offset: 0x2500,
        p_vaddr: 0x40_2000,
        p_filesz: 0x10,
        p_memsz: 0x10,
    });
    let elf = build_elf_with(2, 62, 0x40_0000, &phdrs);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::DynamicLinkingUnsupported)
    );
}

#[test]
fn linux_plan_rejects_non_exec_types() {
    let phdrs = base_phdrs();
    for e_type in [1u16, 3, 4] {
        let elf = build_elf_with(e_type, 62, 0x40_0000, &phdrs);
        assert_eq!(
            plan_linux_x86_64(&elf, &empty_args()),
            Err(ForeignExecError::Elf(LoadError::UnsupportedType))
        );
    }
}

#[test]
fn linux_plan_rejects_wrong_machine_and_header_identity() {
    let phdrs = base_phdrs();
    let aarch64 = build_elf_with(2, 183, 0x40_0000, &phdrs);
    assert_eq!(
        plan_linux_x86_64(&aarch64, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::UnsupportedMachine))
    );
    let mut bad_magic = base_elf();
    bad_magic[0] = b'X';
    assert_eq!(
        plan_linux_x86_64(&bad_magic, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::BadMagic))
    );
    let mut elf32 = base_elf();
    elf32[4] = 1;
    assert_eq!(
        plan_linux_x86_64(&elf32, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::NotElf64))
    );
    let mut big_endian = base_elf();
    big_endian[5] = 2;
    assert_eq!(
        plan_linux_x86_64(&big_endian, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::NotLittleEndian))
    );
    assert_eq!(
        plan_linux_x86_64(&[0u8; 16], &empty_args()),
        Err(ForeignExecError::Elf(LoadError::TooSmall))
    );
}

#[test]
fn linux_plan_rejects_wx_segment() {
    let phdrs = [TestPhdr {
        p_type: 1,
        p_flags: 7, // R|W|X
        p_offset: 0x1000,
        p_vaddr: 0x40_0000,
        p_filesz: 0x100,
        p_memsz: 0x100,
    }];
    let elf = build_elf_with(2, 62, 0x40_0000, &phdrs);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::WxSegment))
    );
}

#[test]
fn linux_plan_rejects_invalid_segment_ranges() {
    let mut elf = base_elf();
    // First PT_LOAD now extends beyond the file.
    put_u64(&mut elf, phdr_offset(0) + 32, 0x9999);
    put_u64(&mut elf, phdr_offset(0) + 40, 0x9999);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::SegmentOutOfBounds))
    );

    let mut elf = base_elf();
    // filesz > memsz.
    put_u64(&mut elf, phdr_offset(0) + 32, 0x200);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::FileSizeExceedsMemorySize))
    );

    let mut elf = base_elf();
    // Empty segment.
    put_u64(&mut elf, phdr_offset(0) + 40, 0);
    put_u64(&mut elf, phdr_offset(0) + 32, 0);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::EmptySegment))
    );

    let mut elf = base_elf();
    // Misaligned virtual address.
    put_u64(&mut elf, phdr_offset(0) + 16, 0x40_0001);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::SegmentMisaligned))
    );
}

#[test]
fn linux_plan_rejects_null_page_and_overflow() {
    let phdrs = [TestPhdr {
        p_type: 1,
        p_flags: 5,
        p_offset: 0x1000,
        p_vaddr: 0,
        p_filesz: 0x100,
        p_memsz: 0x100,
    }];
    let null_page = build_elf_with(2, 62, 0, &phdrs);
    assert_eq!(
        plan_linux_x86_64(&null_page, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::AddressOutOfRange))
    );

    let mut elf = base_elf();
    put_u64(&mut elf, phdr_offset(0) + 16, 0xFFFF_FFFF_FFFF_F000);
    put_u64(&mut elf, phdr_offset(0) + 40, 0x2000);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::SegmentOverflow))
    );
}

#[test]
fn linux_plan_rejects_overlap_and_entry_outside_exec() {
    let overlap = build_elf_with(
        2,
        62,
        0x40_0000,
        &[
            TestPhdr {
                p_type: 1,
                p_flags: 5,
                p_offset: 0x1000,
                p_vaddr: 0x40_0000,
                p_filesz: 0x100,
                p_memsz: 0x100,
            },
            TestPhdr {
                p_type: 1,
                p_flags: 6,
                p_offset: 0x2000,
                p_vaddr: 0x40_0000,
                p_filesz: 0x100,
                p_memsz: 0x100,
            },
        ],
    );
    assert_eq!(
        plan_linux_x86_64(&overlap, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::OverlappingSegments))
    );

    let mut elf = base_elf();
    put_u64(&mut elf, 24, 0x50_0000);
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::EntryOutOfRange))
    );
}

#[test]
fn linux_plan_rejects_no_load_segments_and_bad_phdr_table() {
    let no_load = build_elf_with(
        2,
        62,
        0x40_0000,
        &[TestPhdr {
            p_type: 4, // PT_NOTE, not PT_LOAD
            p_flags: 4,
            p_offset: 0x100,
            p_vaddr: 0x40_0000,
            p_filesz: 0,
            p_memsz: 0,
        }],
    );
    assert_eq!(
        plan_linux_x86_64(&no_load, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::NoLoadSegments))
    );

    let mut elf = base_elf();
    put_u64(&mut elf, 32, 0x5000); // e_phoff past EOF
    assert_eq!(
        plan_linux_x86_64(&elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::ProgramHeadersOutOfBounds))
    );
}

#[test]
fn linux_plan_rejects_stack_overlap_and_bad_stack_args() {
    let stack_elf = build_elf_with(
        2,
        62,
        0x7FFF_FFFF_E000,
        &[TestPhdr {
            p_type: 1,
            p_flags: 5,
            p_offset: 0x1000,
            p_vaddr: 0x7FFF_FFFF_E000,
            p_filesz: 0x100,
            p_memsz: 0x100,
        }],
    );
    assert_eq!(
        plan_linux_x86_64(&stack_elf, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::StackOverlapsImage))
    );

    let arg: &[u8] = b"x";
    let too_many = vec![arg; MAX_ARGS + 1];
    assert_eq!(
        plan_linux_x86_64(
            &base_elf(),
            &StackArgs {
                argv: &too_many,
                envp: &[]
            }
        ),
        Err(ForeignExecError::Elf(LoadError::TooManyArguments))
    );

    let nul_arg: [&[u8]; 1] = [b"a\0b"];
    assert_eq!(
        plan_linux_x86_64(
            &base_elf(),
            &StackArgs {
                argv: &nul_arg,
                envp: &[]
            }
        ),
        Err(ForeignExecError::Elf(LoadError::NulByteInString))
    );
}

#[test]
fn linux_classification_and_fail_closed_paths() {
    let elf = base_elf();
    let classification = classify_linux(&elf);
    assert_eq!(classification.format, BinaryFormat::Elf64);
    assert_eq!(classification.arch, Arch::X86_64);
    assert_eq!(classification.target, TargetOs::Linux);
    assert!(classification.compat_native_allowed);

    let pe = base_pe64();
    let pe_classification = classify_linux(&pe);
    assert_eq!(pe_classification.format, BinaryFormat::Pe);
    assert!(!pe_classification.compat_native_allowed);
    assert_eq!(
        classify_and_plan_linux(&pe, &empty_args()),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Linux,
            kind: UnsupportedKind::UnsupportedFormat,
        })
    );

    let aarch64 = build_elf_with(2, 183, 0x40_0000, &base_phdrs());
    assert_eq!(classify_linux(&aarch64).arch, Arch::Aarch64);
    assert_eq!(
        classify_and_plan_linux(&aarch64, &empty_args()),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Linux,
            kind: UnsupportedKind::UnsupportedArchitecture,
        })
    );
}

// ---------------------------------------------------------------------------
// Linux syscall translation/dispatch model tests
// ---------------------------------------------------------------------------

struct FixedHost {
    result: Result<u64, SyscallError>,
}

impl AlphexSyscallHost for FixedHost {
    fn dispatch(
        &mut self,
        _syscall: &Syscall,
        _memory: &mut dyn ForeignMemory,
    ) -> Result<u64, SyscallError> {
        self.result
    }
}

fn request(number: u64, args: [u64; 6]) -> LinuxSyscallRequest {
    LinuxSyscallRequest::new(number, args)
}

#[test]
fn syscall_read_translates_and_dispatches() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::with_stdin(42, b"hello world");
    let req = request(linux_nr::READ, [0, DATA, 5, 0, 0, 0]);
    let outcome = dispatch_linux(&req, &mut memory, &mut host).expect("read dispatch");
    assert_eq!(
        outcome.syscall,
        Syscall::Read {
            fd: 0,
            ptr: DATA,
            len: 5
        }
    );
    assert_eq!(outcome.result(), Ok(5));
    assert_eq!(outcome.raw_rax(), 5);
    assert_eq!(&memory.as_slice()[0x100..0x105], b"hello");
    assert_eq!(host.dispatch_count(), 1);
    assert_eq!(host.pid(), 42);
}

#[test]
fn syscall_write_stdout_and_stderr() {
    let mut memory = user_memory();
    assert!(memory.copy_out(DATA, b"abc"));
    let mut host = MockSyscallHost::new(7);

    let stdout_req = request(linux_nr::WRITE, [1, DATA, 3, 0, 0, 0]);
    let outcome = dispatch_linux(&stdout_req, &mut memory, &mut host).expect("write stdout");
    assert_eq!(
        outcome.syscall,
        Syscall::Write {
            fd: 1,
            ptr: DATA,
            len: 3
        }
    );
    assert_eq!(outcome.result(), Ok(3));
    assert_eq!(host.stdout(), b"abc");
    assert!(host.stderr().is_empty());

    assert!(memory.copy_out(DATA + 8, b"err"));
    let stderr_req = request(linux_nr::WRITE, [2, DATA + 8, 3, 0, 0, 0]);
    let outcome = dispatch_linux(&stderr_req, &mut memory, &mut host).expect("write stderr");
    assert_eq!(outcome.result(), Ok(3));
    assert_eq!(host.stderr(), b"err");
    assert_eq!(host.stdout(), b"abc");
}

#[test]
fn syscall_getpid_yield_and_exit() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::new(1234);

    let pid = dispatch_linux(&request(linux_nr::GETPID, [0; 6]), &mut memory, &mut host)
        .expect("getpid");
    assert_eq!(pid.syscall, Syscall::GetPid);
    assert_eq!(pid.result(), Ok(1234));
    assert_eq!(pid.syscall.number(), SyscallNumber::GetPid);

    let yielded = dispatch_linux(
        &request(linux_nr::SCHED_YIELD, [0; 6]),
        &mut memory,
        &mut host,
    )
    .expect("yield");
    assert_eq!(yielded.syscall, Syscall::Yield);
    assert_eq!(yielded.result(), Ok(0));
    assert_eq!(host.yields(), 1);

    let exited = dispatch_linux(&request(linux_nr::EXIT, [7, 0, 0, 0, 0, 0]), &mut memory, &mut host)
        .expect("exit");
    assert_eq!(exited.syscall, Syscall::Exit { code: 7 });
    assert_eq!(exited.result(), Ok(0));
    assert_eq!(host.exit_code(), Some(7));
    assert!(host.is_exited());
}

#[test]
fn syscall_exit_group_uses_low_32_bits() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::new(1);
    let request = request(
        linux_nr::EXIT_GROUP,
        [(-1i64) as u64, 0, 0, 0, 0, 0],
    );
    let outcome = dispatch_linux(&request, &mut memory, &mut host).expect("exit_group");
    assert_eq!(outcome.syscall, Syscall::Exit { code: -1 });
    assert_eq!(host.exit_code(), Some(-1));
}

#[test]
fn syscall_open_close_and_openat() {
    let mut memory = user_memory();
    assert!(memory.copy_out(DATA, b"file\0"));
    let mut host = MockSyscallHost::new(1);

    let open_req = request(linux_nr::OPEN, [DATA, 0, 0, 0, 0, 0]);
    let opened = dispatch_linux(&open_req, &mut memory, &mut host).expect("open");
    assert_eq!(opened.result(), Ok(3));
    assert!(matches!(
        opened.syscall,
        Syscall::Open { path_ptr, path_len: 4, .. } if path_ptr == DATA
    ));

    let close_req = request(linux_nr::CLOSE, [3, 0, 0, 0, 0, 0]);
    let closed = dispatch_linux(&close_req, &mut memory, &mut host).expect("close");
    assert_eq!(closed.syscall, Syscall::Close { fd: 3 });
    assert_eq!(closed.result(), Ok(0));

    let close_again = dispatch_linux(&close_req, &mut memory, &mut host).expect("close again");
    assert_eq!(close_again.result(), Err(SyscallError::BadDescriptor));
    assert_eq!(close_again.raw_rax(), -9);

    let openat_req = request(
        linux_nr::OPENAT,
        [LINUX_AT_FDCWD, DATA, 0, 0, 0, 0],
    );
    let opened_at = dispatch_linux(&openat_req, &mut memory, &mut host).expect("openat");
    assert_eq!(opened_at.result(), Ok(4));

    let openat_bad = request(linux_nr::OPENAT, [0, DATA, 0, 0, 0, 0]);
    let error = dispatch_linux(&openat_bad, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::InvalidArgument {
            syscall: "openat",
            reason: "openat requires AT_FDCWD",
        }
    );
    assert_eq!(error.linux_errno(), LINUX_EINVAL);
}

#[test]
fn syscall_open_rejects_bad_flags_and_faulting_path() {
    let mut memory = user_memory();
    assert!(memory.copy_out(DATA, b"file\0"));
    let mut host = MockSyscallHost::new(1);

    let bad_flags = request(
        linux_nr::OPEN,
        [
            DATA,
            linux_open_flags::O_RDONLY | linux_open_flags::O_EXCL,
            0,
            0,
            0,
            0,
        ],
    );
    let error = dispatch_linux(&bad_flags, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::InvalidArgument {
            syscall: "open",
            reason: "unsupported open flags",
        }
    );
    assert_eq!(error.linux_errno(), LINUX_EINVAL);

    let unmapped = request(linux_nr::OPEN, [0x2_0000, 0, 0, 0, 0, 0]);
    let error = dispatch_linux(&unmapped, &mut memory, &mut host).unwrap_err();
    assert!(matches!(error, DispatchError::Fault { syscall: "open", .. }));
    assert_eq!(error.linux_errno(), LINUX_EFAULT);
    assert_eq!(host.dispatch_count(), 0);
}

#[test]
fn syscall_clock_gettime_writes_timespec() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::new(1).with_clock(123, 456);
    let req = request(linux_nr::CLOCK_GETTIME, [LINUX_CLOCK_MONOTONIC, DATA, 0, 0, 0, 0]);
    let outcome = dispatch_linux(&req, &mut memory, &mut host).expect("clock_gettime");
    assert_eq!(
        outcome.syscall,
        Syscall::Clock {
            kind: ClockKind::Monotonic,
            out_ptr: DATA,
        }
    );
    assert_eq!(outcome.result(), Ok(0));
    let bytes = &memory.as_slice()[0x100..0x110];
    assert_eq!(u64::from_le_bytes(bytes[0..8].try_into().unwrap()), 123);
    assert_eq!(u64::from_le_bytes(bytes[8..16].try_into().unwrap()), 456);

    let bad_clock = request(linux_nr::CLOCK_GETTIME, [3, DATA, 0, 0, 0, 0]);
    let error = dispatch_linux(&bad_clock, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::InvalidArgument {
            syscall: "clock_gettime",
            reason: "unsupported clock id",
        }
    );
}

#[test]
fn syscall_unsupported_fail_closed_with_typed_reason() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::new(1);

    let execve = request(59, [DATA, 0, 0, 0, 0, 0]);
    let error = dispatch_linux(&execve, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::Unsupported {
            number: 59,
            name: "execve",
            reason: UnsupportedReason::ProcessControl,
        }
    );
    assert_eq!(error.kind_label(), "unsupported");
    assert_eq!(error.linux_errno(), LINUX_ENOSYS);
    assert_eq!(
        dispatch_linux_raw(&execve, &mut memory, &mut host),
        LINUX_ENOSYS
    );

    let socket = request(41, [0; 6]);
    let error = dispatch_linux(&socket, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::Unsupported {
            number: 41,
            name: "socket",
            reason: UnsupportedReason::Networking,
        }
    );

    let unknown = request(9999, [0; 6]);
    let error = dispatch_linux(&unknown, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::Unsupported {
            number: 9999,
            name: "unknown",
            reason: UnsupportedReason::UnknownSyscall,
        }
    );
    assert_eq!(host.dispatch_count(), 0, "unsupported calls never reach host");
}

#[test]
fn syscall_invalid_argument_and_memory_fault_mapping() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::new(1);

    let negative_fd = request(linux_nr::READ, [(-1i64) as u64, DATA, 1, 0, 0, 0]);
    let error = dispatch_linux(&negative_fd, &mut memory, &mut host).unwrap_err();
    assert!(matches!(
        error,
        DispatchError::InvalidArgument {
            syscall: "read",
            reason: "negative file descriptor",
        }
    ));
    assert_eq!(error.linux_errno(), LINUX_EINVAL);
    assert_eq!(dispatch_linux_raw(&negative_fd, &mut memory, &mut host), LINUX_EINVAL);

    let unmapped_buffer = request(linux_nr::READ, [0, 0x2_0000, 4, 0, 0, 0]);
    let error = dispatch_linux(&unmapped_buffer, &mut memory, &mut host).unwrap_err();
    assert_eq!(
        error,
        DispatchError::MemoryValidation {
            syscall: "read",
            error: SyscallError::Fault,
        }
    );
    assert_eq!(error.linux_errno(), LINUX_EFAULT);
    assert_eq!(
        dispatch_linux_raw(&unmapped_buffer, &mut memory, &mut host),
        LINUX_EFAULT
    );
    assert_eq!(host.dispatch_count(), 0);
}

#[test]
fn syscall_host_errno_mapping_and_unknown_errno_preserved() {
    let mut memory = user_memory();
    let mut host = FixedHost {
        result: Err(SyscallError::Unknown(-4095)),
    };
    let outcome = dispatch_linux(
        &request(linux_nr::GETPID, [0; 6]),
        &mut memory,
        &mut host,
    )
    .expect("host error is a response");
    assert_eq!(outcome.raw_rax(), -4095);
    assert_eq!(outcome.result(), Err(SyscallError::Unknown(-4095)));

    let mut host = FixedHost {
        result: Err(SyscallError::PermissionDenied),
    };
    let outcome = dispatch_linux(
        &request(linux_nr::GETPID, [0; 6]),
        &mut memory,
        &mut host,
    )
    .expect("host error is a response");
    assert_eq!(outcome.raw_rax(), -1);
    assert_eq!(outcome.result(), Err(SyscallError::PermissionDenied));
}

#[test]
fn syscall_response_overflow_fails_closed() {
    let mut memory = user_memory();
    let mut host = FixedHost {
        result: Ok(u64::MAX),
    };
    let error = dispatch_linux(
        &request(linux_nr::GETPID, [0; 6]),
        &mut memory,
        &mut host,
    )
    .unwrap_err();
    assert_eq!(
        error,
        DispatchError::Response(AbiError::ValueOutOfRange(u64::MAX))
    );
    assert_eq!(error.kind_label(), "response");
    assert_eq!(error.linux_errno(), LINUX_EOVERFLOW);
}

#[test]
fn syscall_mmap_reaches_host_and_not_implemented_maps_to_enosys() {
    let mut memory = user_memory();
    let mut host = MockSyscallHost::new(1);
    let prot = linux_prot::PROT_READ | linux_prot::PROT_WRITE;
    let flags = linux_map_flags::MAP_PRIVATE | linux_map_flags::MAP_ANONYMOUS;
    let req = request(linux_nr::MMAP, [0, 0x1000, prot, flags, 0, 0]);
    let outcome = dispatch_linux(&req, &mut memory, &mut host).expect("mmap dispatch");
    assert!(matches!(outcome.syscall, Syscall::Mmap { len: 0x1000, .. }));
    assert_eq!(outcome.result(), Err(SyscallError::NotImplemented));
    assert_eq!(outcome.raw_rax(), LINUX_ENOSYS);
    assert_eq!(host.dispatch_count(), 1);
}

#[test]
fn syscall_in_memory_user_space_checks() {
    assert!(InMemoryUserSpace::new(0, 4096).is_none());
    assert!(InMemoryUserSpace::new(USER_ADDRESS_LIMIT, 1).is_none());
    assert!(InMemoryUserSpace::new(USER_ADDRESS_LIMIT - 8, 16).is_none());
    assert!(InMemoryUserSpace::new(0x1000, usize::MAX).is_none());

    let mut memory = InMemoryUserSpace::new(0x1000, 0x200).expect("valid region");
    assert_eq!(memory.base(), 0x1000);
    assert_eq!(memory.mapped_len(), 0x200);
    assert!(memory.is_accessible(0x1000, 0x200, Access::Read));
    assert!(memory.is_accessible(0x1000, 0x200, Access::Write));
    assert!(!memory.is_accessible(0x1000, 1, Access::Execute));
    assert!(!memory.is_accessible(0x11FF, 2, Access::Read));
    assert_eq!(memory.copy_in(0x1000, 4), Some(vec![0, 0, 0, 0]));
    assert_eq!(memory.copy_in(0x11FF, 2), None);
    assert!(memory.copy_out(0x1004, &[1, 2, 3]));
    assert_eq!(memory.copy_in(0x1004, 3), Some(vec![1, 2, 3]));
    assert!(!memory.copy_out(0x11FF, &[1, 2]));
    assert!(memory.copy_out(0x11FF, &[]));

    let mut reader_buffer = [0u8; 3];
    use alphex_linux_abi::UserMemoryReader;
    assert!(memory.read_bytes(0x1004, &mut reader_buffer));
    assert_eq!(reader_buffer, [1, 2, 3]);
    assert!(!memory.read_bytes(0x11FF, &mut reader_buffer));
}

// ---------------------------------------------------------------------------
// Windows PE64 classification/parsing/fail-closed tests
// ---------------------------------------------------------------------------

#[test]
fn windows_parse_valid_pe64_and_classify() {
    let bytes = base_pe64();
    let image = parse_pe64(&bytes).expect("valid PE64");
    assert_eq!(image.machine, 0x8664);
    assert_eq!(image.arch, Arch::X86_64);
    assert_eq!(image.image_base, 0x1_4000_0000);
    assert_eq!(image.entry_rva, 0x1000);
    assert_eq!(image.section_alignment, 0x1000);
    assert_eq!(image.file_alignment, 0x200);
    assert_eq!(image.size_of_image, 0x2000);
    assert_eq!(image.sections.len(), 1);
    assert_eq!(&image.sections[0].name[0..5], b".text");
    assert!(image.sections[0].executable());
    assert!(!image.sections[0].writable());

    let classification = classify_windows(&bytes, NativeArch::X86_64);
    assert_eq!(classification.format, BinaryFormat::Pe);
    assert_eq!(classification.arch, Arch::X86_64);
    assert_eq!(classification.target, TargetOs::Windows);
    assert!(!classification.compat_allowed);
}

#[test]
fn windows_plan_always_fails_closed() {
    let bytes = base_pe64();
    assert_eq!(
        plan_windows_pe64(&bytes),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Windows,
            kind: UnsupportedKind::WindowsNativeAbi,
        })
    );

    let mut arm = base_pe64();
    put_u16(&mut arm, 0x84, 0xAA64);
    let image = parse_pe64(&arm).expect("valid AArch64 PE64");
    assert_eq!(image.arch, Arch::Aarch64);
    assert_eq!(
        plan_windows_pe64(&arm),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Windows,
            kind: UnsupportedKind::UnsupportedArchitecture,
        })
    );
}

#[test]
fn windows_rejects_pe32_and_malformed_dos_pe_headers() {
    let mut pe32 = base_pe64();
    put_u16(&mut pe32, 0x98, 0x010B);
    assert_eq!(
        parse_pe64(&pe32),
        Err(PeError::UnsupportedOptionalMagic(0x010B))
    );

    assert_eq!(parse_pe64(&[0u8; 0x20]), Err(PeError::TooSmall));

    let mut bad_dos = base_pe64();
    bad_dos[0] = b'X';
    assert_eq!(parse_pe64(&bad_dos), Err(PeError::BadDosMagic));

    let mut bad_lfanew = base_pe64();
    put_u32(&mut bad_lfanew, 0x3C, 0x1000);
    assert_eq!(parse_pe64(&bad_lfanew), Err(PeError::BadLfanew));

    let mut bad_sig = base_pe64();
    bad_sig[0x80] = b'X';
    assert_eq!(parse_pe64(&bad_sig), Err(PeError::BadPeSignature));

    let mut truncated_coff = vec![0u8; 0x50];
    truncated_coff[0..2].copy_from_slice(b"MZ");
    put_u32(&mut truncated_coff, 0x3C, 0x40);
    truncated_coff[0x40..0x44].copy_from_slice(b"PE\0\0");
    assert_eq!(
        parse_pe64(&truncated_coff),
        Err(PeError::TruncatedCoffHeader)
    );
}

#[test]
fn windows_rejects_optional_header_and_alignment_errors() {
    let mut bad_size = base_pe64();
    put_u16(&mut bad_size, 0x94, 2);
    assert_eq!(parse_pe64(&bad_size), Err(PeError::BadOptionalHeaderSize));

    let mut tiny_size = base_pe64();
    put_u16(&mut tiny_size, 0x94, 0);
    assert_eq!(parse_pe64(&tiny_size), Err(PeError::BadOptionalHeaderSize));

    let mut truncated = base_pe64();
    truncated.truncate(0x120);
    assert_eq!(parse_pe64(&truncated), Err(PeError::TruncatedOptionalHeader));

    let mut bad_align = base_pe64();
    put_u32(&mut bad_align, 0x98 + 32, 0);
    assert_eq!(parse_pe64(&bad_align), Err(PeError::InvalidAlignment));

    let mut non_power_align = base_pe64();
    put_u32(&mut non_power_align, 0x98 + 36, 0x300);
    assert_eq!(
        parse_pe64(&non_power_align),
        Err(PeError::InvalidAlignment)
    );

    let mut zero_image = base_pe64();
    put_u32(&mut zero_image, 0x98 + 56, 0);
    assert_eq!(parse_pe64(&zero_image), Err(PeError::InvalidImageSize));

    let mut bad_entry = base_pe64();
    put_u32(&mut bad_entry, 0x98 + 16, 0x2000);
    assert_eq!(parse_pe64(&bad_entry), Err(PeError::EntryOutOfRange));
}

#[test]
fn windows_rejects_section_table_and_section_bounds_errors() {
    let mut too_many = base_pe64();
    put_u16(&mut too_many, 0x86, 97);
    assert_eq!(parse_pe64(&too_many), Err(PeError::TooManySections));

    let mut table_oob = base_pe64();
    put_u16(&mut table_oob, 0x86, 50);
    assert_eq!(
        parse_pe64(&table_oob),
        Err(PeError::SectionTableOutOfBounds)
    );

    let sec = 0x98 + 0xF0;
    let mut raw_oob = base_pe64();
    put_u32(&mut raw_oob, sec + 20, 0x3F0);
    put_u32(&mut raw_oob, sec + 16, 0x100);
    assert_eq!(parse_pe64(&raw_oob), Err(PeError::SectionOutOfBounds));

    let mut virtual_oob = base_pe64();
    put_u32(&mut virtual_oob, sec + 12, 0x1F00);
    put_u32(&mut virtual_oob, sec + 8, 0x200);
    assert_eq!(
        parse_pe64(&virtual_oob),
        Err(PeError::SectionOutOfBounds)
    );
}

// ---------------------------------------------------------------------------
// macOS Mach-O classification/parsing/fail-closed tests
// ---------------------------------------------------------------------------

#[test]
fn macos_parse_valid_thin64_and_classify() {
    let bytes = thin_macho64(macos::CPU_TYPE_X86_64);
    let image = parse_macho64(&bytes).expect("valid thin Mach-O");
    assert!(!image.universal);
    assert_eq!(image.arch, Arch::X86_64);
    assert_eq!(image.cputype, macos::CPU_TYPE_X86_64);
    assert_eq!(image.file_type, 2);
    assert_eq!(image.ncmds, 0);
    assert_eq!(image.entry_off, None);
    assert!(image.fat_arches.is_empty());

    let classification = classify_macos(&bytes, NativeArch::X86_64);
    assert_eq!(classification.format, BinaryFormat::MachO);
    assert_eq!(classification.arch, Arch::Unknown);
    assert_eq!(classification.target, TargetOs::MacOs);
    assert!(!classification.compat_allowed);
}

#[test]
fn macos_parse_lc_main_and_big_endian_and_arm64() {
    let lc_main = thin_macho64_lc_main(32);
    let image = parse_macho64(&lc_main).expect("LC_MAIN image");
    assert_eq!(image.entry_off, Some(32));
    assert_eq!(image.ncmds, 1);
    assert_eq!(image.sizeofcmds, 24);

    let mut big_endian = vec![0u8; 32];
    big_endian[0..4].copy_from_slice(&[0xFE, 0xED, 0xFA, 0xCF]);
    put_u32_be(&mut big_endian, 4, macos::CPU_TYPE_X86_64);
    put_u32_be(&mut big_endian, 12, 2);
    let image = parse_macho64(&big_endian).expect("big-endian thin Mach-O");
    assert_eq!(image.arch, Arch::X86_64);

    let arm = thin_macho64(macos::CPU_TYPE_ARM64);
    let image = parse_macho64(&arm).expect("arm64 Mach-O");
    assert_eq!(image.arch, Arch::Aarch64);
}

#[test]
fn macos_plan_always_fails_closed() {
    let x86 = thin_macho64(macos::CPU_TYPE_X86_64);
    assert_eq!(
        plan_macos_macho(&x86),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::MacOs,
            kind: UnsupportedKind::MacOsNativeAbi,
        })
    );

    let arm = thin_macho64(macos::CPU_TYPE_ARM64);
    assert_eq!(
        plan_macos_macho(&arm),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::MacOs,
            kind: UnsupportedKind::UnsupportedArchitecture,
        })
    );

    let lc_main = thin_macho64_lc_main(32);
    assert!(matches!(
        plan_macos_macho(&lc_main),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::MacOs,
            kind: UnsupportedKind::MacOsNativeAbi,
        })
    ));
}

#[test]
fn macos_rejects_bad_magic_bits_and_truncation() {
    assert_eq!(parse_macho64(&[0u8; 2]), Err(MachOError::TooSmall));
    assert_eq!(
        parse_macho64(&[0x7F, b'E', b'L', b'F', 0, 0, 0, 0]),
        Err(MachOError::UnsupportedMagic([0x7F, b'E', b'L', b'F']))
    );
    assert_eq!(
        parse_macho64(&[0xCE, 0xFA, 0xED, 0xFE, 0, 0, 0, 0]),
        Err(MachOError::UnsupportedBits)
    );
    assert_eq!(
        parse_macho64(&[0xCF, 0xFA, 0xED, 0xFE, 0, 0, 0, 0]),
        Err(MachOError::TruncatedHeader)
    );
}

#[test]
fn macos_rejects_bad_load_commands() {
    let mut oob = thin_macho64(macos::CPU_TYPE_X86_64);
    put_u32(&mut oob, 16, 1);
    put_u32(&mut oob, 20, 24);
    assert_eq!(
        parse_macho64(&oob),
        Err(MachOError::LoadCommandsOutOfBounds)
    );

    let mut too_many = thin_macho64(macos::CPU_TYPE_X86_64);
    put_u32(&mut too_many, 16, macos::MAX_LOAD_COMMANDS + 1);
    assert_eq!(
        parse_macho64(&too_many),
        Err(MachOError::TooManyLoadCommands)
    );

    let mut bad_size = vec![0u8; 40];
    bad_size[0..4].copy_from_slice(&[0xCF, 0xFA, 0xED, 0xFE]);
    put_u32(&mut bad_size, 4, macos::CPU_TYPE_X86_64);
    put_u32(&mut bad_size, 16, 1);
    put_u32(&mut bad_size, 20, 8);
    put_u32(&mut bad_size, 32, macos::LC_MAIN);
    put_u32(&mut bad_size, 36, 4);
    assert_eq!(parse_macho64(&bad_size), Err(MachOError::BadLoadCommand));

    let mut crossing = bad_size.clone();
    put_u32(&mut crossing, 36, 24);
    assert_eq!(parse_macho64(&crossing), Err(MachOError::BadLoadCommand));

    let mut mismatch = thin_macho64(macos::CPU_TYPE_X86_64);
    mismatch.resize(36, 0);
    put_u32(&mut mismatch, 20, 4);
    assert_eq!(
        parse_macho64(&mismatch),
        Err(MachOError::LoadCommandsSizeMismatch)
    );

    let entry_oob = thin_macho64_lc_main(0x1000);
    assert_eq!(
        parse_macho64(&entry_oob),
        Err(MachOError::EntryOutOfRange)
    );
}

#[test]
fn macos_parses_fat_universal_and_rejects_bad_fat() {
    let mut fat = vec![0u8; 0x200];
    fat[0..4].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
    put_u32_be(&mut fat, 4, 1);
    put_u32_be(&mut fat, 8, macos::CPU_TYPE_X86_64);
    put_u32_be(&mut fat, 12, 3);
    put_u32_be(&mut fat, 16, 0x100);
    put_u32_be(&mut fat, 20, 0x100);
    put_u32_be(&mut fat, 24, 0x0C);
    let image = parse_macho64(&fat).expect("valid fat Mach-O");
    assert!(image.universal);
    assert_eq!(image.arch, Arch::Unknown);
    assert_eq!(image.fat_arches.len(), 1);
    assert_eq!(image.fat_arches[0].arch, Arch::X86_64);
    assert_eq!(image.fat_arches[0].offset, 0x100);
    assert_eq!(image.fat_arches[0].size, 0x100);
    assert_eq!(
        plan_macos_macho(&fat),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::MacOs,
            kind: UnsupportedKind::MacOsNativeAbi,
        })
    );

    let mut fat64 = vec![0u8; 0x200];
    fat64[0..4].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBF]);
    put_u32_be(&mut fat64, 4, 1);
    put_u32_be(&mut fat64, 8, macos::CPU_TYPE_ARM64);
    put_u32_be(&mut fat64, 12, 1);
    put_u64_be(&mut fat64, 16, 0x100);
    put_u64_be(&mut fat64, 24, 0x100);
    put_u32_be(&mut fat64, 32, 0x0C);
    let image64 = parse_macho64(&fat64).expect("valid fat64 Mach-O");
    assert!(image64.universal);
    assert_eq!(image64.fat_arches.len(), 1);
    assert_eq!(image64.fat_arches[0].arch, Arch::Aarch64);
    assert_eq!(image64.fat_arches[0].offset, 0x100);
    assert_eq!(image64.fat_arches[0].size, 0x100);

    let mut too_many = fat.clone();
    put_u32_be(&mut too_many, 4, 33);
    assert_eq!(
        parse_macho64(&too_many),
        Err(MachOError::TooManyFatArchs)
    );

    let mut table_oob = fat.clone();
    put_u32_be(&mut table_oob, 4, 32);
    assert_eq!(
        parse_macho64(&table_oob),
        Err(MachOError::FatTableOutOfBounds)
    );

    let mut slice_oob = fat.clone();
    put_u32_be(&mut slice_oob, 16, 0x1F0);
    assert_eq!(
        parse_macho64(&slice_oob),
        Err(MachOError::FatSliceOutOfBounds)
    );
}

// ---------------------------------------------------------------------------
// Android classification/planning tests
// ---------------------------------------------------------------------------

#[test]
fn android_static_elf64_plan_and_classification() {
    let elf = base_elf();
    let info = parse_android_elf64(&elf).expect("static Android ELF64");
    assert_eq!(info.elf_type, 2);
    assert_eq!(info.machine, 62);
    assert_eq!(info.entry, 0x40_0000);
    assert_eq!(info.phnum, 2);
    assert!(info.static_image);

    let plan = plan_android(&elf, &empty_args()).expect("Android Linux-ABI-subset plan");
    assert_eq!(plan.info.entry, 0x40_0000);
    assert_eq!(plan.linux.entry(), 0x40_0000);
    assert_eq!(plan.linux.segments().len(), 2);

    let classification = classify_android(&elf, NativeArch::X86_64);
    assert_eq!(classification.format, AndroidFormat::Elf64);
    assert_eq!(classification.arch, Arch::X86_64);
    assert_eq!(classification.target, TargetOs::Android);
}

#[test]
fn android_rejects_dynamic_and_pie_images() {
    let mut with_interp = base_phdrs().to_vec();
    with_interp.push(TestPhdr {
        p_type: 3,
        p_flags: 4,
        p_offset: 0x100,
        p_vaddr: 0x40_0200,
        p_filesz: 0,
        p_memsz: 0,
    });
    let interp = build_elf_with(2, 62, 0x40_0000, &with_interp);
    assert_eq!(
        parse_android_elf64(&interp),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::AndroidDynamicLinking,
        })
    );

    let mut with_dynamic = base_phdrs().to_vec();
    with_dynamic.push(TestPhdr {
        p_type: linux::PT_DYNAMIC,
        p_flags: 6,
        p_offset: 0x2500,
        p_vaddr: 0x40_2000,
        p_filesz: 0x10,
        p_memsz: 0x10,
    });
    let dynamic = build_elf_with(2, 62, 0x40_0000, &with_dynamic);
    assert_eq!(
        parse_android_elf64(&dynamic),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::AndroidDynamicLinking,
        })
    );

    let pie = build_elf_with(3, 62, 0x40_0000, &base_phdrs());
    assert_eq!(
        parse_android_elf64(&pie),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::AndroidDynamicLinking,
        })
    );
}

#[test]
fn android_rejects_apk_bad_arch_and_other_formats() {
    let apk = apk_fixture();
    let classification = classify_android(&apk, NativeArch::X86_64);
    assert_eq!(classification.format, AndroidFormat::Apk);
    assert_eq!(classification.arch, Arch::Unknown);
    assert_eq!(classification.target, TargetOs::Android);
    assert!(!classification.compat_allowed);
    assert_eq!(
        parse_android_elf64(&apk),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::AndroidApk,
        })
    );
    assert_eq!(
        plan_android(&apk, &empty_args()),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::AndroidApk,
        })
    );

    let arm = build_elf_with(2, 183, 0x40_0000, &base_phdrs());
    assert_eq!(
        parse_android_elf64(&arm),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::UnsupportedArchitecture,
        })
    );

    assert_eq!(
        parse_android_elf64(b"not a binary"),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::UnsupportedFormat,
        })
    );

    let mut elf32 = base_elf();
    elf32[4] = 1;
    assert_eq!(
        parse_android_elf64(&elf32),
        Err(ForeignExecError::Unsupported {
            target: TargetOs::Android,
            kind: UnsupportedKind::UnsupportedFormat,
        })
    );
}

#[test]
fn android_plan_reuses_linux_wx_and_range_checks() {
    let wx = build_elf_with(
        2,
        62,
        0x40_0000,
        &[TestPhdr {
            p_type: 1,
            p_flags: 7,
            p_offset: 0x1000,
            p_vaddr: 0x40_0000,
            p_filesz: 0x100,
            p_memsz: 0x100,
        }],
    );
    assert_eq!(
        plan_android(&wx, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::WxSegment))
    );

    let mut out_of_bounds = base_elf();
    put_u64(&mut out_of_bounds, phdr_offset(0) + 32, 0x9999);
    put_u64(&mut out_of_bounds, phdr_offset(0) + 40, 0x9999);
    assert_eq!(
        plan_android(&out_of_bounds, &empty_args()),
        Err(ForeignExecError::Elf(LoadError::SegmentOutOfBounds))
    );
}

// ---------------------------------------------------------------------------
// Top-level classification and labels
// ---------------------------------------------------------------------------

#[test]
fn top_level_classification_uses_compat_detection() {
    let elf = base_elf();
    let classification = classify_foreign(&elf, NativeArch::X86_64);
    assert_eq!(classification.target, TargetOs::Linux);
    assert_eq!(classification.format, BinaryFormat::Elf64);
    assert_eq!(classification.arch, Arch::X86_64);
    assert_eq!(classification.compat_runtime, RuntimeRequirement::Native);
    assert!(classification.compat_allowed);

    let arm = build_elf_with(2, 183, 0x40_0000, &base_phdrs());
    let classification = classify_foreign(&arm, NativeArch::X86_64);
    assert_eq!(classification.target, TargetOs::Linux);
    assert_eq!(classification.arch, Arch::Aarch64);
    assert_eq!(classification.compat_runtime, RuntimeRequirement::LinuxAbi);
    assert!(!classification.compat_allowed);

    let pe = base_pe64();
    let classification = classify_foreign(&pe, NativeArch::X86_64);
    assert_eq!(classification.target, TargetOs::Windows);
    assert_eq!(classification.format, BinaryFormat::Pe);
    assert_eq!(classification.compat_runtime, RuntimeRequirement::Wine);
    assert!(!classification.compat_allowed);

    let macho = thin_macho64(macos::CPU_TYPE_X86_64);
    let classification = classify_foreign(&macho, NativeArch::X86_64);
    assert_eq!(classification.target, TargetOs::MacOs);
    assert_eq!(classification.format, BinaryFormat::MachO);
    assert!(!classification.compat_allowed);

    let apk = apk_fixture();
    let classification = classify_foreign(&apk, NativeArch::X86_64);
    assert_eq!(classification.target, TargetOs::Android);
    assert_eq!(classification.format, BinaryFormat::Apk);
    assert!(!classification.compat_allowed);

    let unknown = classify_foreign(b"plain text", NativeArch::X86_64);
    assert_eq!(unknown.target, TargetOs::Unknown);
    assert_eq!(unknown.format, BinaryFormat::Unknown);
    assert!(!unknown.compat_allowed);
}

#[test]
fn labels_and_error_display_are_stable() {
    assert_eq!(TargetOs::Linux.to_string(), "linux");
    assert_eq!(TargetOs::Android.to_string(), "android");
    assert_eq!(TargetOs::Windows.to_string(), "windows");
    assert_eq!(TargetOs::MacOs.to_string(), "macos");
    assert_eq!(TargetOs::Unknown.to_string(), "unknown");
    assert_eq!(Arch::X86_64.to_string(), "x86_64");
    assert_eq!(Arch::Aarch64.to_string(), "aarch64");
    assert_eq!(AndroidFormat::Elf64.to_string(), "elf64");
    assert_eq!(
        unsupported_reason_label(UnsupportedReason::Networking),
        "networking"
    );
    assert!(UnsupportedKind::WindowsNativeAbi
        .description()
        .contains("fail closed"));
    assert!(ForeignExecError::DynamicLinkingUnsupported
        .to_string()
        .contains("dynamic"));
}

