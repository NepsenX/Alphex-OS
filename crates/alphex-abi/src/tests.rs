//! Unit tests for the native syscall ABI definition and validation layer.

use std::collections::HashMap;

use crate::{
    encode_result, nr, require_non_null_user_pointer, validate_user_buffer, validate_user_pointer,
    validate_user_range, AbiError, Access, ClockKind, ClockKind as Clock, MapFlags, OpenFlags,
    Prot, Rights, Syscall, SyscallError, SyscallNumber, SyscallRequest, SyscallResponse,
    UserMemory, ABI_VERSION, CLOCK_BUFFER_LEN, MAX_CAPABILITY_EXCLUSIVE, MAX_CHANNEL_EXCLUSIVE,
    MAX_FD_EXCLUSIVE, MAX_HANDLE_EXCLUSIVE, MAX_IPC_LEN, MAX_IO_LEN, MAX_LOG_LEN, MAX_MMAP_LEN,
    MAX_PATH_LEN, MAX_TASK_EXCLUSIVE, PAGE_SIZE, STAT_BUFFER_LEN, SYSCALL_ARG_COUNT,
    SYSCALL_REQUEST_LEN, SYSCALL_RESPONSE_LEN, USER_ADDRESS_LIMIT, USER_MIN_ADDR,
};

const ARG0: u64 = 0x1000;
const ARG1: u64 = 0x2000;
const ARG2: u64 = 0x3000;

fn req(number: u64, args: [u64; 6]) -> SyscallRequest {
    SyscallRequest { number, args }
}

fn decode(number: u64, args: [u64; 6]) -> Result<Syscall, AbiError> {
    Syscall::decode(&req(number, args))
}

struct Map {
    ranges: Vec<(u64, u64, Access)>,
}

impl Map {
    fn new() -> Self {
        Self { ranges: Vec::new() }
    }

    fn allow(mut self, base: u64, len: u64, access: Access) -> Self {
        self.ranges.push((base, len, access));
        self
    }
}

impl UserMemory for Map {
    fn is_accessible(&self, addr: u64, len: u64, access: Access) -> bool {
        let end = match addr.checked_add(len) {
            Some(end) => end,
            None => return false,
        };
        self.ranges.iter().any(|&(base, rlen, racc)| {
            let rend = base.saturating_add(rlen);
            racc == access && addr >= base && end <= rend
        })
    }
}

/// Map where read and write permissions differ by half.
struct SplitMap;

impl UserMemory for SplitMap {
    fn is_accessible(&self, addr: u64, len: u64, access: Access) -> bool {
        let end = match addr.checked_add(len) {
            Some(end) => end,
            None => return false,
        };
        match access {
            Access::Read => addr >= 0x1000 && end <= 0x2000,
            Access::Write => addr >= 0x4000 && end <= 0x5000,
            Access::Execute => false,
        }
    }
}

#[test]
fn abi_version_is_one() {
    assert_eq!(ABI_VERSION, 1);
    assert_eq!(SYSCALL_ARG_COUNT, 6);
}

#[test]
fn syscall_numbers_are_unique_and_stable() {
    let all = [
        SyscallNumber::Read,
        SyscallNumber::Write,
        SyscallNumber::Open,
        SyscallNumber::Close,
        SyscallNumber::Stat,
        SyscallNumber::GetPid,
        SyscallNumber::Exit,
        SyscallNumber::Yield,
        SyscallNumber::Wait,
        SyscallNumber::IpcSend,
        SyscallNumber::IpcRecv,
        SyscallNumber::CapGrant,
        SyscallNumber::CapRevoke,
        SyscallNumber::CapQuery,
        SyscallNumber::Mmap,
        SyscallNumber::Munmap,
        SyscallNumber::Clock,
        SyscallNumber::DebugLog,
    ];
    let mut seen = HashMap::new();
    for (index, syscall) in all.iter().enumerate() {
        let number = syscall.number();
        assert_eq!(number, (index + 1) as u64);
        assert_eq!(SyscallNumber::from_number(number), Ok(*syscall));
        assert!(
            seen.insert(number, *syscall).is_none(),
            "duplicate number"
        );
    }
    assert_eq!(SyscallNumber::from_number(0), Err(0));
    assert_eq!(SyscallNumber::from_number(19), Err(19));
}

