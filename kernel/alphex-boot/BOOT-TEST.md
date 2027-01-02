# Alphex OS kernel boot test (QEMU + GRUB2 Multiboot1)

Status: **M9 image (fast syscall entry, ACPI boot parse, IPC/capability,
mmap/munmap, wait timeout) verified in emulation on 2027-01-02** on both
`q35` and `pc` machines (TCG). The M8, M7, M6, M5, M4, M3 and M2 boot records
are retained below as historical evidence; the current
`crates/alphex-boot-check` accepts the M9 log format only.

## Current M9 boot record (`syscall` MSR entry, ACPI boot parse, IPC/capability, mmap/munmap, wait timeout)

### Artifacts

| Artifact | SHA-256 |
|---|---|
| `kernel/alphex-boot/build/alphex-kernel.elf` (1106744 bytes, M9) | `a1f75eba6385b66d9fd83548f59bddfb0e24e572bf01cdb7db14222e427a866f` |
| `kernel/alphex-boot/build/user-hello.elf` (9040 bytes, PID 2 ELF) | `c8d136b530e98528fdf4ea6da087d5597712d12fc007a5088795dc316745c56a` |
| `kernel/alphex-boot/build/user-second.elf` (8944 bytes, PID 3 ELF) | `0024463ba8cc4232afb6481c69127adefb7b1cf914b2a39a225ca1fe43935211` |
| `/tmp/alphex.iso` (3934208 bytes, GRUB2 Multiboot1 ISO built in `/tmp`) | `e282c19935de91cf349c48ee7aca3e49b729d38741af4122f9245af78a1ded4a` |
| `/tmp/m9-serial-q35.log` (20816 bytes, 623 lines) | `cf3b0a218adb18b3610986b56dd6dc9ddf4b80d1780ac3fec82435e6d6559269` |
| `/tmp/m9-serial-pc.log` (20048 bytes, 599 lines) | `8d2704a74793b96a03308a0781c52351f478919590c30078bd64a1682311a220` |

Kernel build:

```bash
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  bash kernel/alphex-boot/build.sh
```

This builds `user-hello.elf`, `user-second.elf`, `libalphex_abi.rlib`,
`libalphex_kernel.rlib`, `libalphex_kernel_core.rlib`,
`libalphex_ramfs.rlib`, `libalphex_rtc.rlib`, `libalphex_platform.rlib`, and
`alphex-kernel.elf` in `kernel/alphex-boot/build/` with the direct toolchain
and no external crates. `.bss` spans `0x12e000..0x1fc270` (size `0xce270`;
boot PML4/PDPT/PD at `0x12e000..0x131000`, 256 KiB heap at
`0x1bc000..0x1fc000`), ending below the 2 MiB supervisor boundary so `.utext`
stays at `0x200000` inside the 2..4 MiB user window. The image contains three
static ring-0 stacks: `SYSCALL_STACK` 32 KiB (`0x1a6020..0x1ae020`),
`KSTACK_P2` 24 KiB (`0x1af120..0x1b5120`), and `KSTACK_P3` 24 KiB
(`0x1b5120..0x1bb120`); the two ELF stack tops load as `0x1b5120` (PID 2) and
`0x1bb120` (PID 3) in this build. The M8 boot fixes remain: `_start`
explicitly zeroes `.bss` and `.ubss`, and the user ELF stack top is
`USER_REGION_END - 8` for System V AMD64 `RSP % 16 == 8` alignment.

The M9 image adds:

- **`syscall`/`sysret` fast entry:** GDT user data at index 3 (`0x1B`, used as
  SS) and user code at index 4 (`0x23`, CS); `STAR = (0x10 << 48) | (0x08 << 32)`,
  `LSTAR = alphex_syscall_entry` (`0x100146`), `FMASK = TF|IF`, `EFER.SCE`,
  `IA32_KERNEL_GS_BASE` pointing at the per-CPU stack-top cell. Boot logs
  `ALPHEX_SYSCALL_MSR_OK lstar=0x100146`. Ring-3 `getpid` from PID 1, PID 2
  and PID 3 uses `syscall` (with reserved argument registers zeroed) and
  returns through `sysretq`; remaining traced syscalls still use `int 0x80`.
- **ACPI boot parse:** RSDP scan (EBDA via `0x40E`, then `0xE0000..0x100000`),
  RSDT/XSDT traversal and MADT validation via `alphex-platform::acpi`, with
  fail-closed tags (`ALPHEX_ACPI_FAIL <tag>` + `ALPHEX_KERNEL_PANIC`).
  Success logs `ALPHEX_ACPI_OK rev=<n> tables=<n> lapic=0x<hex> cpus=<n>`:
  q35 `rev=0 tables=5 lapic=0xfee00000 cpus=1`; pc
  `rev=0 tables=4 lapic=0xfee00000 cpus=1`. The values are diagnostic only;
  the kernel still uses the 8259 PIC/PIT.
- **IPC and capability backends:** per-PID capability tables (8 slots) and
  4-slot x 64-byte mailboxes; PID 2 starts with the IPC capability
  `READ|WRITE|GRANT|REVOKE`, PID 3 with `READ` only. The ring-3 test performs
  `ipc_send(3, 14 bytes)` (seq 9), `cap_query` = 27 (`READ|WRITE|GRANT|REVOKE`,
  seq 10), `cap_grant` -> handle 2 (seq 11), `cap_revoke` -> 0 (seq 12),
  re-`cap_grant` -> handle 2 (seq 13), and on PID 3 `cap_query` = 1 (seq 40/41),
  `cap_grant` -> `-1` (`EPERM`, seq 42), `ipc_recv` = 14 bytes (seq 43),
  second `ipc_recv` -> `-11` (`EAGAIN`, seq 44).
- **Eager anonymous `mmap`/`munmap`:** PID 3 maps one page at `0x300000`
  (seq 45 -> 3145728), verifies it is zero-filled and writable, is rejected
  with `-22` on RWX prot (`READ|WRITE|EXECUTE`, seq 46), then `munmap`s it
  (seq 47 -> 0); frames return to the 96-frame pool and are reused.
