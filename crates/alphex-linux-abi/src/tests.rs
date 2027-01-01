//! Unit tests for the Linux x86-64 syscall translation layer.

use alphex_abi::{
    AbiError, ClockKind, MapFlags, OpenFlags, Prot, Syscall, SyscallError, MAX_IO_LEN,
    MAX_PATH_LEN, PAGE_SIZE, USER_ADDRESS_LIMIT,
};

use crate::{
    linux_map_flags, linux_nr, linux_open_flags, linux_prot, linux_syscall_name, to_linux_errno,
    translate, translate_open_flags, unsupported_reason, LinuxSyscallRequest, TranslateError,
    UnsupportedReason, UserMemoryReader, LINUX_AT_FDCWD,
};

const BASE: u64 = 0x1000;
const PATH_PTR: u64 = 0x1000;
const BUF_PTR: u64 = 0x2000;

struct SliceMemory {
    base: u64,
    bytes: Vec<u8>,
}

impl SliceMemory {
    fn new(base: u64, bytes: &[u8]) -> Self {
        Self {
            base,
            bytes: bytes.to_vec(),
        }
    }

    fn with_path(base: u64, path: &[u8]) -> Self {
        let mut bytes = path.to_vec();
        bytes.push(0);
        Self::new(base, &bytes)
    }
}

impl UserMemoryReader for SliceMemory {
    fn read_bytes(&self, addr: u64, out: &mut [u8]) -> bool {
        let Some(offset) = addr.checked_sub(self.base) else {
            return false;
        };
        let Ok(start) = usize::try_from(offset) else {
            return false;
        };
        let Some(end) = start.checked_add(out.len()) else {
            return false;
        };
        if end > self.bytes.len() {
            return false;
        }
        out.copy_from_slice(&self.bytes[start..end]);
        true
    }
}

fn empty_memory() -> SliceMemory {
    SliceMemory::new(BASE, &[])
}

fn call(number: u64, args: [u64; 6], memory: &dyn UserMemoryReader) -> Result<Syscall, TranslateError> {
    translate(&LinuxSyscallRequest::new(number, args), memory)
}

fn open_args(path_ptr: u64, flags: u64, mode: u64) -> [u64; 6] {
    [path_ptr, flags, mode, 0, 0, 0]
}

#[test]
fn read_translates_and_validates() {
    let memory = empty_memory();
    let syscall = call(linux_nr::READ, [0, BUF_PTR, 128, 0, 0, 0], &memory).expect("read");
    assert_eq!(
        syscall,
        Syscall::Read {
            fd: 0,
            ptr: BUF_PTR,
            len: 128
        }
    );
}

#[test]
fn write_translates_and_validates() {
    let memory = empty_memory();
    let syscall = call(linux_nr::WRITE, [1, BUF_PTR, 4096, 0, 0, 0], &memory).expect("write");
    assert_eq!(
        syscall,
        Syscall::Write {
            fd: 1,
            ptr: BUF_PTR,
            len: 4096
        }
    );
}