#[test]
fn syscall_names_match_numbers() {
    assert_eq!(SyscallNumber::Read.name(), "read");
    assert_eq!(SyscallNumber::Write.name(), "write");
    assert_eq!(SyscallNumber::Open.name(), "open");
    assert_eq!(SyscallNumber::Close.name(), "close");
    assert_eq!(SyscallNumber::Stat.name(), "stat");
    assert_eq!(SyscallNumber::GetPid.name(), "getpid");
    assert_eq!(SyscallNumber::Exit.name(), "exit");
    assert_eq!(SyscallNumber::Yield.name(), "yield");
    assert_eq!(SyscallNumber::Wait.name(), "wait");
    assert_eq!(SyscallNumber::IpcSend.name(), "ipc_send");
    assert_eq!(SyscallNumber::IpcRecv.name(), "ipc_recv");
    assert_eq!(SyscallNumber::CapGrant.name(), "cap_grant");
    assert_eq!(SyscallNumber::CapRevoke.name(), "cap_revoke");
    assert_eq!(SyscallNumber::CapQuery.name(), "cap_query");
    assert_eq!(SyscallNumber::Mmap.name(), "mmap");
    assert_eq!(SyscallNumber::Munmap.name(), "munmap");
    assert_eq!(SyscallNumber::Clock.name(), "clock");
    assert_eq!(SyscallNumber::DebugLog.name(), "debug_log");
}

#[test]
fn error_codes_roundtrip_and_match_linux_errno() {
    let errors = [
        (SyscallError::PermissionDenied, -1),
        (SyscallError::NotFound, -2),
        (SyscallError::Io, -5),
        (SyscallError::BadDescriptor, -9),
        (SyscallError::Again, -11),
        (SyscallError::OutOfMemory, -12),
        (SyscallError::AccessDenied, -13),
        (SyscallError::Fault, -14),
        (SyscallError::InvalidArgument, -22),
        (SyscallError::NotImplemented, -38),
        (SyscallError::Overflow, -75),
        (SyscallError::TimedOut, -110),
    ];
    for (error, code) in errors {
        assert_eq!(error.code(), code);
        assert_eq!(SyscallError::from_code(code), error);
        assert!(!error.name().is_empty());
        assert!(!error.to_string().is_empty());
    }
    assert_eq!(SyscallError::from_code(-999), SyscallError::Unknown(-999));
    assert_eq!(SyscallError::Unknown(-999).code(), -999);
    assert_eq!(SyscallError::from_code(5), SyscallError::Unknown(5));
}

#[test]
fn request_encode_decode_roundtrip() {
    let original = SyscallRequest {
        number: nr::WRITE,
        args: [1, ARG0, 0x40, 4, 5, 6],
    };
    let bytes = original.encode();
    assert_eq!(bytes.len(), SYSCALL_REQUEST_LEN);
    assert_eq!(SyscallRequest::decode(&bytes), Ok(original));
}

#[test]
fn request_decode_rejects_short_and_long_buffers() {
    let short = [0u8; SYSCALL_REQUEST_LEN - 1];
    assert_eq!(
        SyscallRequest::decode(&short),
        Err(AbiError::Truncated {
            expected: SYSCALL_REQUEST_LEN,
            actual: SYSCALL_REQUEST_LEN - 1,
        })
    );
    let long = [0u8; SYSCALL_REQUEST_LEN + 1];
    assert!(matches!(
        SyscallRequest::decode(&long),
        Err(AbiError::InvalidArgument(_))
    ));
}

#[test]
fn request_decode_is_little_endian() {
    let mut bytes = [0u8; SYSCALL_REQUEST_LEN];
    bytes[0] = 2; // WRITE
    bytes[8] = 1; // fd = 1
    bytes[16] = 0x00;
    bytes[17] = 0x10; // ptr = 0x1000 (little-endian at 16..24)
    bytes[24] = 5; // len = 5
    let decoded = SyscallRequest::decode(&bytes).expect("valid");
    assert_eq!(decoded.number, nr::WRITE);
    assert_eq!(decoded.args[0], 1);
    assert_eq!(decoded.args[1], ARG0);
    assert_eq!(decoded.args[2], 5);
}