- **`wait` timeout expiry:** PID 2 `wait(3, 1)` blocks (`SCHED_SWITCH 2->3
  reason=wait`), IRQ0 resumes it on deadline (`SCHED_SWITCH 3->2
  reason=timeout`), logs `ALPHEX_WAIT_TIMEOUT waiter=2 child=3` and deferred
  `SYSCALL_RETURN seq=50 nr=9 ret=-110` (`ETIMEDOUT`); PID 2 then writes
  `ALPHEX_P2_TIMEOUT_OK` (seq 51) and `wait(3, 10000)` blocks until PID 3
  exits, resumed with `WAIT_OK waiter=2 child=3 status=0` and deferred
  `SYSCALL_RETURN seq=52 nr=9 ret=0`.
- **Policy:** `BOOT_KERNEL_POLICY` has 36 rules (`ALPHEX_POLICY_OK tasks=3
  rules=36 max_user_pages=512`): PID 1 `2,6,7,8,17,18`; PID 2 `1..=14`
  (`mmap`/`munmap` denied); PID 3 `1..=16`. Only policy denial in the trace
  is `(2,16)` at seq 32 (`-1`), which arms timer preemption; PID 3's
  `munmap` is allowed and returns 0.
- **Stacks:** `SYSCALL_STACK` 32 KiB, `KSTACK_P2`/`KSTACK_P3` 24 KiB each
  (reduced from 32 KiB to keep `.bss` below 2 MiB).

### Environment

The host did not have `qemu-system-x86_64`, `grub-mkrescue`, or `xorriso`
installed as system packages. Ubuntu 24.04 (noble) packages were downloaded
with `apt-get download` into `/tmp/qemu-debs` and unpacked with `dpkg-deb -x`
into `/tmp/qemu-root` only (ephemeral, not system-installed):

- QEMU 8.2.2 (`1:8.2.2+ds-0ubuntu1.20`): `qemu-system-x86`,
  `qemu-system-common`, `qemu-system-data`
- firmware/ROMs: `seabios`, `ipxe-qemu` (ROMs copied into
  `/tmp/qemu-root/usr/share/qemu`)
- GRUB/ISO tools: `grub-common`, `grub-pc-bin`, `xorriso`, `mtools`
- shared libraries: `libfdt1`, `libpmem1`, `libnuma1`, `librdmacm1t64`,
  `libibverbs1`, `libslirp0`, `liburing2`, `libfuse3-3`, `libaio1t64`,
  `libefivar1t64`, `libefiboot1t64`, `libisofs6t64`, `libisoburn1t64`,
  `libburn4t64`, `libndctl6`, `libdaxctl1`, `libnl-route-3-200`

Bootable ISO (created in `/tmp/alphex-iso` + `/tmp/alphex.iso`, not
committed):

```text
/boot/alphex-kernel.elf
/boot/grub/grub.cfg:
    set timeout=0
    set default=0
    menuentry "Alphex OS" {
        multiboot /boot/alphex-kernel.elf
        boot
    }
```

```bash
R=/tmp/qemu-root
export LD_LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu:$R/usr/lib:$R/lib/x86_64-linux-gnu
export PATH=$R/usr/bin:$PATH
grub-mkrescue -d $R/usr/lib/grub/i386-pc --locales="" --themes="" --fonts="" \
  --modules="biosdisk iso9660 part_msdos multiboot normal configfile" \
  -o /tmp/alphex.iso /tmp/alphex-iso
```

### Commands and observed results

```bash
R=/tmp/qemu-root
export LD_LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu:$R/usr/lib:$R/lib/x86_64-linux-gnu
export QEMU_MODULE_DIR=$R/usr/lib/x86_64-linux-gnu/qemu
timeout 25 $R/usr/bin/qemu-system-x86_64 -L $R/usr/share/qemu \
  -machine q35 -cdrom /tmp/alphex.iso -boot d \
  -serial file:/tmp/m9-serial-q35.log -display none -no-reboot -m 128M
```

The same ISO was booted with `-machine pc` (`/tmp/m9-serial-pc.log`). Both
runs were stopped by the external `timeout 25` after the kernel halted with
interrupts disabled at `ALPHEX_SCHED_IDLE` (exit status 124, expected). The
two logs differ in `usable_kib=130555` (`q35`) vs `130559` (`pc`), ACPI table
count (`tables=5` on q35 vs `tables=4` on pc), and the number/placement of
timer-preemption pairs (225 on q35: 112 x 2->3 + 113 x 3->2; 213 on pc:
106 x 2->3 + 107 x 3->2 - counts and their placement within the allowed
region vary with emulator timing), and therefore in total line count/bytes. Every other boot-contract line is
identical.

Abridged `q35` serial capture (`/tmp/m9-serial-q35.log`; **225
`ALPHEX_PREEMPT` + `ALPHEX_CR3_SWITCH` pairs are interleaved in three blocks
inside the allowed region after the `seq=32` return and before the `seq=52`
entry — raw lines 102..103 (1 pair), 137..582 (223 pairs) and 590..591 (1
pair) — and are represented by omission lines below; all 173 other lines are
shown in order**):