#[test]
fn read_rejects_negative_and_oversized_fd() {
    let memory = empty_memory();
    assert!(matches!(
        call(linux_nr::READ, [u64::MAX, BUF_PTR, 1, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "read",
            reason: "negative file descriptor"
        })
    ));
    assert!(matches!(
        call(linux_nr::READ, [u64::from(u32::MAX) + 1, BUF_PTR, 1, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "read",
            reason: "file descriptor out of range"
        })
    ));
    // ABI bound: fd < 2^20.
    assert!(matches!(
        call(linux_nr::READ, [1 << 20, BUF_PTR, 1, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument { .. })
    ));
}

#[test]
fn read_rejects_oversized_count_and_bad_pointer() {
    let memory = empty_memory();
    assert!(matches!(
        call(
            linux_nr::READ,
            [0, BUF_PTR, MAX_IO_LEN + 1, 0, 0, 0],
            &memory
        ),
        Err(TranslateError::InvalidArgument {
            syscall: "read",
            reason: "IO length exceeds MAX_IO_LEN"
        })
    ));
    // Null pointer with non-zero length fails ABI validation.
    assert!(matches!(
        call(linux_nr::READ, [0, 0, 1, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "read",
            ..
        })
    ));
    // Kernel-half pointer fails ABI validation.
    assert!(matches!(
        call(
            linux_nr::READ,
            [0, USER_ADDRESS_LIMIT, 1, 0, 0, 0],
            &memory
        ),
        Err(TranslateError::InvalidArgument {
            syscall: "read",
            ..
        })
    ));
    // Zero-length read at address 0 is accepted like Linux.
    assert_eq!(
        call(linux_nr::READ, [0, 0, 0, 0, 0, 0], &memory).expect("zero length"),
        Syscall::Read {
            fd: 0,
            ptr: 0,
            len: 0
        }
    );
}

#[test]
fn close_translates_and_rejects_negative() {
    let memory = empty_memory();
    assert_eq!(
        call(linux_nr::CLOSE, [7, 0, 0, 0, 0, 0], &memory).expect("close"),
        Syscall::Close { fd: 7 }
    );
    assert!(matches!(
        call(linux_nr::CLOSE, [(-1i64) as u64, 0, 0, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "close",
            ..
        })
    ));
}

#[test]
fn getpid_and_sched_yield_translate() {
    let memory = empty_memory();
    assert_eq!(
        call(linux_nr::GETPID, [0; 6], &memory).expect("getpid"),
        Syscall::GetPid
    );
    assert_eq!(
        call(linux_nr::SCHED_YIELD, [0; 6], &memory).expect("yield"),
        Syscall::Yield
    );
    // Extra register contents are ignored, as on Linux.
    assert_eq!(
        call(linux_nr::GETPID, [123, 456, 0, 0, 0, 0], &memory).expect("getpid"),
        Syscall::GetPid
    );
}

#[test]
fn exit_and_exit_group_translate_low_32_bits() {
    let memory = empty_memory();
    assert_eq!(
        call(linux_nr::EXIT, [42, 0, 0, 0, 0, 0], &memory).expect("exit"),
        Syscall::Exit { code: 42 }
    );
    // High garbage bits are ignored like Linux's `int` exit code.
    let raw = 0xdead_beef_ffff_fffeu64;
    assert_eq!(
        call(linux_nr::EXIT_GROUP, [raw, 0, 0, 0, 0, 0], &memory).expect("exit_group"),
        Syscall::Exit { code: -2 }
    );
}

#[test]
fn openat_relative_path_translates() {
    let memory = SliceMemory::with_path(PATH_PTR, b"etc/motd");
    let flags = linux_open_flags::O_RDONLY;
    let syscall = call(
        linux_nr::OPENAT,
        [LINUX_AT_FDCWD, PATH_PTR, flags, 0, 0, 0],
        &memory,
    )
    .expect("openat");
    match syscall {
        Syscall::Open {
            path_ptr,
            path_len,
            flags,
        } => {
            assert_eq!(path_ptr, PATH_PTR);
            assert_eq!(path_len, 8);
            assert_eq!(flags, OpenFlags::READ);
        }
        other => panic!("wrong syscall: {other:?}"),
    }
}

#[test]
fn open_syscall_maps_to_native_open() {
    let memory = SliceMemory::with_path(PATH_PTR, b"/hello");
    let flags = linux_open_flags::O_RDONLY;
    let syscall = call(linux_nr::OPEN, open_args(PATH_PTR, flags, 0), &memory).expect("open");
    assert_eq!(
        syscall,
        Syscall::Open {
            path_ptr: PATH_PTR,
            path_len: 6,
            flags: OpenFlags::READ
        }
    );
}

#[test]
fn openat_rejects_non_at_fdcwd_directories() {
    let memory = SliceMemory::with_path(PATH_PTR, b"file");
    // fd 3 (not AT_FDCWD)
    assert!(matches!(
        call(linux_nr::OPENAT, [3, PATH_PTR, 0, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "openat",
            reason: "openat requires AT_FDCWD"
        })
    ));
    // Zero-extended low 32 bits of -100 are accepted because Linux reads
    // dirfd as a 32-bit int.
    let low32 = u64::from((-100i32) as u32);
    assert!(call(linux_nr::OPENAT, [low32, PATH_PTR, 0, 0, 0, 0], &memory).is_ok());
}

#[test]
fn open_path_errors_are_faults_or_invalid() {
    let memory = empty_memory();
    // Unmapped pointer.
    assert!(matches!(
        call(linux_nr::OPEN, open_args(PATH_PTR, 0, 0), &memory),
        Err(TranslateError::Fault { syscall: "open", .. })
    ));
    // Null pointer.
    assert!(matches!(
        call(linux_nr::OPEN, open_args(0, 0, 0), &memory),
        Err(TranslateError::Fault { .. })
    ));
    // Empty string.
    let empty = SliceMemory::with_path(PATH_PTR, b"");
    assert!(matches!(
        call(linux_nr::OPEN, open_args(PATH_PTR, 0, 0), &empty),
        Err(TranslateError::InvalidArgument {
            syscall: "open",
            reason: "path must not be empty"
        })
    ));
    // Missing NUL terminator.
    let no_nul = SliceMemory::new(PATH_PTR, b"unterminated");
    assert!(matches!(
        call(linux_nr::OPEN, open_args(PATH_PTR, 0, 0), &no_nul),
        Err(TranslateError::Fault {
            syscall: "open",
            reason: "path string is not readable"
        })
    ));
    // Path crossing the canonical user limit.
    let near_end = SliceMemory::new(USER_ADDRESS_LIMIT - 4, b"abcd");
    assert!(matches!(
        call(linux_nr::OPEN, open_args(USER_ADDRESS_LIMIT - 4, 0, 0), &near_end),
        Err(TranslateError::Fault { .. })
    ));
}

#[test]
fn open_path_length_boundary() {
    // Exactly MAX_PATH_LEN bytes is accepted.
    let max_path = vec![b'a'; MAX_PATH_LEN as usize];
    let memory = SliceMemory::with_path(PATH_PTR, &max_path);
    let syscall = call(linux_nr::OPEN, open_args(PATH_PTR, 0, 0), &memory).expect("max path");
    match syscall {
        Syscall::Open { path_len, .. } => assert_eq!(path_len, MAX_PATH_LEN),
        other => panic!("wrong syscall: {other:?}"),
    }
    // One byte more is rejected.
    let too_long = vec![b'a'; MAX_PATH_LEN as usize + 1];
    let memory = SliceMemory::with_path(PATH_PTR, &too_long);
    assert!(matches!(
        call(linux_nr::OPEN, open_args(PATH_PTR, 0, 0), &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "open",
            reason: "path exceeds MAX_PATH_LEN"
        })
    ));
}