#[test]
fn decode_unknown_syscall_reports_number() {
    assert_eq!(
        decode(0xdead, [0; 6]),
        Err(AbiError::UnknownSyscall(0xdead))
    );
}

#[test]
fn decode_read_writes_and_bounds() {
    let read = decode(nr::READ, [3, ARG0, 100, 0, 0, 0]).expect("read");
    assert_eq!(
        read,
        Syscall::Read {
            fd: 3,
            ptr: ARG0,
            len: 100
        }
    );
    let write = decode(nr::WRITE, [1, ARG1, 4096, 0, 0, 0]).expect("write");
    assert_eq!(
        write,
        Syscall::Write {
            fd: 1,
            ptr: ARG1,
            len: 4096
        }
    );
    // fd out of range
    assert!(decode(nr::READ, [u64::from(MAX_FD_EXCLUSIVE), ARG0, 1, 0, 0, 0]).is_err());
    // length over cap
    assert!(decode(nr::READ, [1, ARG0, MAX_IO_LEN + 1, 0, 0, 0]).is_err());
    // null pointer with non-zero length decodes as a user-pointer fault
    assert!(matches!(
        decode(nr::READ, [1, 0, 1, 0, 0, 0]),
        Err(AbiError::Fault(_))
    ));
    // kernel-half pointer is also a user-pointer fault
    assert!(matches!(
        decode(nr::READ, [1, USER_ADDRESS_LIMIT, 1, 0, 0, 0]),
        Err(AbiError::Fault(_))
    ));
    // wrapping pointer range is rejected as a fault
    assert!(matches!(
        decode(nr::READ, [1, u64::MAX, 2, 0, 0, 0]),
        Err(AbiError::Fault(_))
    ));
    // reserved slot non-zero
    assert!(decode(nr::READ, [1, ARG0, 1, 1, 0, 0]).is_err());
    // zero-length buffer at null pointer is allowed
    assert_eq!(
        decode(nr::READ, [1, 0, 0, 0, 0, 0]).expect("zero len"),
        Syscall::Read {
            fd: 1,
            ptr: 0,
            len: 0
        }
    );
}

#[test]
fn decode_open_validates_path_and_flags() {
    let flags = OpenFlags::READ.bits() | OpenFlags::CREATE.bits();
    let open = decode(nr::OPEN, [ARG0, 12, u64::from(flags), 0, 0, 0]).expect("open");
    match open {
        Syscall::Open {
            path_ptr,
            path_len,
            flags: parsed,
        } => {
            assert_eq!(path_ptr, ARG0);
            assert_eq!(path_len, 12);
            assert!(parsed.contains(OpenFlags::READ));
            assert!(parsed.contains(OpenFlags::CREATE));
            assert!(parsed.is_valid());
        }
        other => panic!("wrong syscall: {other:?}"),
    }
    // empty path
    assert!(decode(nr::OPEN, [ARG0, 0, 1, 0, 0, 0]).is_err());
    // overlong path
    assert!(decode(nr::OPEN, [ARG0, MAX_PATH_LEN + 1, 1, 0, 0, 0]).is_err());
    // flags without read/write
    assert!(decode(nr::OPEN, [ARG0, 1, u64::from(OpenFlags::CREATE.bits()), 0, 0, 0]).is_err());
    // undefined flag bits
    assert!(decode(nr::OPEN, [ARG0, 1, 0x40, 0, 0, 0]).is_err());
    // zero flags
    assert!(decode(nr::OPEN, [ARG0, 1, 0, 0, 0, 0]).is_err());
}