```text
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
ALPHEX_ELF_LOAD pid=2 entry=0x200000 segments=2 bytes=2140 cr3=0x135000
ALPHEX_ELF_LOAD pid=3 entry=0x200000 segments=2 bytes=1807 cr3=0x14b000
ALPHEX_KSTACK_LOAD pid=2 sp0=0x1b5120
ALPHEX_KSTACK_LOAD pid=3 sp0=0x1bb120
ALPHEX_WX_PAGING active=1
ALPHEX_ELF_ENTER pid=2
ALPHEX_CR3_SWITCH pid=2 cr3=0x135000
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
ALPHEX_CR3_SWITCH pid=3 cr3=0x14b000
ALPHEX_USER_SYSCALL seq=16 nr=2 cpl=3
ALPHEX_P3_A
ALPHEX_SYSCALL_RETURN seq=16 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=17 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=17 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield
ALPHEX_CR3_SWITCH pid=2 cr3=0x135000
ALPHEX_USER_SYSCALL seq=18 nr=2 cpl=3
ALPHEX_P2_B
ALPHEX_SYSCALL_RETURN seq=18 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=19 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=19 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x14b000
ALPHEX_USER_SYSCALL seq=20 nr=2 cpl=3
ALPHEX_P3_B
ALPHEX_SYSCALL_RETURN seq=20 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=21 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=21 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield
ALPHEX_CR3_SWITCH pid=2 cr3=0x135000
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
    ... 1 preemption pairs omitted (raw lines 102..103: 1 x 2->3, 0 x 3->2) ...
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
    ... 223 preemption pairs omitted (raw lines 137..582: 111 x 2->3, 112 x 3->2) ...
ALPHEX_USER_SYSCALL seq=48 nr=2 cpl=3
ALPHEX_P2_SPIN
ALPHEX_SYSCALL_RETURN seq=48 nr=2 ret=15
ALPHEX_USER_SYSCALL seq=49 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=49 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x14b000
    ... 1 preemption pairs omitted (raw lines 590..591: 0 x 2->3, 1 x 3->2) ...
ALPHEX_USER_SYSCALL seq=50 nr=9 cpl=3
ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait
ALPHEX_CR3_SWITCH pid=3 cr3=0x14b000
ALPHEX_SCHED_SWITCH from=3 to=2 reason=timeout
ALPHEX_CR3_SWITCH pid=2 cr3=0x135000
ALPHEX_WAIT_TIMEOUT waiter=2 child=3
ALPHEX_SYSCALL_RETURN seq=50 nr=9 ret=-110
ALPHEX_USER_SYSCALL seq=51 nr=2 cpl=3
ALPHEX_P2_TIMEOUT_OK
ALPHEX_SYSCALL_RETURN seq=51 nr=2 ret=21
ALPHEX_USER_SYSCALL seq=52 nr=9 cpl=3
ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait
ALPHEX_CR3_SWITCH pid=3 cr3=0x14b000
ALPHEX_USER_SYSCALL seq=53 nr=2 cpl=3
ALPHEX_P3_SPIN
ALPHEX_SYSCALL_RETURN seq=53 nr=2 ret=15
ALPHEX_USER_SYSCALL seq=54 nr=7 cpl=3
ALPHEX_PROCESS_EXIT pid=3 code=0
ALPHEX_USER_EXIT code=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=exit
ALPHEX_CR3_SWITCH pid=2 cr3=0x135000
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
```

`alphex-boot-check` on the M9 image and both captured logs:

```text
$ /tmp/alphex-boot-check kernel/alphex-boot/build/alphex-kernel.elf /tmp/m9-serial-q35.log
...
[PASS] bss-page-tables-and-bootstrap-stack: .bss addr=0x12e000 size=0xce270 NOBITS=true; pml4=0x12e000 pdpt=0x12f000 pd=0x130000 (4KiB aligned, 12KiB); stack=kstack 0x131000..0x135000 (0x4000 bytes)
[PASS] bss-heap-region: alphex_heap=0x1bc000 size=0x40000 (4KiB aligned=true, inside .bss=true, min 256KiB=true)
[PASS] boot-log-markers-embedded: all 49 markers present
summary: 12/12 checks passed
[PASS] serial-log: magic=0x2badb002 mbi=0x10000 boot_ok=true regions=2 usable_kib=130555 heap_kib=256 reused=2 timer_ticks=3 breakpoint_recovered=true user_mode=true user_payload=true user_exit=0 abi_syscalls=56 elf_entry=0x200000 elf_segments=2 elf_bytes=2140 elf_payload=true process_exits=3 elf_processes=2 sched_switches=9 cr3_switches=9 wx_paging=true policy_denies=1 preempt_switches=225 frame_reclaims=2 wait_ok=true kstack_loads=2 syscall_msr_lstar=0x100146 acpi_ok=true acpi_tables=5 acpi_cpus=1 ipc_sends=1 ipc_recvs=1 wait_timeouts=1
```

For the `pc` log the serial summary reports `usable_kib=130559`,
`preempt_switches=213`, `acpi_tables=4`, with every other field identical.
The checker validates:

- the M9 boot prefix (`ALPHEX_SYSCALL_MSR_OK lstar=0x<hex>` non-zero,
  `ALPHEX_BOOT` with magic `0x2badb002`, memory map, heap,
  `ALPHEX_POLICY_OK tasks=3 rules=36 max_user_pages=512`,
  `ALPHEX_RAMFS_OK files=0 handles=0`, `ALPHEX_ACPI_OK` with `rev<=2`,
  non-zero tables/lapic/cpus, breakpoint recovery, timer ticks >= 3,
  `ALPHEX_BOOT_OK`, `ALPHEX_USER_ENTER`);