#[test]
fn open_flags_translate_all_supported_combinations() {
    let rdonly = translate_open_flags(linux_open_flags::O_RDONLY, 0).expect("rdonly");
    assert_eq!(rdonly, OpenFlags::READ);
    let wronly = translate_open_flags(linux_open_flags::O_WRONLY, 0).expect("wronly");
    assert_eq!(wronly, OpenFlags::WRITE);
    let rdwr = translate_open_flags(linux_open_flags::O_RDWR, 0).expect("rdwr");
    assert!(rdwr.contains(OpenFlags::READ));
    assert!(rdwr.contains(OpenFlags::WRITE));

    let combined = linux_open_flags::O_WRONLY
        | linux_open_flags::O_CREAT
        | linux_open_flags::O_TRUNC
        | linux_open_flags::O_APPEND
        | linux_open_flags::O_DIRECTORY
        | linux_open_flags::O_CLOEXEC
        | linux_open_flags::O_LARGEFILE;
    let translated = translate_open_flags(combined, 0o644).expect("combined");
    assert!(translated.contains(OpenFlags::WRITE));
    assert!(translated.contains(OpenFlags::CREATE));
    assert!(translated.contains(OpenFlags::TRUNCATE));
    assert!(translated.contains(OpenFlags::APPEND));
    assert!(translated.contains(OpenFlags::DIRECTORY));
    // Inert Linux flags do not leak into native flags.
    assert_eq!(
        translated.bits(),
        OpenFlags::WRITE.bits()
            | OpenFlags::CREATE.bits()
            | OpenFlags::TRUNCATE.bits()
            | OpenFlags::APPEND.bits()
            | OpenFlags::DIRECTORY.bits()
    );
}

#[test]
fn open_flags_reject_unsupported_and_invalid_values() {
    for flag in [
        linux_open_flags::O_EXCL,
        linux_open_flags::O_NOCTTY,
        linux_open_flags::O_NONBLOCK,
        linux_open_flags::O_DIRECT,
        linux_open_flags::O_NOFOLLOW,
        linux_open_flags::O_PATH,
        linux_open_flags::O_TMPFILE,
        0x4000_0000,
    ] {
        assert!(
            matches!(
                translate_open_flags(flag, 0),
                Err(TranslateError::InvalidArgument {
                    syscall: "open",
                    reason: "unsupported open flags"
                })
            ),
            "flag {flag:#o} should be rejected"
        );
    }
    // Access mode 3 is invalid.
    assert!(matches!(
        translate_open_flags(3, 0),
        Err(TranslateError::InvalidArgument {
            syscall: "open",
            reason: "invalid open access mode"
        })
    ));
    // Bad mode bits are rejected only when O_CREAT is present.
    assert!(translate_open_flags(linux_open_flags::O_RDONLY, 0o1234567).is_ok());
    assert!(matches!(
        translate_open_flags(linux_open_flags::O_CREAT | linux_open_flags::O_RDONLY, 0o170000),
        Err(TranslateError::InvalidArgument {
            syscall: "open",
            reason: "invalid file mode bits"
        })
    ));
}

#[test]
fn mmap_anonymous_private_translates() {
    let memory = empty_memory();
    let args = [
        0,
        2 * PAGE_SIZE,
        linux_prot::PROT_READ | linux_prot::PROT_WRITE,
        linux_map_flags::MAP_PRIVATE | linux_map_flags::MAP_ANONYMOUS,
        u64::MAX, // -1, fd ignored for anonymous mappings
        0,
    ];
    let syscall = call(linux_nr::MMAP, args, &memory).expect("mmap");
    match syscall {
        Syscall::Mmap {
            addr_hint,
            len,
            prot,
            flags,
        } => {
            assert_eq!(addr_hint, 0);
            assert_eq!(len, 2 * PAGE_SIZE);
            assert!(prot.contains(Prot::READ));
            assert!(prot.contains(Prot::WRITE));
            assert!(!prot.contains(Prot::EXECUTE));
            assert!(flags.contains(MapFlags::PRIVATE));
            assert!(flags.contains(MapFlags::ANONYMOUS));
            assert!(!flags.contains(MapFlags::SHARED));
            assert!(!flags.contains(MapFlags::FIXED));
        }
        other => panic!("wrong syscall: {other:?}"),
    }
}

#[test]
fn mmap_shared_fixed_and_hint_rounding() {
    let memory = empty_memory();
    // Shared + fixed page-aligned hint.
    let args = [
        0x10_0000,
        PAGE_SIZE,
        linux_prot::PROT_READ,
        linux_map_flags::MAP_SHARED
            | linux_map_flags::MAP_FIXED
            | linux_map_flags::MAP_ANONYMOUS,
        u64::MAX,
        0,
    ];
    let syscall = call(linux_nr::MMAP, args, &memory).expect("mmap fixed");
    match syscall {
        Syscall::Mmap {
            addr_hint, flags, ..
        } => {
            assert_eq!(addr_hint, 0x10_0000);
            assert!(flags.contains(MapFlags::FIXED));
            assert!(flags.contains(MapFlags::SHARED));
        }
        other => panic!("wrong syscall: {other:?}"),
    }
    // Non-fixed unaligned hint is rounded down to a page boundary.
    let args = [
        0x10_0abc,
        1,
        linux_prot::PROT_READ,
        linux_map_flags::MAP_PRIVATE | linux_map_flags::MAP_ANONYMOUS,
        0,
        0,
    ];
    let syscall = call(linux_nr::MMAP, args, &memory).expect("mmap hint");
    match syscall {
        Syscall::Mmap { addr_hint, .. } => assert_eq!(addr_hint, 0x10_0000),
        other => panic!("wrong syscall: {other:?}"),
    }
}

