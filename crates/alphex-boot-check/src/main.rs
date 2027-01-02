//! Command-line front end for `alphex-boot-check`.

use std::env;
use std::fs;
use std::process::ExitCode;

use alphex_boot_check::{inspect, verify_serial_output};

const USAGE: &str = "\
alphex-boot-check - verify an Alphex OS Multiboot1 kernel image

USAGE:
    alphex-boot-check <kernel.elf> [serial.log]
    alphex-boot-check --help

ARGS:
    <kernel.elf>    ELF64 Multiboot1 kernel image to inspect
    [serial.log]    optional serial boot log to verify (for example QEMU
                    -serial file:... output)

EXIT STATUS:
    0  all image checks passed and the optional serial log is valid
    1  a check failed or a file could not be parsed
    2  invalid command-line usage
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{USAGE}");
        return if args.is_empty() {
            ExitCode::from(2)
        } else {
            ExitCode::SUCCESS
        };
    }
    if args.len() > 2 {
        eprintln!("error: expected at most two arguments\n\n{USAGE}");
        return ExitCode::from(2);
    }
    let image_path = &args[0];
    let bytes = match fs::read(image_path) {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("error: cannot read {image_path}: {error}");
            return ExitCode::from(1);
        }
    };
    let report = match inspect(&bytes) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("error: {image_path}: {error}");
            return ExitCode::from(1);
        }
    };
    print!("{}", report.render());
    let mut ok = report.is_ok();
    if let Some(log_path) = args.get(1) {
        match fs::read_to_string(log_path) {
            Ok(log) => match verify_serial_output(&log) {
                Ok(serial) => {
                    println!(
                        "[PASS] serial-log: magic=0x{:08x} mbi=0x{:x} boot_ok={} regions={} usable_kib={} heap_kib={} reused={} timer_ticks={} breakpoint_recovered={} user_mode={} user_payload={} user_exit={} abi_syscalls={} elf_entry=0x{:x} elf_segments={} elf_bytes={} elf_payload={} process_exits={} elf_processes={} sched_switches={} cr3_switches={} wx_paging={} policy_denies={} preempt_switches={} frame_reclaims={} wait_ok={} kstack_loads={} syscall_msr_lstar=0x{:x} acpi_ok={} acpi_tables={} acpi_cpus={} ipc_sends={} ipc_recvs={} wait_timeouts={}",
                        serial.reported_magic,
                        serial.reported_mbi,
                        serial.boot_ok,
                        serial.memory_regions,
                        serial.usable_kib,
                        serial.heap_kib,
                        serial.heap_reused,
                        serial.timer_ticks,
                        serial.breakpoint_recovered,
                        serial.user_mode_entered,
                        serial.user_mode_payload,
                        serial.user_exit_code,
                        serial.abi_syscalls,
                        serial.elf_entry,
                        serial.elf_segments,
                        serial.elf_file_bytes,
                        serial.elf_payload,
                        serial.process_exits,
                        serial.elf_processes,
                        serial.sched_switches,
                        serial.cr3_switches,
                        serial.wx_paging,
                        serial.policy_denies,
                        serial.preempt_switches,
                        serial.frame_reclaims,
                        serial.wait_ok,
                        serial.kstack_loads,
                        serial.syscall_msr_lstar,
                        serial.acpi_ok,
                        serial.acpi_tables,
                        serial.acpi_cpus,
                        serial.ipc_sends,
                        serial.ipc_recvs,
                        serial.wait_timeouts
                    );
                }
                Err(message) => {
                    println!("[FAIL] serial-log: {message}");
                    ok = false;
                }
            },
            Err(error) => {
                eprintln!("error: cannot read {log_path}: {error}");
                ok = false;
            }
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