- the exact 56-syscall trace (`seq=1..=56`; seq 8/54/56 have no return line;
  seq 52's return is deferred after `WAIT_OK`), including `cpl=3` on every
  entry, expected `(seq, nr, ret)` values, fast-path `getpid` on PID 1/2/3,
  IPC send/receive records, capability values, mmap `3145728` / RWX `-22` /
  munmap `0`, wait timeout `-110` and deferred wait success `0`;
- two ELF loads (`pid=2` entry `0x200000`, `bytes=2140`, CR3 `0x135000`;
  `pid=3` entry `0x200000`, `bytes=1807`, CR3 `0x14b000`), two distinct
  `KSTACK_LOAD` `sp0` values (`0x1b5120`/`0x1bb120`), `WX_PAGING active=1`,
  `ELF_ENTER pid=2`, nine `SCHED_SWITCH` records (two yields and a yield
  around the timeout wait, `wait` 2->3, `timeout` 3->2, `wait` 2->3, `exit`
  3->2) and nine non-preempt `CR3_SWITCH` records (initial `ELF_ENTER` plus
  eight switches);
- one policy denial `(2,16)` at seq 32, timing-dependent preemption pairs
  only after the seq 32 return and before the seq 52 entry (each pair
  `ALPHEX_PREEMPT` immediately followed by a matching `ALPHEX_CR3_SWITCH`,
  both directions present, at least two pairs);
- `ALPHEX_WAIT_TIMEOUT waiter=2 child=3`, `WAIT_OK waiter=2 child=3 status=0`,
  frame reclaims `(3,22,22)` and `(2,22,44)`, three
  `ALPHEX_PROCESS_EXIT`/`ALPHEX_USER_EXIT code=0` records in `1,3,2` order,
  all marker payloads (`ALPHEX_P2_A/B/C`, `ALPHEX_P3_A/B/C`, RAMFS, SPIN,
  `ALPHEX_P2_TIMEOUT_OK`, `ALPHEX_P2_WAIT_OK`, etc.), and final
  `ALPHEX_SCHED_IDLE` with no trailing non-empty lines;
- rejection of tampered logs (tested by the 42 boot-check unit tests).

### M9 limits (verified vs not verified)

- **Verified in emulation (QEMU 8.2.2 + GRUB2 Multiboot1, q35 and pc, TCG):**
  the boot prefix above, ACPI RSDP/RSDT/XSDT/MADT parsing on both machine
  types, `syscall`/`sysret` fast path for `getpid` from PID 1/2/3, IPC
  send/receive and capability query/grant/revoke/regrant including PID 3's
  `EPERM` denial, eager `mmap` (zero-filled, writable)/RWX rejection/`munmap`
  frame return, `wait` timeout expiry `-110` followed by blocking wait
  completion, policy denial `(2,16)` arming timer preemption between PID 2 and
  PID 3, frame reclamation, and `ALPHEX_SCHED_IDLE`.
- **Not verified / not implemented:** physical x86_64 hardware, UEFI/ACPI
  handoff on real firmware, KVM acceleration (not available; TCG only), SMP/AP
  startup, IOAPIC/LAPIC/APIC-timer programming (ACPI values are logged only),
  general-purpose preemptive scheduling (preemption remains armed only by the
  built-in PID 2 `munmap` denial and round-robins PID 2/PID 3), demand
  paging/COW/`brk`, more than 16 anonymous `mmap` pages or mappings outside
  `[0x300000, 0x310000)`, buffer-carrying syscalls through `syscall` (only
  zero-argument `getpid` uses the fast path; no `FMASK`-clear/restore test
  for arbitrary user flags beyond the traced path), I/O privilege isolation
  tests, malformed-syscall/ELF fuzzing, bad-pointer race testing, physical
  NIC/storage drivers, persistent filesystem wired to the kernel, Linux /
  Windows / Android / macOS binary execution (only static embedded ELFs and
  host-side foreign-exec models exist), NMI/RTC interrupts, timezone/NTP, and
  formal side-channel/kernel security audits. This is an internal test
  record, not a certification.


## M8 boot record (historical: kernel policy, RAMFS, waits, preemption, per-process stacks)

*Historical record only: the current `alphex-boot-check` accepts the M9 log format and rejects M8 logs.*

### Artifacts

| Artifact | SHA-256 |
|---|---|
| `kernel/alphex-boot/build/alphex-kernel.elf` (1067264 bytes, M8 + RTC) | `a3ce4ff9c2f605ca5d030a70c0dbeba7b03d18e95377de16602aa9261df2d3d7` |
| `kernel/alphex-boot/build/user-hello.elf` (9008 bytes, PID 2 ELF) | `3188c16ef65c2177991ff934c07fa529a3a0d294086592f7bce883777462de1e` |
| `kernel/alphex-boot/build/user-second.elf` (8944 bytes, PID 3 ELF) | `2bb2bc2b0e4a6a7762d4ef3ca54e7598da4700b64491310a385607ca101e8e5d` |
| `/tmp/alphex.iso` (3895296 bytes, GRUB2 Multiboot1 ISO built in `/tmp`) | `c9f75ea4d10604f4cec962790a55c99c64556fc2e0d977c802799c8675a418ce` |
| `/tmp/m8-serial-q35.log` (29955 bytes, 918 lines) | `cb644f4afe07284ac0d653325e28ddbfe64024c817222ef4beec1206c5311332` |
| `/tmp/m8-serial-pc.log` (43395 bytes, 1338 lines) | `7df30cc2d144d6c2685403de98a1592dca95dbb6519cc01784bd1f5c7110b92e` |

Kernel build:

```bash
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  bash kernel/alphex-boot/build.sh
```

This builds `user-hello.elf`, `user-second.elf`, `libalphex_abi.rlib`,
`libalphex_kernel.rlib`, `libalphex_kernel_core.rlib`,
`libalphex_ramfs.rlib`, `libalphex_rtc.rlib`, and `alphex-kernel.elf` in
`kernel/alphex-boot/build/`
with the direct toolchain and no external crates. `.bss` spans
`0x127000..0x1f8270` (heap at `0x1b8000`, 96-frame pool at `0x12e000`),
ending below the 2 MiB boundary used for the supervisor kernel mapping. The
image contains three static 32 KiB ring-0 stacks (`SYSCALL_STACK`,
`KSTACK_P2`, `KSTACK_P3`); the two ELF stack tops load as `0x1afd80`
(PID 2) and `0x1b7d80` (PID 3) in this build. Two M8 boot fixes are visible
in the image: `_start` explicitly zeroes `.bss` and `.ubss`, and the user ELF
stack top is `USER_REGION_END - 8` for System V AMD64 `RSP % 16 == 8`
alignment.

### Environment

The host did not have `qemu-system-x86_64`, `grub-mkrescue`, or `xorriso`
installed as system packages. Ubuntu 24.04 (noble) packages were downloaded
with `apt-get download` into `/tmp/qemu-debs` and unpacked with `dpkg-deb -x`
into `/tmp/qemu-root` only (ephemeral, not system-installed):

- QEMU 8.2.2 (`1:8.2.2+ds-0ubuntu1.20`): `qemu-system-x86`,
  `qemu-system-common`, `qemu-system-data`
- firmware/ROMs: `seabios`, `ipxe-qemu` (ROMs copied into
  `/tmp/qemu-root/usr/share/qemu`)
- GRUB/ISO tools: `grub-common`, `grub-pc-bin`, `xorriso`, `mtools`
- shared libraries: `libfdt1`, `libpmem1`, `libnuma1`, `librdmacm1t64`,
  `libibverbs1`, `libslirp0`, `liburing2`, `libfuse3-3`, `libaio1t64`,
  `libefivar1t64`, `libefiboot1t64`, `libisofs6t64`, `libisoburn1t64`,
  `libburn4t64`, `libndctl6`, `libdaxctl1`, `libnl-route-3-200`

Bootable ISO (created in `/tmp/alphex-iso` + `/tmp/alphex.iso`, not
committed):

```text
/boot/alphex-kernel.elf
/boot/grub/grub.cfg:
    set timeout=0
    set default=0
    menuentry "Alphex OS" {
        multiboot /boot/alphex-kernel.elf
        boot
    }
```

```bash
R=/tmp/qemu-root
export LD_LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu:$R/usr/lib:$R/lib/x86_64-linux-gnu
export PATH=$R/usr/bin:$PATH
grub-mkrescue -d $R/usr/lib/grub/i386-pc --locales="" --themes="" --fonts="" \
  --modules="biosdisk iso9660 part_msdos multiboot normal configfile" \
  -o /tmp/alphex.iso /tmp/alphex-iso
```

### Commands and observed results

```bash
R=/tmp/qemu-root
export LD_LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu:$R/usr/lib:$R/lib/x86_64-linux-gnu
export QEMU_MODULE_DIR=$R/usr/lib/x86_64-linux-gnu/qemu
timeout 20 $R/usr/bin/qemu-system-x86_64 -L $R/usr/share/qemu \
  -machine q35 -cdrom /tmp/alphex.iso -boot d \
  -serial file:/tmp/m8-serial-q35.log -display none -no-reboot -m 128M
```

The same ISO was booted with `-machine pc` (`/tmp/m8-serial-pc.log`). Both
runs were stopped by the external `timeout 20` after the kernel halted with
interrupts disabled at `ALPHEX_SCHED_IDLE` (exit status 124, expected). The
two logs differ in `usable_kib=130555` (`q35`) vs `130559` (`pc`), in the
number of timer-preemption pairs (391 vs 601 in the final re-run,
timing-dependent), and therefore in total line count/bytes. Every other
boot-contract line is identical.

Abridged `q35` serial capture (`/tmp/m8-serial-q35.log`; **391
`ALPHEX_PREEMPT` + `ALPHEX_CR3_SWITCH` pairs are interleaved throughout the
region between the `seq=27` return (line 88) and the `seq=39` entry (line 900)
— raw lines 89..896 contain the pairs mixed with the seq=28..38 lines — and
are omitted below; all 136 other lines are shown in order**):

```text
ALPHEX_BOOT magic=0x2badb002 mbi=0x10000
ALPHEX_MEMORY_MAP regions=2 usable_kib=130555
ALPHEX_HEAP_OK heap_kib=256 reused=2
ALPHEX_POLICY_OK tasks=3 rules=24 max_user_pages=512
ALPHEX_RAMFS_OK files=0 handles=0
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
ALPHEX_ELF_LOAD pid=2 entry=0x200000 segments=2 bytes=1673 cr3=0x12e000
ALPHEX_ELF_LOAD pid=3 entry=0x200000 segments=2 bytes=1167 cr3=0x144000
ALPHEX_KSTACK_LOAD pid=2 sp0=0x1afd80
ALPHEX_KSTACK_LOAD pid=3 sp0=0x1b7d80
ALPHEX_WX_PAGING active=1
ALPHEX_ELF_ENTER pid=2
ALPHEX_CR3_SWITCH pid=2 cr3=0x12e000
ALPHEX_USER_SYSCALL seq=9 nr=2 cpl=3
ALPHEX_P2_A
ALPHEX_SYSCALL_RETURN seq=9 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=10 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=10 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x144000
ALPHEX_USER_SYSCALL seq=11 nr=2 cpl=3
ALPHEX_P3_A
ALPHEX_SYSCALL_RETURN seq=11 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=12 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=12 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield
ALPHEX_CR3_SWITCH pid=2 cr3=0x12e000
ALPHEX_USER_SYSCALL seq=13 nr=2 cpl=3
ALPHEX_P2_B
ALPHEX_SYSCALL_RETURN seq=13 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=14 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=14 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x144000
ALPHEX_USER_SYSCALL seq=15 nr=2 cpl=3
ALPHEX_P3_B
ALPHEX_SYSCALL_RETURN seq=15 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=16 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=16 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=yield
ALPHEX_CR3_SWITCH pid=2 cr3=0x12e000
ALPHEX_USER_SYSCALL seq=17 nr=2 cpl=3
ALPHEX_P2_C
ALPHEX_SYSCALL_RETURN seq=17 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=18 nr=6 cpl=3
ALPHEX_SYSCALL_RETURN seq=18 nr=6 ret=2
ALPHEX_USER_SYSCALL seq=19 nr=3 cpl=3
ALPHEX_SYSCALL_RETURN seq=19 nr=3 ret=3
ALPHEX_USER_SYSCALL seq=20 nr=2 cpl=3
ALPHEX_SYSCALL_RETURN seq=20 nr=2 ret=18
ALPHEX_USER_SYSCALL seq=21 nr=3 cpl=3
ALPHEX_SYSCALL_RETURN seq=21 nr=3 ret=4
ALPHEX_USER_SYSCALL seq=22 nr=5 cpl=3
ALPHEX_SYSCALL_RETURN seq=22 nr=5 ret=0
ALPHEX_USER_SYSCALL seq=23 nr=1 cpl=3
ALPHEX_SYSCALL_RETURN seq=23 nr=1 ret=18
ALPHEX_USER_SYSCALL seq=24 nr=4 cpl=3
ALPHEX_SYSCALL_RETURN seq=24 nr=4 ret=0
ALPHEX_USER_SYSCALL seq=25 nr=4 cpl=3
ALPHEX_SYSCALL_RETURN seq=25 nr=4 ret=0
ALPHEX_USER_SYSCALL seq=26 nr=2 cpl=3
ALPHEX_P2_FS_OK
ALPHEX_SYSCALL_RETURN seq=26 nr=2 ret=16
ALPHEX_USER_SYSCALL seq=27 nr=16 cpl=3
ALPHEX_POLICY_DENY pid=2 nr=16
ALPHEX_SYSCALL_RETURN seq=27 nr=16 ret=-1
# --- 391 ALPHEX_PREEMPT / ALPHEX_CR3_SWITCH pairs are omitted from this region ---
# q35: 117 x "PREEMPT from=2 to=3", 118 x "PREEMPT from=3 to=2"; each pair
# logs "ALPHEX_PREEMPT ..." immediately followed by the switched-to
# "ALPHEX_CR3_SWITCH pid=<b> cr3=0x<hex>". In the raw log they are interleaved
# with the seq=28..38 lines below, all after seq=27's return line and before
# seq=39's entry line.
ALPHEX_USER_SYSCALL seq=28 nr=2 cpl=3
ALPHEX_P3_C
ALPHEX_SYSCALL_RETURN seq=28 nr=2 ret=12
ALPHEX_USER_SYSCALL seq=29 nr=6 cpl=3
ALPHEX_SYSCALL_RETURN seq=29 nr=6 ret=3
ALPHEX_USER_SYSCALL seq=30 nr=3 cpl=3
ALPHEX_SYSCALL_RETURN seq=30 nr=3 ret=3
ALPHEX_USER_SYSCALL seq=31 nr=2 cpl=3
ALPHEX_SYSCALL_RETURN seq=31 nr=2 ret=13
ALPHEX_USER_SYSCALL seq=32 nr=5 cpl=3
ALPHEX_SYSCALL_RETURN seq=32 nr=5 ret=0
ALPHEX_USER_SYSCALL seq=33 nr=4 cpl=3
ALPHEX_SYSCALL_RETURN seq=33 nr=4 ret=0
ALPHEX_USER_SYSCALL seq=34 nr=2 cpl=3
ALPHEX_P3_FS_OK
ALPHEX_SYSCALL_RETURN seq=34 nr=2 ret=16
ALPHEX_USER_SYSCALL seq=35 nr=16 cpl=3
ALPHEX_POLICY_DENY pid=3 nr=16
ALPHEX_SYSCALL_RETURN seq=35 nr=16 ret=-1
ALPHEX_USER_SYSCALL seq=36 nr=2 cpl=3
ALPHEX_P2_SPIN
ALPHEX_SYSCALL_RETURN seq=36 nr=2 ret=15
ALPHEX_USER_SYSCALL seq=37 nr=8 cpl=3
ALPHEX_SYSCALL_RETURN seq=37 nr=8 ret=0
ALPHEX_SCHED_SWITCH from=2 to=3 reason=yield
ALPHEX_CR3_SWITCH pid=3 cr3=0x144000
ALPHEX_USER_SYSCALL seq=38 nr=9 cpl=3
ALPHEX_SCHED_SWITCH from=2 to=3 reason=wait
ALPHEX_CR3_SWITCH pid=3 cr3=0x144000
ALPHEX_USER_SYSCALL seq=39 nr=2 cpl=3
ALPHEX_P3_SPIN
ALPHEX_SYSCALL_RETURN seq=39 nr=2 ret=15
ALPHEX_USER_SYSCALL seq=40 nr=7 cpl=3
ALPHEX_PROCESS_EXIT pid=3 code=0
ALPHEX_USER_EXIT code=0
ALPHEX_SCHED_SWITCH from=3 to=2 reason=exit
ALPHEX_CR3_SWITCH pid=2 cr3=0x12e000
ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22
ALPHEX_WAIT_OK waiter=2 child=3 status=0
ALPHEX_SYSCALL_RETURN seq=38 nr=9 ret=0
ALPHEX_USER_SYSCALL seq=41 nr=2 cpl=3
ALPHEX_P2_WAIT_OK
ALPHEX_SYSCALL_RETURN seq=41 nr=2 ret=18
ALPHEX_USER_SYSCALL seq=42 nr=7 cpl=3
ALPHEX_PROCESS_EXIT pid=2 code=0
ALPHEX_USER_EXIT code=0
ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=44
ALPHEX_SCHED_IDLE
```

The `#` summary lines above are documentation annotations, not serial output.
In the raw `q35` log, lines 89..896 hold the 391 preemption pairs interleaved
with the seq=28..38 lines; the capture has 918 lines in total. The `pc`
capture has 1338 lines with 601 pairs (300 × 2→3, 301 × 3→2), also spanning
lines 89..1316 with seq=28..38 in between.

What the log shows:

- Boot stub explicitly zeroed `.bss`/`.ubss` and enabled PAE, SSE, `EFER.LME`,
  `EFER.NXE` and paging; M3 checks (memory map, 256 KiB heap self-test, `int3`
  recovery, PIC/PIT 3 ticks) passed. The M8 boot prefix parsed the Blood kernel
  policy from `BOOT_KERNEL_POLICY` (`tasks=3 rules=24 max_user_pages=512`) and
  initialized the empty static RAMFS (`files=0 handles=0`). The kernel then
read and decoded the MC146818-compatible CMOS RTC once (bounded
update-in-progress wait, up to four retries, optional century register with a
2000-based fallback via the safe `no_std` `alphex-rtc` crate); boot fails
closed with `ALPHEX_KERNEL_PANIC` if no valid date-time can be produced, so
the successful boot exercised the CMOS read/decode path.
- The built-in PID 1 ring-3 self-test ran on the boot page tables (8 syscalls
  at `CPL=3`, including `ALPHEX_USER_MODE`, the `EFAULT`/`EINVAL`/`ENOSYS`
  error checks, and `exit(0)`).
- On PID 1 exit 0 the kernel parsed the two embedded static `ET_EXEC` ELFs,
  built a separate address space for each from the static 96-frame 4 KiB pool
  (PML4 `0x12e000` for PID 2, `0x144000` for PID 3), validated W^X and mapped
  4 KiB pages with NX (`code` RX, `rodata` R+NX, 16-page stack RW+NX), loaded
  distinct 32 KiB kernel stacks (`sp0=0x1afd80`, `sp0=0x1b7d80`), and logged
  both `ALPHEX_ELF_LOAD` records (2 segments, 1673/1167 file bytes, entry
  `0x200000`), `ALPHEX_WX_PAGING active=1`, `ALPHEX_ELF_ENTER pid=2`, and the
  initial `ALPHEX_CR3_SWITCH`.
- PID 2 and PID 3 interleaved `A`/`B`/`C` writes and cooperative `yield`
  switches (`seq=9..17`, `getpid` 2/3 at `seq=18`/`seq=29`). PID 2 then
  exercised the RAMFS syscall backend: `open("/hello.txt", 14)` → fd 3
  (`seq=19`), `write(fd 3, 18)` → 18 (`seq=20`), read-only `open` → fd 4
  (`seq=21`), `stat(fd 4)` → 0 (validated 32-byte native record: version 1,
  kind 1, size 18, zero reserved fields) (`seq=22`), `read(fd 4, 18)` → 18
  matching `ALPHEX_RAMFS_DATA\n` (`seq=23`), `close(4)`/`close(3)` → 0
  (`seq=24..25`), and `write("ALPHEX_P2_FS_OK\n")` → 16 (`seq=26`).
- `seq=27` called `munmap(0x200000, 4096)`: decode and memory validation
  passed, then the boot kernel policy denied PID 2 syscall 16
  (`ALPHEX_POLICY_DENY pid=2 nr=16`) with result -1. This armed timer
  preemption. PID 2 entered its busy spin; the PIT IRQ0 handler preempted
  between PID 2 and PID 3 for 391 logged pairs on `q35` (601 on `pc`), each
  `ALPHEX_PREEMPT ...` followed immediately by `ALPHEX_CR3_SWITCH`, in both
  directions, only within the interval between the `seq=27` return and the
  `seq=39` entry. PID 3 concurrently ran `seq=28..35`: `P3_C`, `getpid` → 3,
  `open("/p3.txt", 14)` → fd 3, `write` 13 bytes, `stat` → 0 (kind 1, size
  13), `close` → 0, `write("ALPHEX_P3_FS_OK\n")` → 16, and its own
  policy-denied `munmap` (`seq=35`: `ALPHEX_POLICY_DENY pid=3 nr=16`, ret -1).
- Both processes completed their spins and logged `P2_SPIN`/`P3_SPIN` despite
  preemption. PID 2 yielded (`seq=37`), then called `wait(3, 1000)` (`seq=38`):
  the scheduler saved PID 2's frame with `rax=0`, marked it `Waiting`, and
  switched 2→3 with `reason=wait` without emitting the return line yet. PID 3
  wrote `P3_SPIN` (`seq=39`, ret 15), exited 0 (`seq=40`), and the scheduler
  switched 3→2 (`reason=exit`), reclaimed PID 3's 22 frames
  (`ALPHEX_FRAME_RECLAIM pid=3 frames=22 free=22`), marked it `Reaped`, logged
  `ALPHEX_WAIT_OK waiter=2 child=3 status=0`, emitted the deferred
  `ALPHEX_SYSCALL_RETURN seq=38 nr=9 ret=0`, and resumed PID 2.
- PID 2 wrote `ALPHEX_P2_WAIT_OK` (`seq=41`, ret 18), exited 0 (`seq=42`), and
  with no `Ready` peer left the kernel reclaimed its 22 frames
  (`ALPHEX_FRAME_RECLAIM pid=2 frames=22 free=44`), marked it `Reaped`, logged
  `ALPHEX_SCHED_IDLE`, and halted with interrupts disabled.

### Static + log verification

`crates/alphex-boot-check` (41 unit tests, `-D warnings` clean) was rebuilt
with the direct `rustc` and run against the captured real M8 logs:

```bash
/tmp/alphex-boot-check-m8 kernel/alphex-boot/build/alphex-kernel.elf /tmp/m8-serial-q35.log
/tmp/alphex-boot-check-m8 kernel/alphex-boot/build/alphex-kernel.elf /tmp/m8-serial-pc.log
```

Result for both captures: **12/12 image checks passed** (ELF64 EXEC with 5
loadable segments, W^X, load addresses above 1 MiB, entry in executable
segment, Multiboot1 header/checksum/flags, long-mode stub symbols/encodings,
.bss` page-table/stack/heap layout (NOBITS `.bss` containing the 12 KiB
4 KiB-aligned page tables, the bootstrap stack and the 256 KiB 4 KiB-aligned
`alphex_heap`), all 42 embedded markers) and `[PASS] serial-log`:

```text
q35: magic=0x2badb002 mbi=0x10000 boot_ok=true regions=2 usable_kib=130555
     heap_kib=256 reused=2 timer_ticks=3 breakpoint_recovered=true
     user_mode=true user_payload=true user_exit=0 abi_syscalls=42
     elf_entry=0x200000 elf_segments=2 elf_bytes=1673 elf_payload=true
     process_exits=3 elf_processes=2 sched_switches=7 cr3_switches=7
     wx_paging=true policy_denies=2 preempt_switches=391 frame_reclaims=2
     wait_ok=true kstack_loads=2
pc:  same except usable_kib=130559 and preempt_switches=601
```

The checker validates the exact 42-syscall trace (seq 1..42; seq 8/40/42 have
no return line; seq 38's return is deferred until after `WAIT_OK`), all 42
embedded markers, three `ProcessExit`/`UserExit` records all code 0
(`(1,0)`, `(3,0)`, `(2,0)`), two ELF loads with distinct 4 KiB-aligned
non-zero CR3s, two `KSTACK_LOAD` records with aligned distinct non-zero `sp0`,
seven `SCHED_SWITCH` records (five yields, wait 2→3, exit 3→2), eight
non-preempt CR3 switches (initial ELF entry plus the seven scheduler
switches), policy denies at `(pid=2, nr=16)` and `(pid=3, nr=16)`, frame
reclaims `(pid=3, frames=22, free=22)` and `(pid=2, frames=22, free=44)`,
`WAIT_OK` before the deferred `seq=38` return, preemption pairs only between
the `seq=27` return and `seq=39` entry (each pair consecutive
`PREEMPT`+`CR3_SWITCH`, at least two pairs, both directions; the exact count
is timing-dependent and reported as `preempt_switches`), and rejects trailing
or unexpected lines after `ALPHEX_SCHED_IDLE`, denies, panics, exceptions, or
load failures.

## Historical record: M7 image (per-process page tables, cooperative scheduling)

M7 artifacts: kernel `build/alphex-kernel.elf` 960288 bytes SHA-256
`762e3ee23493074f3488a200342b8eade359606209ce08fa64ebc380d88c5cc6`;
`user-hello.elf` 8768 bytes SHA-256
`f8b88a7edac0732091613fb1c833f1644e5ae233c5b523b5d83d8704cecba30b`;
`user-second.elf` 8768 bytes SHA-256
`5039aa085b981e90ced1b22f273551ced2789896c6739565c57483f23c06cafe`;
ISO 3786752 bytes SHA-256
`87f9a342301fa62fa0cee030ec6effa49c5127eee2c6d31f4b645c73706c9f01`;
q35 log 2756 bytes SHA-256
`bbe8f7a68b347e51c71415507570d363a200c1a811b5ef019180dd22781c884b`;
pc log 2756 bytes SHA-256
`f4b60c4a4aa0467ec8020f94124229c30bc07b71e5d4dd5dbd0855101fdd7cd5`.

The M7 log had 22 syscalls, 2 ELF loads, 3 exits, 5 cooperative scheduler
switches, 5 CR3 switches, and `ALPHEX_SCHED_IDLE` with no preemption, RAMFS,
wait/reap, or policy markers; the M7 checker reported 12/12 image checks and
30 tests. M7 limits: cooperative scheduling only, frames never freed/reused,
shared TSS syscall stack, no kernel policy enforcement or RAMFS syscalls.

## Historical record: M6 image (embedded ELF, sequential PID 1 -> PID 2)

M6 artifacts: kernel `build/alphex-kernel.elf` 946408 bytes SHA-256
`030465ae8205bab88464b5bcf7cede047f10b126876a2ab401913f1f6c831a5e`;
`user-hello.elf` 8752 bytes SHA-256
`8ba4b00bc7f5a451937f5890627b98f6262f836ff04144bc3440b99d98a666de`;
ISO 3774464 bytes SHA-256
`24a8a5e5293e9ccc240438f847ac89097468a16b094295e4bb67bd51550aa08d`;
q35 log 1249 bytes SHA-256
`1d2e6e7e921f70bb02a72f09e71570c8393d677c926345e3bca01d601611a7f5`;
pc log 1249 bytes SHA-256
`64cf9567763d99b2d3c6f631ca756483a7f68a745e4fb75a87a536d6e555ef42`.

The M6 serial log contained the same boot header and PID 1 sequence 1..8,
followed by `ALPHEX_ELF_LOAD pid=2 entry=0x200000 segments=2 bytes=183`,
`ALPHEX_ELF_ENTER pid=2`, the ELF's `write` (`ALPHEX_ELF_PROCESS`, 19 bytes),
`getpid` returning 2, and `exit(0)` with `ALPHEX_SCHED_IDLE` absent (the
kernel halted immediately after PID 2 exit). The M6 checker reported 12/12
image checks and 11 syscalls, 2 exits, 20 markers. M6 limits: both processes
shared one coarse writable 2 MiB user page (PD[1]); no scheduler, no
per-process page tables, no runtime NX/W^X.

## Historical record: M5 image (ABI v1 dispatcher)

The M5 image (SHA-256
`d231c291339b7027aa2c0f5d70f5da2c3f0ae322f98fa7d25b87dd6daa9ea02f`,
919216 bytes) was booted through GRUB2 Multiboot1 on QEMU 8.2.2 (`q35` and
`pc`, TCG). Its serial logs (`/tmp/m5-serial-q35.log` 866 bytes SHA-256
`8e4634683fb844563234adf01cd524c13a44350ca0fcc680f50293cc3c3d200d`,
`/tmp/m5-serial-pc.log` SHA-256
`bcbcef4a35f94b3bdf8e2c9a3d24351874f689a50ade61a93621eec5d512d86f`)
showed the same M3 lines, the 8-syscall PID 1 ABI trace (write/getpid/clock/
debug_log/EFAULT/EINVAL/ENOSYS/exit), and `ALPHEX_USER_EXIT code=0`. There was
no second process or embedded ELF; the M6/M7/M8 checker rejects M5 logs.

## Historical record: M4 image

The M4 image (SHA-256
`e107b2f76edac0b7b04719b46d2427b606b5a828fb04fbf97c9c008aed13a822`,
882192 bytes) was booted on QEMU 8.2.2 (`q35` and `pc`, TCG) and produced
`ALPHEX_USER_ENTER`, `ALPHEX_USER_SYSCALL nr=1 cpl=3`, `ALPHEX_USER_MODE`,
`ALPHEX_USER_SYSCALL nr=2 cpl=3`, and `ALPHEX_USER_EXIT code=0` with only the
two test syscalls `write`/`exit`. That evidence does not cover the M5/M6/M7/M8
ABI dispatcher or ELF processes.

## Historical record: M3 image

The M3 image (SHA-256
`b7f51a15db6859ac40fcc6c413309305e8e3ede7b2de6c3f48d873aff64a0144`,
877520 bytes) was booted through GRUB2 Multiboot1 on QEMU 8.2.2 (`q35` and
`pc`, TCG) and produced `ALPHEX_MEMORY_MAP`, `ALPHEX_HEAP_OK`,
`ALPHEX_BREAKPOINT_RECOVERED`, `ALPHEX_TIMER_OK ticks=3`, and
`ALPHEX_BOOT_OK` (then entered the idle `hlt` loop).

## Historical record: M2 image

The M2 image (SHA-256
`90237775c8973b1450f1f6ff3dcae585f0ef39a608c1f7ed7516fc47ad4de5b6`,
10456 bytes) was booted through GRUB2 Multiboot1 on QEMU 8.2.2 (`q35` and
`pc`, TCG) and produced:

```text
ALPHEX_BOOT magic=0x2badb002 mbi=0x10000
ALPHEX_BOOT_OK
```

At that time `crates/alphex-boot-check` had 15 tests and reported 11/11 image
checks plus the serial log.

## Notes and limits

- **Direct QEMU `-kernel` with the ELF64 image does not work** with QEMU
  8.2.2: its built-in multiboot loader rejects ELF64 images with
  `Cannot load x86-64 image, give a 32bit one.` The GRUB2 ISO path above is a
  real Multiboot1 boot and was used.
- The ISO, extracted QEMU/GRUB binaries, and serial logs live in `/tmp` and
  are not committed; they can be regenerated with the commands above (the
  packages require network access to download).
- **Not tested / not implemented (M8):** physical x86_64 hardware, other
  BIOS/firmware (UEFI), ACPI, KVM acceleration, SMP, exception handlers other
  than the `#BP` probe (others log and halt), ring-3 I/O permission
  enforcement tests, malformed-syscall/ELF fuzzing, adversarial cross-process
  memory isolation, bad-pointer races across CR3 switches, demand paging or
  copy-on-write, page-fault-driven `brk`/`mmap`, `syscall`/`sysret` MSR entry,
  drivers, persistent filesystem storage, IPC/capability/mmap backends,
  realtime clock, Linux/Windows/Android/macOS binary execution, and general
  always-on preemption of arbitrary tasks.
- **M8 limits:** timer preemption is armed only by the built-in PID 2
  policy-denied `munmap` and round-robins only PID 2/PID 3; PID 1 still runs
  on the coarse boot 2 MiB user page with the initial `SYSCALL_STACK`;
  per-process 32 KiB kernel stacks exist only for PID 2/PID 3; only two
  embedded static ELFs are loaded from a fixed 96-frame pool (max 32 frames
  per process, although used frames are now freed/reused and reclaimed); the
  RAMFS is a volatile 16-file/128-byte-path/4096-byte-file/16-handle fixed
  store backing per-process fds 3..7 with no permissions/timestamps/symlinks;
  blocking `wait` does not enforce timeout expiry after blocking and tracks one
  waiter; `max_user_pages` is parsed/logged but mappings remain the fixed
  512-page `2..4 MiB` window; boot policy default-denies `ipc_*`/`cap_*`/
  `mmap`/`munmap` before their `ENOSYS` dispatch stubs.
