#![no_std]
#![no_main]
//! Standalone ring-3 user ELF image for Alphex OS (Milestone M8).
//!
//! Becomes PID 2 and exercises the native Alphex ABI v1 (`int 0x80`):
//! interleaved writes/yields, getpid, RAMFS open/write/open/stat/read/close,
//! a policy-denied munmap, a pure-user busy spin, and waiting on PID 3.
//! Any unexpected syscall result exits with a distinct nonzero status so the
//! serial-log verifier rejects the boot.

use core::arch::asm;
use core::panic::PanicInfo;

#[inline(always)]
fn syscall6(nr: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> i64 {
    let number = nr as i64;
    let result: i64;
    // SAFETY: `int 0x80` is the Alphex ABI v1 syscall gate (DPL=3) installed
    // by the kernel. Registers follow the documented calling convention
    // (RAX=nr, RDI/RSI/RDX/R10/R8/R9=args) and the kernel preserves all
    // registers except RAX, which carries the signed i64 result.
    unsafe {
        asm!(
            "int 0x80",
            inlateout("rax") number => result,
            in("rdi") a0,
            in("rsi") a1,
            in("rdx") a2,
            in("r10") a3,
            in("r8") a4,
            in("r9") a5,
            options(nostack)
        );
    }
    result
}

fn exit(code: u64) -> ! {
    let _ = syscall6(7, code, 0, 0, 0, 0, 0);
    loop {
        // SAFETY: exit never returns on a conforming kernel; spin with pause
        // as a last-resort guard if it somehow did.
        unsafe { asm!("pause", options(nomem, nostack, preserves_flags)) };
    }
}

const MSG_A: &[u8] = b"ALPHEX_P2_A\n";
const MSG_B: &[u8] = b"ALPHEX_P2_B\n";
const MSG_C: &[u8] = b"ALPHEX_P2_C\n";
const FS_DATA: &[u8] = b"ALPHEX_RAMFS_DATA\n";
const FS_OK: &[u8] = b"ALPHEX_P2_FS_OK\n";
const SPIN: &[u8] = b"ALPHEX_P2_SPIN\n";
const WAIT_OK: &[u8] = b"ALPHEX_P2_WAIT_OK\n";
const HELLO_PATH: &[u8] = b"/hello.txt";

const P2_SPIN_ITERS: u64 = 4_000_000;

#[repr(align(8))]
struct StatBuf([u8; 32]);

/// Pure user-mode busy loop; the non-pure `pause` asm prevents removal.
#[inline(never)]
fn busy_spin(iters: u64) {
    let mut i: u64 = 0;
    while i < iters {
        // SAFETY: `pause` has no memory or stack effects and preserves flags.
        unsafe {
            asm!("pause", options(nomem, nostack, preserves_flags));
        }
        i += 1;
    }
}

fn stat_fields_valid(bytes: &[u8; 32]) -> bool {
    let version = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let kind = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let size = u64::from_le_bytes([
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    ]);
    if version != 1 || kind != 1 || size != FS_DATA.len() as u64 {
        return false;
    }
    let mut i = 16;
    while i < 32 {
        if bytes[i] != 0 {
            return false;
        }
        i += 1;
    }
    true
}

/// Process entry point: exercise the full PID 2 M8 contract then exit(0).
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let written = syscall6(2, 1, MSG_A.as_ptr() as u64, MSG_A.len() as u64, 0, 0, 0);
    if written != MSG_A.len() as i64 {
        exit(121);
    }
    if syscall6(8, 0, 0, 0, 0, 0, 0) != 0 {
        exit(122);
    }
    let written = syscall6(2, 1, MSG_B.as_ptr() as u64, MSG_B.len() as u64, 0, 0, 0);
    if written != MSG_B.len() as i64 {
        exit(123);
    }
    if syscall6(8, 0, 0, 0, 0, 0, 0) != 0 {
        exit(124);
    }
    let written = syscall6(2, 1, MSG_C.as_ptr() as u64, MSG_C.len() as u64, 0, 0, 0);
    if written != MSG_C.len() as i64 {
        exit(125);
    }
    if syscall6(6, 0, 0, 0, 0, 0, 0) != 2 {
        exit(126);
    }

    // Create/truncate /hello.txt (WRITE|CREATE|TRUNCATE = 2|4|8 = 14).
    if syscall6(3, HELLO_PATH.as_ptr() as u64, HELLO_PATH.len() as u64, 14, 0, 0, 0) != 3 {
        exit(127);
    }
    let written = syscall6(2, 3, FS_DATA.as_ptr() as u64, FS_DATA.len() as u64, 0, 0, 0);
    if written != FS_DATA.len() as i64 {
        exit(128);
    }
    // Re-open read-only (READ = 1) and expect the next fd.
    if syscall6(3, HELLO_PATH.as_ptr() as u64, HELLO_PATH.len() as u64, 1, 0, 0, 0) != 4 {
        exit(129);
    }

    let stat = StatBuf([0u8; 32]);
    if syscall6(5, 4, &stat as *const StatBuf as u64, 0, 0, 0, 0) != 0 {
        exit(130);
    }
    if !stat_fields_valid(&stat.0) {
        exit(131);
    }

    let mut buf18 = [0u8; 18];
    let got = syscall6(1, 4, buf18.as_mut_ptr() as u64, 18, 0, 0, 0);
    if got != 18 {
        exit(132);
    }
    if &buf18 != FS_DATA {
        exit(133);
    }
    if syscall6(4, 4, 0, 0, 0, 0, 0) != 0 {
        exit(134);
    }
    if syscall6(4, 3, 0, 0, 0, 0, 0) != 0 {
        exit(135);
    }

    let written = syscall6(2, 1, FS_OK.as_ptr() as u64, FS_OK.len() as u64, 0, 0, 0);
    if written != FS_OK.len() as i64 {
        exit(136);
    }

    // Policy denial: munmap of the text page must fail with -1.
    if syscall6(16, 0x200000, 4096, 0, 0, 0, 0) != -1 {
        exit(137);
    }

    busy_spin(P2_SPIN_ITERS);

    let written = syscall6(2, 1, SPIN.as_ptr() as u64, SPIN.len() as u64, 0, 0, 0);
    if written != SPIN.len() as i64 {
        exit(138);
    }
    if syscall6(8, 0, 0, 0, 0, 0, 0) != 0 {
        exit(139);
    }
    // wait(pid=3, timeout_ms=1000) expects 0.
    if syscall6(9, 3, 1000, 0, 0, 0, 0) != 0 {
        exit(140);
    }
    let written = syscall6(2, 1, WAIT_OK.as_ptr() as u64, WAIT_OK.len() as u64, 0, 0, 0);
    if written != WAIT_OK.len() as i64 {
        exit(141);
    }
    exit(0);
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    exit(99);
}