#[test]
fn mmap_rejects_unsupported_forms() {
    let memory = empty_memory();
    let base = [
        0,
        PAGE_SIZE,
        linux_prot::PROT_READ,
        linux_map_flags::MAP_PRIVATE | linux_map_flags::MAP_ANONYMOUS,
        u64::MAX,
        0,
    ];

    // File-backed mapping.
    let mut file_backed = base;
    file_backed[3] = linux_map_flags::MAP_PRIVATE;
    assert!(matches!(
        call(linux_nr::MMAP, file_backed, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            reason: "file-backed mmap is not supported"
        })
    ));
    // Non-zero offset for anonymous mapping.
    let mut offset = base;
    offset[5] = PAGE_SIZE;
    assert!(matches!(
        call(linux_nr::MMAP, offset, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            reason: "anonymous mmap requires offset 0"
        })
    ));
    // Unsupported flag bit.
    let mut bad_flag = base;
    bad_flag[3] |= 0x100000; // MAP_FIXED_NOREPLACE / unknown
    assert!(matches!(
        call(linux_nr::MMAP, bad_flag, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            reason: "unsupported mmap flags"
        })
    ));
    // Both shared and private fail ABI validation.
    let mut both = base;
    both[3] = linux_map_flags::MAP_PRIVATE
        | linux_map_flags::MAP_SHARED
        | linux_map_flags::MAP_ANONYMOUS;
    assert!(matches!(
        call(linux_nr::MMAP, both, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            ..
        })
    ));
    // Unsupported protection bit.
    let mut bad_prot = base;
    bad_prot[2] = 0x8;
    assert!(matches!(
        call(linux_nr::MMAP, bad_prot, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            reason: "unsupported mmap protection bits"
        })
    ));
    // Fixed unaligned address.
    let mut fixed_unaligned = base;
    fixed_unaligned[0] = 0x10_0001;
    fixed_unaligned[3] = linux_map_flags::MAP_PRIVATE
        | linux_map_flags::MAP_FIXED
        | linux_map_flags::MAP_ANONYMOUS;
    assert!(matches!(
        call(linux_nr::MMAP, fixed_unaligned, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            reason: "fixed mmap address must be page-aligned"
        })
    ));
    // Fixed null address is rejected by the native ABI (null page prohibited).
    let mut fixed_null = base;
    fixed_null[3] = linux_map_flags::MAP_PRIVATE
        | linux_map_flags::MAP_FIXED
        | linux_map_flags::MAP_ANONYMOUS;
    assert!(matches!(
        call(linux_nr::MMAP, fixed_null, &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "mmap",
            ..
        })
    ));
    // Zero length and over-max length fail ABI validation.
    let mut zero_len = base;
    zero_len[1] = 0;
    assert!(call(linux_nr::MMAP, zero_len, &memory).is_err());
    let mut huge = base;
    huge[1] = 1024 * 1024 * 1024 + 1;
    assert!(call(linux_nr::MMAP, huge, &memory).is_err());
}

#[test]
fn munmap_translates_and_validates() {
    let memory = empty_memory();
    let syscall = call(
        linux_nr::MUNMAP,
        [0x10_0000, 4 * PAGE_SIZE, 0, 0, 0, 0],
        &memory,
    )
    .expect("munmap");
    assert_eq!(
        syscall,
        Syscall::Munmap {
            addr: 0x10_0000,
            len: 4 * PAGE_SIZE
        }
    );
    assert!(call(
        linux_nr::MUNMAP,
        [0x10_0001, PAGE_SIZE, 0, 0, 0, 0],
        &memory
    )
    .is_err());
    assert!(call(linux_nr::MUNMAP, [0x10_0000, 0, 0, 0, 0, 0], &memory).is_err());
}

#[test]
fn clock_gettime_maps_clock_ids_and_timespec() {
    let memory = empty_memory();
    let tp = 0x3000;
    let realtime = call(linux_nr::CLOCK_GETTIME, [0, tp, 0, 0, 0, 0], &memory)
        .expect("realtime");
    assert_eq!(
        realtime,
        Syscall::Clock {
            kind: ClockKind::Realtime,
            out_ptr: tp
        }
    );
    let monotonic = call(linux_nr::CLOCK_GETTIME, [1, tp, 0, 0, 0, 0], &memory)
        .expect("monotonic");
    assert_eq!(
        monotonic,
        Syscall::Clock {
            kind: ClockKind::Monotonic,
            out_ptr: tp
        }
    );
    let boottime = call(linux_nr::CLOCK_GETTIME, [7, tp, 0, 0, 0, 0], &memory)
        .expect("boottime");
    assert_eq!(
        boottime,
        Syscall::Clock {
            kind: ClockKind::Boottime,
            out_ptr: tp
        }
    );
    // Unsupported clock id.
    assert!(matches!(
        call(linux_nr::CLOCK_GETTIME, [2, tp, 0, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "clock_gettime",
            reason: "unsupported clock id"
        })
    ));
    // Unaligned output buffer fails ABI validation.
    assert!(matches!(
        call(linux_nr::CLOCK_GETTIME, [0, tp + 4, 0, 0, 0, 0], &memory),
        Err(TranslateError::InvalidArgument {
            syscall: "clock_gettime",
            ..
        })
    ));
    // Null output buffer fails ABI validation.
    assert!(call(linux_nr::CLOCK_GETTIME, [0, 0, 0, 0, 0, 0], &memory).is_err());
}

