#![no_std]
#![no_main]
//! Standalone ring-3 user ELF image for Alphex OS (Milestone M8).
//!
//! Becomes PID 3 and exercises the native Alphex ABI v1 (`int 0x80`):
//! interleaved writes/yields, getpid, RAMFS open/write/stat/close, a
//! policy-denied munmap, and a pure-user busy spin. Any unexpected syscall
//! result exits with a distinct nonzero status so the serial-log verifier
//! rejects the boot.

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

const MSG_A: &[u8] = b"ALPHEX_P3_A\n";
const MSG_B: &[u8] = b"ALPHEX_P3_B\n";
const MSG_C: &[u8] = b"ALPHEX_P3_C\n";
const FS_DATA: &[u8] = b"ALPHEX_P3_FS\n";
const FS_OK: &[u8] = b"ALPHEX_P3_FS_OK\n";
const SPIN: &[u8] = b"ALPHEX_P3_SPIN\n";
const P3_PATH: &[u8] = b"/p3.txt";

const P3_SPIN_ITERS: u64 = 16_000_000;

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

/// Process entry point: exercise the full PID 3 M8 contract then exit(0).
#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    let written = syscall6(2, 1, MSG_A.as_ptr() as u64, MSG_A.len() as u64, 0, 0, 0);
    if written != MSG_A.len() as i64 {
        exit(131);
    }
    if syscall6(8, 0, 0, 0, 0, 0, 0) != 0 {
        exit(132);
    }
    let written = syscall6(2, 1, MSG_B.as_ptr() as u64, MSG_B.len() as u64, 0, 0, 0);
    if written != MSG_B.len() as i64 {
        exit(133);
    }
    if syscall6(8, 0, 0, 0, 0, 0, 0) != 0 {
        exit(134);
    }
    let written = syscall6(2, 1, MSG_C.as_ptr() as u64, MSG_C.len() as u64, 0, 0, 0);
    if written != MSG_C.len() as i64 {
        exit(135);
    }
    if syscall6(6, 0, 0, 0, 0, 0, 0) != 3 {
        exit(136);
    }

    // Create/truncate /p3.txt (WRITE|CREATE|TRUNCATE = 2|4|8 = 14).
    if syscall6(3, P3_PATH.as_ptr() as u64, P3_PATH.len() as u64, 14, 0, 0, 0) != 3 {
        exit(137);
    }
    let written = syscall6(2, 3, FS_DATA.as_ptr() as u64, FS_DATA.len() as u64, 0, 0, 0);
    if written != FS_DATA.len() as i64 {
        exit(138);
    }

    let stat = StatBuf([0u8; 32]);
    if syscall6(5, 3, &stat as *const StatBuf as u64, 0, 0, 0, 0) != 0 {
        exit(139);
    }
    if !stat_fields_valid(&stat.0) {
        exit(140);
    }
    if syscall6(4, 3, 0, 0, 0, 0, 0) != 0 {
        exit(141);
    }

    let written = syscall6(2, 1, FS_OK.as_ptr() as u64, FS_OK.len() as u64, 0, 0, 0);
    if written != FS_OK.len() as i64 {
        exit(142);
    }

    // Policy denial: munmap of the text page must fail with -1.
    if syscall6(16, 0x200000, 4096, 0, 0, 0, 0) != -1 {
        exit(143);
    }

    busy_spin(P3_SPIN_ITERS);

    let written = syscall6(2, 1, SPIN.as_ptr() as u64, SPIN.len() as u64, 0, 0, 0);
    if written != SPIN.len() as i64 {
        exit(145);
    }
    exit(0);
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    exit(99);
}
