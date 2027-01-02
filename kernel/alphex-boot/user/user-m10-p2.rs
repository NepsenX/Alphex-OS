#![no_std]
#![no_main]
//! M10 general time-slice preemption heartbeat program for PID 2.
//!
//! Runs as a static ring-3 ELF. It validates its PID through the `syscall`
//! fast path once, then emits a bounded sequence of monotonic heartbeat lines
//! (`ALPHEX_M10_HB pid=2 n=<n>`) separated by pure user-mode busy spins. It
//! never yields or waits, so forward progress for PID 3 depends entirely on
//! IRQ0 time-slice preemption. Any unexpected syscall result exits nonzero.

use core::arch::asm;
use core::panic::PanicInfo;

#[inline(always)]
fn syscall6(nr: u64, a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> i64 {
    let number = nr as i64;
    let result: i64;
    // SAFETY: `int 0x80` is the Alphex ABI v1 syscall gate (DPL=3). The
    // kernel preserves all registers except RAX, which holds the result.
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

/// Invokes the M9 `syscall` fast entry for `getpid`.
#[inline(always)]
fn getpid_fast() -> i64 {
    let number = 6i64;
    let result: i64;
    // SAFETY: `syscall` is enabled by the kernel MSR setup; no memory
    // operands are used and only RAX/RCX/R11 are clobbered.
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") number => result,
            in("rdi") 0u64,
            in("rsi") 0u64,
            in("rdx") 0u64,
            in("r10") 0u64,
            in("r8") 0u64,
            in("r9") 0u64,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
    result
}

fn exit(code: u64) -> ! {
    let _ = syscall6(7, code, 0, 0, 0, 0, 0);
    loop {
        // SAFETY: exit never returns on a conforming kernel.
        unsafe { asm!("pause", options(nomem, nostack, preserves_flags)) };
    }
}

const HB_PREFIX: &[u8] = b"ALPHEX_M10_HB pid=2 n=";
const HEARTBEATS: u64 = 12;
const SPIN_ITERS: u64 = 400_000;

/// Pure user-mode busy loop; `pause` prevents the optimizer removing it.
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

/// Writes `ALPHEX_M10_HB pid=2 n=<n>\n` through the `write` syscall.
fn heartbeat(n: u64) {
    let mut buf = [0u8; 64];
    let mut len = HB_PREFIX.len();
    buf[..len].copy_from_slice(HB_PREFIX);
    let mut digits = [0u8; 20];
    let mut count = 0usize;
    let mut value = n;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        buf[len] = digits[count];
        len += 1;
    }
    buf[len] = b'\n';
    len += 1;
    let written = syscall6(2, 1, buf.as_ptr() as u64, len as u64, 0, 0, 0);
    if written != len as i64 {
        exit(120);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() -> ! {
    if getpid_fast() != 2 {
        exit(110);
    }
    let mut n: u64 = 1;
    while n <= HEARTBEATS {
        heartbeat(n);
        busy_spin(SPIN_ITERS);
        n += 1;
    }
    exit(0);
}

#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    exit(99);
}