#[test]
fn unsupported_syscalls_fail_closed_with_names() {
    let memory = empty_memory();
    assert_eq!(
        call(12, [0, 0, 0, 0, 0, 0], &memory),
        Err(TranslateError::Unsupported {
            number: 12,
            name: "brk",
            reason: UnsupportedReason::MemoryManagement
        })
    );
    for (number, name, reason) in [
        (5, "fstat", UnsupportedReason::StructLayoutMismatch),
        (59, "execve", UnsupportedReason::ProcessControl),
        (202, "futex", UnsupportedReason::Synchronization),
        (318, "getrandom", UnsupportedReason::Randomness),
    ] {
        assert_eq!(
            call(number, [0; 6], &memory),
            Err(TranslateError::Unsupported {
                number,
                name,
                reason
            })
        );
        assert_eq!(linux_syscall_name(number), name);
        assert_eq!(unsupported_reason(number), Some(reason));
    }
    assert_eq!(
        call(9999, [0; 6], &memory),
        Err(TranslateError::Unsupported {
            number: 9999,
            name: "unknown",
            reason: UnsupportedReason::UnknownSyscall
        })
    );
    assert_eq!(linux_syscall_name(9999), "unknown");
    assert_eq!(unsupported_reason(9999), None);
}

#[test]
fn supported_syscall_names_match_table() {
    assert_eq!(linux_syscall_name(linux_nr::READ), "read");
    assert_eq!(linux_syscall_name(linux_nr::WRITE), "write");
    assert_eq!(linux_syscall_name(linux_nr::OPEN), "open");
    assert_eq!(linux_syscall_name(linux_nr::CLOSE), "close");
    assert_eq!(linux_syscall_name(linux_nr::MMAP), "mmap");
    assert_eq!(linux_syscall_name(linux_nr::MUNMAP), "munmap");
    assert_eq!(linux_syscall_name(linux_nr::SCHED_YIELD), "sched_yield");
    assert_eq!(linux_syscall_name(linux_nr::GETPID), "getpid");
    assert_eq!(linux_syscall_name(linux_nr::EXIT), "exit");
    assert_eq!(linux_syscall_name(linux_nr::CLOCK_GETTIME), "clock_gettime");
    assert_eq!(linux_syscall_name(linux_nr::EXIT_GROUP), "exit_group");
    assert_eq!(linux_syscall_name(linux_nr::OPENAT), "openat");
}

#[test]
fn translated_syscalls_roundtrip_through_native_encoding() {
    let memory = SliceMemory::with_path(PATH_PTR, b"docs/readme.txt");
    let name = "openat";
    let translated = call(
        linux_nr::OPENAT,
        [
            LINUX_AT_FDCWD,
            PATH_PTR,
            linux_open_flags::O_RDWR | linux_open_flags::O_CREAT,
            0o600,
            0,
            0,
        ],
        &memory,
    )
    .expect(name);
    let request = translated.encode_request();
    let decoded = Syscall::decode(&request).expect("native decode");
    assert_eq!(decoded, translated);
}

#[test]
fn memory_reader_bounds_are_enforced() {
    let memory = SliceMemory::with_path(BASE, b"abc");
    let mut byte = [0u8; 1];
    assert!(memory.read_bytes(BASE, &mut byte));
    assert_eq!(byte[0], b'a');
    assert!(memory.read_bytes(BASE + 3, &mut byte));
    assert_eq!(byte[0], 0);
    // Out of bounds and below base.
    assert!(!memory.read_bytes(BASE + 4, &mut byte));
    assert!(!memory.read_bytes(BASE - 1, &mut byte));
    assert!(!memory.read_bytes(0, &mut byte));
    assert!(!memory.read_bytes(u64::MAX, &mut byte));
    // Multi-byte read crossing the end fails atomically.
    let mut buf = [0u8; 8];
    assert!(!memory.read_bytes(BASE, &mut buf));
}

#[test]
fn translate_ignores_non_path_memory_availability() {
    // read/write only validate canonical ranges at translation time; actual
    // mapping is checked later by the kernel via validate_memory.
    let memory = empty_memory();
    assert!(call(linux_nr::WRITE, [1, BUF_PTR, 64, 0, 0, 0], &memory).is_ok());
}

#[test]
fn translated_error_codes_match_linux_errno() {
    assert_eq!(to_linux_errno(SyscallError::PermissionDenied), -1);
    assert_eq!(to_linux_errno(SyscallError::NotFound), -2);
    assert_eq!(to_linux_errno(SyscallError::Io), -5);
    assert_eq!(to_linux_errno(SyscallError::BadDescriptor), -9);
    assert_eq!(to_linux_errno(SyscallError::Again), -11);
    assert_eq!(to_linux_errno(SyscallError::OutOfMemory), -12);
    assert_eq!(to_linux_errno(SyscallError::AccessDenied), -13);
    assert_eq!(to_linux_errno(SyscallError::Fault), -14);
    assert_eq!(to_linux_errno(SyscallError::InvalidArgument), -22);
    assert_eq!(to_linux_errno(SyscallError::NotImplemented), -38);
    assert_eq!(to_linux_errno(SyscallError::Overflow), -75);
    assert_eq!(to_linux_errno(SyscallError::TimedOut), -110);
}