#[test]
fn decode_close_stat_and_trivial_syscalls() {
    assert_eq!(
        decode(nr::CLOSE, [7, 0, 0, 0, 0, 0]).expect("close"),
        Syscall::Close { fd: 7 }
    );
    assert_eq!(
        decode(nr::STAT, [7, ARG0, 0, 0, 0, 0]).expect("stat"),
        Syscall::Stat {
            fd: 7,
            out_ptr: ARG0
        }
    );
    // unaligned stat buffer
    assert!(decode(nr::STAT, [7, ARG0 + 4, 0, 0, 0, 0]).is_err());
    assert_eq!(decode(nr::GETPID, [0; 6]).expect("getpid"), Syscall::GetPid);
    assert!(decode(nr::GETPID, [1, 0, 0, 0, 0, 0]).is_err());
    assert_eq!(decode(nr::YIELD, [0; 6]).expect("yield"), Syscall::Yield);
    assert_eq!(
        decode(nr::EXIT, [u64::from(0xffff_fffe_u32), 0, 0, 0, 0, 0]).expect("exit"),
        Syscall::Exit { code: -2 }
    );
    assert!(decode(nr::EXIT, [u64::from(u32::MAX) + 1, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn decode_wait_and_ipc_validate_bounds() {
    assert_eq!(
        decode(nr::WAIT, [42, 250, 0, 0, 0, 0]).expect("wait"),
        Syscall::Wait {
            pid: 42,
            timeout_ms: 250
        }
    );
    assert!(decode(nr::WAIT, [42, u64::from(u32::MAX) + 1, 0, 0, 0, 0]).is_err());
    assert_eq!(
        decode(nr::IPC_SEND, [5, ARG0, 64, 0, 0, 0]).expect("ipc_send"),
        Syscall::IpcSend {
            channel: 5,
            ptr: ARG0,
            len: 64
        }
    );
    assert_eq!(
        decode(nr::IPC_RECV, [5, ARG0, 64, 0, 0, 0]).expect("ipc_recv"),
        Syscall::IpcRecv {
            channel: 5,
            ptr: ARG0,
            len: 64
        }
    );
    assert!(decode(nr::IPC_SEND, [u64::from(MAX_CHANNEL_EXCLUSIVE), ARG0, 1, 0, 0, 0]).is_err());
    assert!(decode(nr::IPC_SEND, [5, ARG0, MAX_IPC_LEN + 1, 0, 0, 0]).is_err());
}

#[test]
fn decode_capability_syscalls() {
    let grant = decode(
        nr::CAP_GRANT,
        [9, 3, u64::from(Rights::READ.bits() | Rights::GRANT.bits()), 0, 0, 0],
    )
    .expect("cap_grant");
    match grant {
        Syscall::CapGrant {
            task,
            capability,
            rights,
        } => {
            assert_eq!(task, 9);
            assert_eq!(capability, 3);
            assert!(rights.contains(Rights::READ));
            assert!(rights.contains(Rights::GRANT));
            assert!(rights.is_valid());
        }
        other => panic!("wrong syscall: {other:?}"),
    }
    // target task zero rejected
    assert!(decode(nr::CAP_GRANT, [0, 1, 1, 0, 0, 0]).is_err());
    // zero rights rejected
    assert!(decode(nr::CAP_GRANT, [9, 1, 0, 0, 0, 0]).is_err());
    // undefined rights bits rejected
    assert!(decode(nr::CAP_GRANT, [9, 1, 0x40, 0, 0, 0]).is_err());
    // capability id out of range
    assert!(decode(nr::CAP_GRANT, [9, MAX_CAPABILITY_EXCLUSIVE, 1, 0, 0, 0]).is_err());
    assert_eq!(
        decode(nr::CAP_REVOKE, [9, 4, 0, 0, 0, 0]).expect("cap_revoke"),
        Syscall::CapRevoke {
            task: 9,
            handle: 4
        }
    );
    assert!(decode(nr::CAP_REVOKE, [9, u64::from(MAX_HANDLE_EXCLUSIVE), 0, 0, 0, 0]).is_err());
    assert_eq!(
        decode(nr::CAP_QUERY, [4, 0, 0, 0, 0, 0]).expect("cap_query"),
        Syscall::CapQuery { handle: 4 }
    );
}

#[test]
fn decode_mmap_and_munmap_validation() {
    let flags = MapFlags::PRIVATE.bits() | MapFlags::ANONYMOUS.bits();
    let prot = Prot::READ.bits() | Prot::WRITE.bits();
    let mmap = decode(
        nr::MMAP,
        [0, 2 * PAGE_SIZE, u64::from(prot), u64::from(flags), 0, 0],
    )
    .expect("mmap");
    assert_eq!(
        mmap,
        Syscall::Mmap {
            addr_hint: 0,
            len: 2 * PAGE_SIZE,
            prot: Prot::from_bits(u64::from(prot)).unwrap(),
            flags: MapFlags::from_bits(u64::from(flags)).unwrap(),
        }
    );
    // unaligned hint
    assert!(decode(nr::MMAP, [0x1001, PAGE_SIZE, 1, u64::from(flags), 0, 0]).is_err());
    // zero length
    assert!(decode(nr::MMAP, [0, 0, 1, u64::from(flags), 0, 0]).is_err());
    // over max
    assert!(decode(nr::MMAP, [0, MAX_MMAP_LEN + 1, 1, u64::from(flags), 0, 0]).is_err());
    // both private and shared
    let both = MapFlags::PRIVATE.bits() | MapFlags::SHARED.bits() | MapFlags::ANONYMOUS.bits();
    assert!(decode(nr::MMAP, [0, PAGE_SIZE, 1, u64::from(both), 0, 0]).is_err());
    // missing anonymous
    assert!(decode(
        nr::MMAP,
        [0, PAGE_SIZE, 1, u64::from(MapFlags::PRIVATE.bits()), 0, 0]
    )
    .is_err());
    // invalid prot bits
    assert!(decode(nr::MMAP, [0, PAGE_SIZE, 0x8, u64::from(flags), 0, 0]).is_err());
    // fixed mapping at null page
    let fixed = flags | MapFlags::FIXED.bits();
    assert!(decode(nr::MMAP, [0, PAGE_SIZE, 1, u64::from(fixed), 0, 0]).is_err());
    assert!(decode(nr::MMAP, [ARG0, PAGE_SIZE, 1, u64::from(fixed), 0, 0]).is_ok());

    assert_eq!(
        decode(nr::MUNMAP, [ARG0, PAGE_SIZE, 0, 0, 0, 0]).expect("munmap"),
        Syscall::Munmap {
            addr: ARG0,
            len: PAGE_SIZE
        }
    );
    assert!(decode(nr::MUNMAP, [ARG0 + 1, PAGE_SIZE, 0, 0, 0, 0]).is_err());
    assert!(decode(nr::MUNMAP, [ARG0, 0, 0, 0, 0, 0]).is_err());
}

#[test]
fn decode_clock_and_debug_log() {
    let clock = decode(nr::CLOCK, [1, ARG0, 0, 0, 0, 0]).expect("clock");
    assert_eq!(
        clock,
        Syscall::Clock {
            kind: ClockKind::Realtime,
            out_ptr: ARG0
        }
    );
    assert_eq!(ClockKind::Monotonic.raw(), 0);
    assert_eq!(ClockKind::Boottime.raw(), 2);
    assert_eq!(ClockKind::from_raw(3), Err(AbiError::InvalidArgument("unknown clock kind")));
    assert_eq!(
        decode(nr::DEBUG_LOG, [ARG0, 32, 0, 0, 0, 0]).expect("debug_log"),
        Syscall::DebugLog {
            ptr: ARG0,
            len: 32
        }
    );
    assert!(decode(nr::DEBUG_LOG, [ARG0, MAX_LOG_LEN + 1, 0, 0, 0, 0]).is_err());
}

#[test]
fn encode_request_roundtrips_every_syscall() {
    let flags = OpenFlags::READ.bits() | OpenFlags::WRITE.bits();
    let cases = [
        Syscall::Read {
            fd: 1,
            ptr: ARG0,
            len: 16,
        },
        Syscall::Write {
            fd: 2,
            ptr: ARG1,
            len: 32,
        },
        Syscall::Open {
            path_ptr: ARG0,
            path_len: 8,
            flags: OpenFlags::from_bits(u64::from(flags)).unwrap(),
        },
        Syscall::Close { fd: 3 },
        Syscall::Stat {
            fd: 3,
            out_ptr: ARG0,
        },
        Syscall::GetPid,
        Syscall::Exit { code: -7 },
        Syscall::Yield,
        Syscall::Wait {
            pid: 1,
            timeout_ms: 10,
        },
        Syscall::IpcSend {
            channel: 1,
            ptr: ARG0,
            len: 8,
        },
        Syscall::IpcRecv {
            channel: 1,
            ptr: ARG0,
            len: 8,
        },
        Syscall::CapGrant {
            task: 1,
            capability: 2,
            rights: Rights::from_bits(u64::from(Rights::READ.bits())).unwrap(),
        },
        Syscall::CapRevoke { task: 1, handle: 2 },
        Syscall::CapQuery { handle: 2 },
        Syscall::Mmap {
            addr_hint: ARG0,
            len: PAGE_SIZE,
            prot: Prot::from_bits(u64::from(Prot::READ.bits())).unwrap(),
            flags: MapFlags::from_bits(u64::from(
                MapFlags::PRIVATE.bits() | MapFlags::ANONYMOUS.bits(),
            ))
            .unwrap(),
        },
        Syscall::Munmap {
            addr: ARG0,
            len: PAGE_SIZE,
        },
        Syscall::Clock {
            kind: ClockKind::Monotonic,
            out_ptr: ARG0,
        },
        Syscall::DebugLog {
            ptr: ARG0,
            len: 4,
        },
    ];
    for syscall in cases {
        let request = syscall.encode_request();
        assert_eq!(request.number, syscall.number().number());
        let bytes = request.encode();
        let decoded_request = SyscallRequest::decode(&bytes).expect("request");
        let decoded = Syscall::decode(&decoded_request).expect("syscall");
        assert_eq!(decoded, syscall);
    }
}

#[test]
fn canonical_user_range_rules() {
    assert!(validate_user_range(USER_MIN_ADDR, 1).is_ok());
    assert!(validate_user_range(USER_MIN_ADDR, 4096).is_ok());
    assert!(validate_user_range(0, 0).is_ok());
    assert!(validate_user_range(USER_ADDRESS_LIMIT - 1, 0).is_ok());
    assert!(validate_user_range(USER_ADDRESS_LIMIT, 0).is_err());
    assert!(validate_user_range(0, 1).is_err());
    assert!(validate_user_range(0xfff, 4).is_err());
    assert!(validate_user_range(USER_ADDRESS_LIMIT - 1, 1).is_ok());
    assert!(validate_user_range(USER_ADDRESS_LIMIT - 1, 2).is_err());
    assert!(validate_user_range(u64::MAX, 1).is_err());
    assert!(validate_user_range(USER_MIN_ADDR, u64::MAX).is_err());
    assert!(validate_user_pointer(0).is_err());
    assert!(validate_user_pointer(USER_MIN_ADDR).is_ok());
    assert!(require_non_null_user_pointer(USER_MIN_ADDR).is_ok());
    assert!(require_non_null_user_pointer(0).is_err());
    assert!(require_non_null_user_pointer(USER_ADDRESS_LIMIT).is_err());
}

#[test]
fn memory_validation_checks_mapping_and_permissions() {
    let map = SplitMap;
    assert!(validate_user_buffer(&map, 0x1000, 0x1000, Access::Read).is_ok());
    assert!(validate_user_buffer(&map, 0x1000, 0x1001, Access::Read).is_err());
    assert!(validate_user_buffer(&map, 0x1000, 0x1000, Access::Write).is_err());
    assert!(validate_user_buffer(&map, 0x4000, 0x1000, Access::Write).is_ok());
    assert!(validate_user_buffer(&map, 0x4000, 1, Access::Execute).is_err());
    // Zero-length buffers skip the mapping check but still require canonical ptr.
    assert!(validate_user_buffer(&map, 0, 0, Access::Read).is_ok());
    assert!(validate_user_buffer(&map, USER_ADDRESS_LIMIT, 0, Access::Read).is_err());
}

#[test]
fn validate_memory_uses_correct_buffer_directions() {
    let map = Map::new()
        .allow(0x1000, 0x1000, Access::Read)
        .allow(0x5000, 0x1000, Access::Write);
    // write(fd, user_input, len): kernel reads user memory
    let write = Syscall::Write {
        fd: 1,
        ptr: 0x1000,
        len: 64,
    };
    assert!(write.validate_memory(&map).is_ok());
    let write_bad = Syscall::Write {
        fd: 1,
        ptr: 0x5000,
        len: 64,
    };
    assert_eq!(write_bad.validate_memory(&map), Err(SyscallError::Fault));
    // read(fd, user_output, len): kernel writes user memory
    let read = Syscall::Read {
        fd: 0,
        ptr: 0x5000,
        len: 64,
    };
    assert!(read.validate_memory(&map).is_ok());
    let read_bad = Syscall::Read {
        fd: 0,
        ptr: 0x1000,
        len: 64,
    };
    assert_eq!(read_bad.validate_memory(&map), Err(SyscallError::Fault));
    // open path is read from user memory
    let open = Syscall::Open {
        path_ptr: 0x1000,
        path_len: 16,
        flags: OpenFlags::from_bits(u64::from(OpenFlags::READ.bits())).unwrap(),
    };
    assert!(open.validate_memory(&map).is_ok());
    // stat/clock outputs require write access
    assert_eq!(
        Syscall::Stat {
            fd: 1,
            out_ptr: 0x1000
        }
        .validate_memory(&map),
        Err(SyscallError::Fault)
    );
    assert_eq!(
        Syscall::Clock {
            kind: ClockKind::Monotonic,
            out_ptr: 0x1000,
        }
        .validate_memory(&map),
        Err(SyscallError::Fault)
    );
    // debug_log reads user memory
    assert!(
        Syscall::DebugLog {
            ptr: 0x1000,
            len: 8
        }
        .validate_memory(&map)
        .is_ok()
    );
    // syscalls without buffers always validate
    assert!(Syscall::GetPid.validate_memory(&Map::new()).is_ok());
    assert!(Syscall::Yield.validate_memory(&Map::new()).is_ok());
}

#[test]
fn validate_memory_checks_full_output_sizes() {
    let map = Map::new().allow(0x5000, 8, Access::Write);
    // Clock writes CLOCK_BUFFER_LEN (16) bytes, mapping is only 8 bytes.
    let clock = Syscall::Clock {
        kind: Clock::Monotonic,
        out_ptr: 0x5000,
    };
    assert_eq!(clock.validate_memory(&map), Err(SyscallError::Fault));
    // Stat writes 32 bytes.
    let stat = Syscall::Stat {
        fd: 1,
        out_ptr: 0x5000,
    };
    assert_eq!(stat.validate_memory(&map), Err(SyscallError::Fault));
    assert_eq!(CLOCK_BUFFER_LEN, 16);
    assert_eq!(STAT_BUFFER_LEN, 32);
}

#[test]
fn response_encoding_and_result_mapping() {
    let ok = SyscallResponse::from_result(Ok(1234)).expect("ok");
    assert_eq!(ok.raw(), 1234);
    assert_eq!(ok.to_result(), Ok(1234));
    assert_eq!(SyscallResponse::decode(&ok.encode()), Ok(ok));
    assert_eq!(ok.encode().len(), SYSCALL_RESPONSE_LEN);

    let err = SyscallResponse::from_result(Err(SyscallError::NotFound)).expect("err");
    assert_eq!(err.raw(), -2);
    assert_eq!(err.to_result(), Err(SyscallError::NotFound));
    assert_eq!(SyscallResponse::decode(&err.encode()), Ok(err));

    let unknown = SyscallResponse::from_raw(-4242);
    assert_eq!(unknown.to_result(), Err(SyscallError::Unknown(-4242)));

    assert_eq!(
        SyscallResponse::from_result(Ok(i64::MAX as u64 + 1)),
        Err(AbiError::ValueOutOfRange(i64::MAX as u64 + 1))
    );
    assert!(encode_result(Ok(0)).is_ok());
    assert_eq!(
        SyscallResponse::from_error(SyscallError::Unknown(3)),
        Err(AbiError::InvalidErrorCode(3))
    );
}

#[test]
fn response_decode_rejects_bad_lengths() {
    assert_eq!(
        SyscallResponse::decode(&[0u8; 7]),
        Err(AbiError::Truncated {
            expected: SYSCALL_RESPONSE_LEN,
            actual: 7,
        })
    );
    assert!(matches!(
        SyscallResponse::decode(&[0u8; 9]),
        Err(AbiError::InvalidArgument(_))
    ));
}

#[test]
fn flag_and_rights_helpers() {
    assert!(OpenFlags::READ.is_valid());
    // Undefined bits above ALL are rejected outright.
    assert!(OpenFlags::from_bits(64).is_none());
    assert!(OpenFlags::from_bits(u64::from(OpenFlags::ALL) + 1).is_none());
    // CREATE-only flags parse but are not valid open flags.
    assert!(!OpenFlags::from_bits(u64::from(OpenFlags::CREATE.bits()))
        .unwrap()
        .is_valid());
    let all_open = OpenFlags::from_bits(u64::from(OpenFlags::ALL)).unwrap();
    assert_eq!(all_open.bits(), OpenFlags::ALL);
    assert!(all_open.is_valid());
    assert!(!Rights::from_bits(0).unwrap().is_valid());
    assert!(Rights::from_bits(u64::from(Rights::ALL)).unwrap().is_valid());
    assert!(Rights::from_bits(u64::from(Rights::ALL) + 1).is_none());
    let rw = Rights::from_bits(u64::from(Rights::READ.bits() | Rights::WRITE.bits())).unwrap();
    assert!(rw.contains(Rights::READ));
    assert!(!rw.contains(Rights::EXECUTE));
    assert!(Prot::from_bits(0).is_some());
    assert!(Prot::from_bits(8).is_none());
    assert!(MapFlags::from_bits(0x10).is_none());
}

#[test]
fn error_enum_display_messages_are_informative() {
    assert!(AbiError::UnknownSyscall(99).to_string().contains("99"));
    assert_eq!(
        AbiError::Truncated {
            expected: 56,
            actual: 10
        }
        .to_string(),
        "truncated ABI encoding: need 56 bytes, got 10"
    );
    assert!(AbiError::InvalidArgument("bad").to_string().contains("bad"));
    assert!(AbiError::Fault("range").to_string().contains("range"));
    assert!(
        AbiError::ValueOutOfRange(u64::MAX)
            .to_string()
            .contains("does not fit")
    );
    assert!(SyscallError::InvalidArgument.to_string().contains("-22"));
    assert!(SyscallError::Unknown(-5).to_string().contains("unknown"));
}

#[test]
fn error_traits_are_implemented() {
    fn assert_error<T: std::error::Error>() {}
    assert_error::<AbiError>();
    assert_error::<SyscallError>();
    let boxed: Box<dyn std::error::Error> = Box::new(AbiError::UnknownSyscall(1));
    assert!(!boxed.to_string().is_empty());
}

#[test]
fn decode_accepts_max_valid_io_and_ipc_lengths() {
    assert!(decode(nr::WRITE, [1, ARG0, MAX_IO_LEN, 0, 0, 0]).is_ok());
    assert!(decode(nr::IPC_RECV, [0, ARG0, MAX_IPC_LEN, 0, 0, 0]).is_ok());
    assert!(decode(nr::DEBUG_LOG, [ARG0, MAX_LOG_LEN, 0, 0, 0, 0]).is_ok());
    // max exclusive ids
    assert!(decode(nr::READ, [u64::from(MAX_FD_EXCLUSIVE) - 1, ARG0, 1, 0, 0, 0]).is_ok());
    assert!(decode(nr::WAIT, [u64::from(MAX_TASK_EXCLUSIVE) - 1, 0, 0, 0, 0, 0]).is_ok());
    assert!(decode(nr::IPC_SEND, [u64::from(MAX_CHANNEL_EXCLUSIVE) - 1, ARG0, 1, 0, 0, 0]).is_ok());
    assert!(decode(nr::CAP_QUERY, [u64::from(MAX_HANDLE_EXCLUSIVE) - 1, 0, 0, 0, 0, 0]).is_ok());
}

#[test]
fn clock_kind_aliases_and_boundaries() {
    assert_eq!(Clock::from_raw(0), Ok(Clock::Monotonic));
    assert_eq!(Clock::from_raw(1), Ok(Clock::Realtime));
    assert_eq!(Clock::from_raw(2), Ok(Clock::Boottime));
    assert!(Clock::from_raw(u64::MAX).is_err());
}

#[test]
fn full_regression_decode_encode_decode() {
    // Start from raw bytes, decode to request -> typed -> request -> bytes.
    let raw = SyscallRequest {
        number: nr::IPC_SEND,
        args: [7, ARG2, 128, 0, 0, 0],
    };
    let typed = raw.decode_syscall().expect("typed");
    let reencoded = typed.encode_request();
    assert_eq!(reencoded.encode(), raw.encode());
    assert_eq!(reencoded.decode_syscall(), Ok(typed));
    assert_eq!(SYSCALL_ARG_COUNT, reencoded.args.len());
}