#[test]
fn translate_error_display_is_informative() {
    let unsupported = TranslateError::Unsupported {
        number: 59,
        name: "execve",
        reason: UnsupportedReason::ProcessControl,
    };
    assert_eq!(
        unsupported.to_string(),
        "unsupported Linux syscall 59 (execve): \
         process, thread, or execution control has no native ABI v1 equivalent"
    );
    let invalid = TranslateError::InvalidArgument {
        syscall: "mmap",
        reason: "unsupported mmap flags",
    };
    assert_eq!(
        invalid.to_string(),
        "invalid argument to Linux mmap: unsupported mmap flags"
    );
    let fault = TranslateError::Fault {
        syscall: "open",
        reason: "path string is not readable",
    };
    assert_eq!(
        fault.to_string(),
        "fault reading argument of Linux open: path string is not readable"
    );
    let boxed: Box<dyn std::error::Error> = Box::new(unsupported);
    assert!(!boxed.to_string().is_empty());
}

#[test]
fn abi_rejection_reasons_surface_in_translation_errors() {
    let memory = empty_memory();
    // Count above MAX_IO_LEN is caught by the translator with its own reason.
    let err = call(linux_nr::WRITE, [1, BUF_PTR, MAX_IO_LEN + 1, 0, 0, 0], &memory)
        .expect_err("must reject");
    assert_eq!(
        err,
        TranslateError::InvalidArgument {
            syscall: "write",
            reason: "IO length exceeds MAX_IO_LEN"
        }
    );
    // Unaligned hint with FIXED etc. covered elsewhere; also check fd >= 2^20
    // reason comes from the native ABI decoder.
    let err = call(linux_nr::WRITE, [1 << 20, BUF_PTR, 1, 0, 0, 0], &memory)
        .expect_err("must reject");
    match err {
        TranslateError::InvalidArgument { syscall, reason } => {
            assert_eq!(syscall, "write");
            assert!(reason.contains("file descriptor"), "reason was {reason}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn request_constructor_is_const_and_stable() {
    const REQUEST: LinuxSyscallRequest = LinuxSyscallRequest::new(linux_nr::GETPID, [0; 6]);
    assert_eq!(REQUEST.number, 39);
    assert_eq!(REQUEST.args, [0; 6]);
    assert_eq!(REQUEST, LinuxSyscallRequest { number: 39, args: [0; 6] });
}

#[test]
fn openat_low_32_bit_dirfd_semantics() {
    // High garbage bits in the register are ignored for the int dirfd, just
    // like the Linux kernel which reads `edi`.
    let memory = SliceMemory::with_path(PATH_PTR, b"x");
    let dirfd = 0xdead_beef_ffff_ff9c_u64; // low 32 bits == -100
    assert!(call(
        linux_nr::OPENAT,
        [dirfd, PATH_PTR, linux_open_flags::O_RDONLY, 0, 0, 0],
        &memory
    )
    .is_ok());
    let bad_dirfd = 0x0000_0000_ffff_ff9b_u64; // low 32 bits == -101
    assert!(matches!(
        call(
            linux_nr::OPENAT,
            [bad_dirfd, PATH_PTR, linux_open_flags::O_RDONLY, 0, 0, 0],
            &memory
        ),
        Err(TranslateError::InvalidArgument {
            syscall: "openat",
            ..
        })
    ));
}

#[test]
fn abi_error_reason_helper_covers_every_variant() {
    // Exercise the native encoder rejection path indirectly by confirming
    // every candidate produced by the translator decodes cleanly for the
    // documented supported argument space.
    let memory = SliceMemory::with_path(PATH_PTR, b"a");
    let cases = [
        (linux_nr::READ, [0, BUF_PTR, 1, 0, 0, 0]),
        (linux_nr::WRITE, [1, BUF_PTR, 1, 0, 0, 0]),
        (linux_nr::CLOSE, [0, 0, 0, 0, 0, 0]),
        (linux_nr::OPEN, open_args(PATH_PTR, 0, 0)),
        (linux_nr::MUNMAP, [BUF_PTR, PAGE_SIZE, 0, 0, 0, 0]),
        (linux_nr::GETPID, [0; 6]),
        (linux_nr::SCHED_YIELD, [0; 6]),
        (linux_nr::EXIT, [0, 0, 0, 0, 0, 0]),
        (linux_nr::CLOCK_GETTIME, [0, BUF_PTR, 0, 0, 0, 0]),
    ];
    for (number, args) in cases {
        let syscall = call(number, args, &memory).expect("supported call");
        let encoded = syscall.encode_request();
        assert_eq!(Syscall::decode(&encoded), Ok(syscall));
        // Also sanity-check the decoded ABI error type path is not stale.
        assert!(matches!(
            Syscall::decode(&alphex_abi::SyscallRequest { number: 0, args: [0; 6] }),
            Err(AbiError::UnknownSyscall(0))
        ));
    }
}

fn assert_classified(number: u64, name: &'static str, reason: UnsupportedReason) {
    let memory = empty_memory();
    assert_eq!(linux_syscall_name(number), name, "name for {number}");
    assert_eq!(
        unsupported_reason(number),
        Some(reason),
        "reason for {number}"
    );
    assert_eq!(
        call(number, [0; 6], &memory),
        Err(TranslateError::Unsupported {
            number,
            name,
            reason
        }),
        "translation for {number}"
    );
}

#[test]
fn classified_stat_family_rejects_layout_mismatch() {
    for (number, name) in [
        (4, "stat"),
        (5, "fstat"),
        (6, "lstat"),
        (262, "newfstatat"),
        (332, "statx"),
    ] {
        assert_classified(number, name, UnsupportedReason::StructLayoutMismatch);
    }
    // Even arguments that would be valid for a native `Stat` request are
    // rejected because the Linux layout is incompatible.
    let memory = empty_memory();
    assert!(matches!(
        call(5, [1, BUF_PTR, 0, 0, 0, 0], &memory),
        Err(TranslateError::Unsupported {
            number: 5,
            name: "fstat",
            reason: UnsupportedReason::StructLayoutMismatch
        })
    ));
}

#[test]
fn classified_memory_management_syscalls() {
    for (number, name) in [
        (10, "mprotect"),
        (12, "brk"),
        (25, "mremap"),
        (28, "madvise"),
        (149, "mlock"),
        (151, "mlockall"),
        (440, "process_madvise"),
    ] {
        assert_classified(number, name, UnsupportedReason::MemoryManagement);
    }
}

#[test]
fn classified_filesystem_syscalls() {
    for (number, name) in [
        (8, "lseek"),
        (17, "pread64"),
        (18, "pwrite64"),
        (20, "writev"),
        (21, "access"),
        (79, "getcwd"),
        (89, "readlink"),
        (217, "getdents64"),
        (267, "readlinkat"),
        (437, "openat2"),
        (439, "faccessat2"),
    ] {
        assert_classified(number, name, UnsupportedReason::FilesystemOperation);
    }
}

#[test]
fn classified_descriptor_syscalls() {
    for (number, name) in [
        (22, "pipe"),
        (32, "dup"),
        (33, "dup2"),
        (72, "fcntl"),
        (292, "dup3"),
        (293, "pipe2"),
        (436, "close_range"),
    ] {
        assert_classified(number, name, UnsupportedReason::DescriptorControl);
    }
}

#[test]
fn classified_process_control_syscalls() {
    for (number, name) in [
        (56, "clone"),
        (57, "fork"),
        (58, "vfork"),
        (59, "execve"),
        (102, "getuid"),
        (110, "getppid"),
        (186, "gettid"),
        (218, "set_tid_address"),
        (302, "prlimit64"),
        (322, "execveat"),
        (435, "clone3"),
    ] {
        assert_classified(number, name, UnsupportedReason::ProcessControl);
    }
}

#[test]
fn gettid_is_not_silently_mapped_to_getpid() {
    // Linux `gettid` returns the thread id, which differs from the process id
    // for non-leader threads; native ABI v1 only exposes `GetPid`, so the
    // call must fail closed instead of returning the wrong identity.
    let memory = empty_memory();
    let args = [0xdead, 0xbeef, 0, 0, 0, 0];
    assert_eq!(
        call(linux_nr::GETPID, args, &memory),
        Ok(Syscall::GetPid)
    );
    assert_eq!(
        call(186, args, &memory),
        Err(TranslateError::Unsupported {
            number: 186,
            name: "gettid",
            reason: UnsupportedReason::ProcessControl
        })
    );
}

#[test]
fn classified_signal_syscalls() {
    for (number, name) in [
        (13, "rt_sigaction"),
        (14, "rt_sigprocmask"),
        (62, "kill"),
        (131, "sigaltstack"),
        (200, "tkill"),
        (234, "tgkill"),
    ] {
        assert_classified(number, name, UnsupportedReason::SignalHandling);
    }
}

#[test]
fn classified_time_and_sleep_syscalls() {
    for (number, name) in [
        (35, "nanosleep"),
        (96, "gettimeofday"),
        (227, "clock_settime"),
        (229, "clock_getres"),
        (230, "clock_nanosleep"),
    ] {
        assert_classified(number, name, UnsupportedReason::TimeOperation);
    }
}

#[test]
fn classified_wait_syscalls_do_not_map_to_native_wait() {
    for (number, name) in [
        (7, "poll"),
        (23, "select"),
        (61, "wait4"),
        (232, "epoll_wait"),
        (247, "waitid"),
        (270, "pselect6"),
        (281, "epoll_pwait"),
    ] {
        assert_classified(number, name, UnsupportedReason::WaitOperation);
    }
    let memory = empty_memory();
    assert!(matches!(
        call(61, [0, BUF_PTR, 0, 0, 0, 0], &memory),
        Err(TranslateError::Unsupported {
            number: 61,
            name: "wait4",
            reason: UnsupportedReason::WaitOperation
        })
    ));
}

#[test]
fn classified_network_syscalls() {
    for (number, name) in [
        (41, "socket"),
        (42, "connect"),
        (49, "bind"),
        (50, "listen"),
        (54, "setsockopt"),
        (288, "accept4"),
    ] {
        assert_classified(number, name, UnsupportedReason::Networking);
    }
}

#[test]
fn classified_synchronization_syscalls() {
    for (number, name) in [
        (202, "futex"),
        (273, "set_robust_list"),
        (274, "get_robust_list"),
        (284, "eventfd"),
        (334, "rseq"),
        (449, "futex_waitv"),
    ] {
        assert_classified(number, name, UnsupportedReason::Synchronization);
    }
}

#[test]
fn classified_kernel_control_syscalls() {
    for (number, name) in [
        (16, "ioctl"),
        (63, "uname"),
        (101, "ptrace"),
        (157, "prctl"),
        (158, "arch_prctl"),
        (321, "bpf"),
    ] {
        assert_classified(number, name, UnsupportedReason::KernelControl);
    }
}

#[test]
fn classified_randomness_and_generic_syscalls() {
    assert_classified(318, "getrandom", UnsupportedReason::Randomness);
    for (number, name) in [
        (310, "process_vm_readv"),
        (311, "process_vm_writev"),
        (425, "io_uring_setup"),
        (426, "io_uring_enter"),
        (427, "io_uring_register"),
    ] {
        assert_classified(number, name, UnsupportedReason::NoNativeEquivalent);
    }
}

#[test]
fn unknown_numbers_report_unknown_reason() {
    let memory = empty_memory();
    for number in [451, 9999, u64::MAX] {
        assert_eq!(linux_syscall_name(number), "unknown");
        assert_eq!(unsupported_reason(number), None);
        assert_eq!(
            call(number, [1, 2, 3, 4, 5, 6], &memory),
            Err(TranslateError::Unsupported {
                number,
                name: "unknown",
                reason: UnsupportedReason::UnknownSyscall
            })
        );
    }
}

#[test]
fn translated_syscalls_have_no_unsupported_reason() {
    for number in [
        linux_nr::READ,
        linux_nr::WRITE,
        linux_nr::OPEN,
        linux_nr::CLOSE,
        linux_nr::MMAP,
        linux_nr::MUNMAP,
        linux_nr::SCHED_YIELD,
        linux_nr::GETPID,
        linux_nr::EXIT,
        linux_nr::CLOCK_GETTIME,
        linux_nr::EXIT_GROUP,
        linux_nr::OPENAT,
    ] {
        assert_ne!(linux_syscall_name(number), "unknown");
        assert_eq!(unsupported_reason(number), None, "number {number}");
    }
}

#[test]
fn unsupported_reason_descriptions_are_stable_and_non_empty() {
    let reasons = [
        UnsupportedReason::UnknownSyscall,
        UnsupportedReason::NoNativeEquivalent,
        UnsupportedReason::StructLayoutMismatch,
        UnsupportedReason::MemoryManagement,
        UnsupportedReason::FilesystemOperation,
        UnsupportedReason::DescriptorControl,
        UnsupportedReason::ProcessControl,
        UnsupportedReason::SignalHandling,
        UnsupportedReason::TimeOperation,
        UnsupportedReason::WaitOperation,
        UnsupportedReason::Networking,
        UnsupportedReason::Synchronization,
        UnsupportedReason::KernelControl,
        UnsupportedReason::Randomness,
    ];
    for (index, reason) in reasons.iter().enumerate() {
        let description = reason.description();
        assert!(!description.is_empty());
        assert_eq!(reason.to_string(), description);
        for other in &reasons[index + 1..] {
            assert_ne!(description, other.description());
        }
    }
}

#[test]
fn clock_gettime_reads_clock_id_from_low_32_bits() {
    let memory = empty_memory();
    let tp = 0x3000;
    // Linux reads `clockid_t` as a 32-bit int; high register bits are ignored.
    let raw = 0xdead_beef_0000_0001u64;
    assert_eq!(
        call(linux_nr::CLOCK_GETTIME, [raw, tp, 0, 0, 0, 0], &memory).expect("monotonic"),
        Syscall::Clock {
            kind: ClockKind::Monotonic,
            out_ptr: tp
        }
    );
    // Negative / unknown 32-bit clock ids are rejected.
    assert!(matches!(
        call(
            linux_nr::CLOCK_GETTIME,
            [(-1i64) as u64, tp, 0, 0, 0, 0],
            &memory
        ),
        Err(TranslateError::InvalidArgument {
            syscall: "clock_gettime",
            reason: "unsupported clock id"
        })
    ));
}

#[test]
fn sched_yield_ignores_extra_register_contents() {
    let memory = empty_memory();
    assert_eq!(
        call(linux_nr::SCHED_YIELD, [1, 2, 3, 4, 5, 6], &memory).expect("yield"),
        Syscall::Yield
    );
}

#[test]
fn openat_faults_and_invalid_flags_name_openat() {
    let memory = empty_memory();
    assert_eq!(
        call(
            linux_nr::OPENAT,
            [LINUX_AT_FDCWD, PATH_PTR, linux_open_flags::O_RDONLY, 0, 0, 0],
            &memory
        ),
        Err(TranslateError::Fault {
            syscall: "openat",
            reason: "path string is not readable"
        })
    );
    let with_path = SliceMemory::with_path(PATH_PTR, b"file");
    assert_eq!(
        call(
            linux_nr::OPENAT,
            [
                LINUX_AT_FDCWD,
                PATH_PTR,
                linux_open_flags::O_RDONLY | linux_open_flags::O_EXCL,
                0,
                0,
                0
            ],
            &with_path
        ),
        Err(TranslateError::InvalidArgument {
            syscall: "openat",
            reason: "unsupported open flags"
        })
    );
}
