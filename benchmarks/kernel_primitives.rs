//! Host-side microbenchmark harness for Alphex kernel primitives.
//!
//! This binary links the unmodified `alphex-kernel` crate (compiled as a
//! `no_std` rlib by `run.sh`) and measures four bounded primitives:
//! `FrameAllocator`, `CapabilityTable`, `MessageQueue`, and `Scheduler`.
//!
//! Output is dependency-free: one JSON object line per benchmark followed by a
//! human-readable table. Every primitive call and final invariant is checked
//! inside the timed workload; a failure panics and aborts with a non-zero exit
//! status instead of reporting a number for a broken operation.

use std::hint::black_box;
use std::time::Instant;

use alphex_kernel::capability::{CapabilityTable, MAX_CAPABILITIES};
use alphex_kernel::ipc::{Message, MessageQueue, QUEUE_CAPACITY};
use alphex_kernel::scheduler::{Scheduler, TaskClass, MAX_PRIORITY, MAX_TASKS};
use alphex_kernel::{FrameAllocator, KernelError, Rights};

const HARNESS_NAME: &str = "alphex-kernel-primitives";
const HARNESS_VERSION: &str = "1";
const WARMUP_REPS: usize = 3;
const MEASURE_REPS: usize = 21;

struct Summary {
    min: f64,
    median: f64,
    p95: f64,
    max: f64,
}

struct BenchResult {
    id: &'static str,
    description: &'static str,
    unit: &'static str,
    iterations_per_rep: u64,
    units_per_iteration: u64,
    warmup_reps: usize,
    reps: usize,
    samples: Vec<f64>,
    summary: Summary,
}

fn summarize(samples: &[f64]) -> Summary {
    assert!(!samples.is_empty(), "cannot summarize zero samples");
    let mut sorted = samples.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let median = if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0
    };
    // Nearest-rank p95: ceil(0.95 * n), converted to a zero-based index.
    let rank = (95 * n).div_ceil(100);
    let p95 = sorted[rank.saturating_sub(1).min(n - 1)];
    Summary {
        min: sorted[0],
        median,
        p95,
        max: sorted[n - 1],
    }
}

fn samples_to_json(samples: &[f64]) -> String {
    samples
        .iter()
        .map(|value| format!("{value:.3}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn print_measurement(result: &BenchResult) {
    let total_ops_per_rep = result
        .iterations_per_rep
        .saturating_mul(result.units_per_iteration);
    println!(
        "{{\"type\":\"measurement\",\"benchmark\":\"{}\",\"unit\":\"{}\",\"description\":\"{}\",\"iterations_per_rep\":{},\"units_per_iteration\":{},\"total_ops_per_rep\":{},\"warmup_reps\":{},\"reps\":{},\"min_ns_per_op\":{:.3},\"median_ns_per_op\":{:.3},\"p95_ns_per_op\":{:.3},\"max_ns_per_op\":{:.3},\"median_us_per_op\":{:.6},\"p95_us_per_op\":{:.6},\"samples_ns_per_op\":[{}]}}",
        result.id,
        result.unit,
        result.description,
        result.iterations_per_rep,
        result.units_per_iteration,
        total_ops_per_rep,
        result.warmup_reps,
        result.reps,
        result.summary.min,
        result.summary.median,
        result.summary.p95,
        result.summary.max,
        result.summary.median / 1000.0,
        result.summary.p95 / 1000.0,
        samples_to_json(&result.samples),
    );
}

fn run_timed<F>(
    id: &'static str,
    description: &'static str,
    unit: &'static str,
    iterations_per_rep: u64,
    units_per_iteration: u64,
    warmup_reps: usize,
    reps: usize,
    mut run_rep: F,
) -> BenchResult
where
    F: FnMut(),
{
    assert!(iterations_per_rep > 0, "iterations_per_rep must be non-zero");
    assert!(units_per_iteration > 0, "units_per_iteration must be non-zero");
    assert!(reps > 0, "reps must be non-zero");

    for _ in 0..warmup_reps {
        run_rep();
    }

    let total_units = (iterations_per_rep as f64) * (units_per_iteration as f64);
    let mut samples = Vec::with_capacity(reps);
    for _ in 0..reps {
        let start = Instant::now();
        run_rep();
        let elapsed_ns = start.elapsed().as_nanos() as f64;
        samples.push(elapsed_ns / total_units);
    }

    let summary = summarize(&samples);
    let result = BenchResult {
        id,
        description,
        unit,
        iterations_per_rep,
        units_per_iteration,
        warmup_reps,
        reps,
        samples,
        summary,
    };
    print_measurement(&result);
    result
}

fn bench_frame_alloc_free_single() -> BenchResult {
    const ITERS: u64 = 200_000;
    let mut allocator = FrameAllocator::new();
    allocator
        .add_region(0, FrameAllocator::MAX_FRAMES)
        .expect("add full frame region");

    run_timed(
        "frame_alloc_free_single",
        "one FrameAllocator lowest-frame allocate then free cycle over the full 4096-frame region",
        "ns per alloc+free cycle",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let frame = allocator.allocate().expect("allocate frame");
                assert!(frame < FrameAllocator::MAX_FRAMES);
                allocator.free(frame).expect("free frame");
            }
            assert_eq!(allocator.free_frames(), FrameAllocator::MAX_FRAMES);
            assert_eq!(allocator.managed_frames(), FrameAllocator::MAX_FRAMES);
        },
    )
}

fn bench_frame_alloc_free_full_capacity() -> BenchResult {
    const CYCLES: u64 = 100;
    let mut allocator = FrameAllocator::new();
    allocator
        .add_region(0, FrameAllocator::MAX_FRAMES)
        .expect("add full frame region");

    run_timed(
        "frame_alloc_free_full_capacity",
        "drain all 4096 managed frames, observe exhaustion, free all frames, verify full refill",
        "ns per frame alloc+free pair (avg over 4096-frame cycle)",
        CYCLES,
        FrameAllocator::MAX_FRAMES as u64,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..CYCLES {
                for expected in 0..FrameAllocator::MAX_FRAMES {
                    let frame = allocator.allocate().expect("allocate frame");
                    assert_eq!(frame, expected);
                }
                assert_eq!(allocator.free_frames(), 0);
                assert_eq!(allocator.allocate(), None);
                for frame in 0..FrameAllocator::MAX_FRAMES {
                    allocator.free(frame).expect("free frame");
                }
                assert_eq!(allocator.free_frames(), FrameAllocator::MAX_FRAMES);
            }
            assert_eq!(allocator.managed_frames(), FrameAllocator::MAX_FRAMES);
        },
    )
}

fn bench_capability_grant_revoke() -> BenchResult {
    const ITERS: u64 = 200_000;
    let rights = Rights::READ.union(Rights::WRITE);
    let mut table = CapabilityTable::new();

    run_timed(
        "capability_grant_revoke_single",
        "one CapabilityTable grant then revoke cycle on an otherwise empty table",
        "ns per grant+revoke cycle",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for i in 0..ITERS {
                let object = 0xA1FE_0000_u64 + i;
                let handle = table.grant(object, rights).expect("grant capability");
                assert!(usize::from(handle) < MAX_CAPABILITIES);
                let removed = table.revoke(handle).expect("revoke capability");
                assert_eq!(removed.object, object);
                assert_eq!(removed.rights, rights);
            }
            assert_eq!(table.active_count(), 0);
        },
    )
}

fn bench_capability_full_capacity() -> BenchResult {
    const CYCLES: u64 = 1_000;
    let rights = Rights::READ.union(Rights::EXECUTE);
    let mut table = CapabilityTable::new();

    run_timed(
        "capability_fill_drain_full_capacity",
        "grant all 64 capability slots, observe capacity error, revoke all slots, verify empty table",
        "ns per grant+revoke pair (avg over 64-slot fill/drain)",
        CYCLES,
        MAX_CAPABILITIES as u64,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..CYCLES {
                for expected in 0..MAX_CAPABILITIES {
                    let handle = table
                        .grant(1000 + expected as u64, rights)
                        .expect("grant capability");
                    assert_eq!(usize::from(handle), expected);
                }
                assert_eq!(
                    table.grant(1, rights),
                    Err(KernelError::CapacityExceeded)
                );
                assert_eq!(table.active_count(), MAX_CAPABILITIES);
                for handle in 0..MAX_CAPABILITIES {
                    let removed = table
                        .revoke(handle as u16)
                        .expect("revoke capability");
                    assert_eq!(removed.object, 1000 + handle as u64);
                    assert_eq!(removed.rights, rights);
                }
                assert_eq!(table.active_count(), 0);
                assert_eq!(table.revoke(0), Err(KernelError::NotAllocated));
            }
        },
    )
}

fn bench_message_queue_single() -> BenchResult {
    const ITERS: u64 = 200_000;
    let payload = b"alphex-ipc-bench";
    let message = Message::new(7, 0x1234, payload).expect("construct message");
    let mut queue = MessageQueue::new();

    run_timed(
        "message_queue_push_pop_single",
        "one MessageQueue push then pop cycle with a 16-byte payload at occupancy one",
        "ns per push+pop cycle",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                queue.push(message).expect("push message");
                let popped = queue.pop().expect("pop message");
                assert_eq!(popped.sender, 7);
                assert_eq!(popped.tag, 0x1234);
                assert_eq!(popped.payload(), payload);
            }
            assert!(queue.is_empty());
        },
    )
}

fn bench_message_queue_burst() -> BenchResult {
    const CYCLES: u64 = 10_000;
    let payload = b"alphex-ipc-bench";
    let messages: [Message; QUEUE_CAPACITY] = std::array::from_fn(|i| {
        Message::new(100 + i as u64, i as u16, payload).expect("construct message")
    });
    let mut queue = MessageQueue::new();

    run_timed(
        "message_queue_push_pop_burst",
        "fill all 16 queue slots in FIFO order, observe capacity error, drain all slots and verify payloads",
        "ns per push+pop pair (avg over 16-message burst)",
        CYCLES,
        QUEUE_CAPACITY as u64,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..CYCLES {
                for message in &messages {
                    queue.push(*message).expect("push message");
                }
                assert_eq!(queue.len(), QUEUE_CAPACITY);
                assert_eq!(
                    queue.push(messages[0]),
                    Err(KernelError::CapacityExceeded)
                );
                for expected in &messages {
                    let popped = queue.pop().expect("pop message");
                    assert_eq!(popped, *expected);
                }
                assert!(queue.is_empty());
                assert!(queue.pop().is_none());
            }
        },
    )
}

fn bench_scheduler_single_cycle() -> BenchResult {
    const ITERS: u64 = 200_000;

    run_timed(
        "scheduler_spawn_next_charge_single",
        "fresh Scheduler per cycle: spawn one task, select it with next_ready, charge its full budget, verify no ready task remains",
        "ns per scheduler init+spawn+next+charge cycle",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let mut scheduler = Scheduler::new();
                scheduler
                    .spawn(1, TaskClass::Normal, 5, 10)
                    .expect("spawn task");
                assert_eq!(scheduler.next_ready(), Some(1));
                scheduler.charge(1, 10).expect("charge task");
                assert_eq!(scheduler.next_ready(), None);
            }
        },
    )
}

fn spawn_mixed_workload(scheduler: &mut Scheduler, budget_ms: u32) {
    for i in 0..MAX_TASKS {
        let class = match i % 3 {
            0 => TaskClass::Idle,
            1 => TaskClass::Normal,
            _ => TaskClass::Realtime,
        };
        let priority = ((i as u32 * 3) % (MAX_PRIORITY as u32 + 1)) as u8;
        scheduler
            .spawn(1000 + i as u32, class, priority, budget_ms)
            .expect("spawn mixed workload task");
    }
}

fn expected_drain_order() -> Vec<u32> {
    let mut probe = Scheduler::new();
    spawn_mixed_workload(&mut probe, 1);
    let mut order = Vec::with_capacity(MAX_TASKS);
    while let Some(id) = probe.next_ready() {
        order.push(id);
        probe.charge(id, 1).expect("charge probe task");
    }
    assert_eq!(order.len(), MAX_TASKS);
    assert_eq!(probe.next_ready(), None);
    order
}

fn bench_scheduler_full_cycle() -> BenchResult {
    const CYCLES: u64 = 5_000;
    let expected_order = expected_drain_order();
    // With the mixed workload, 1029 is the highest priority realtime task.
    assert_eq!(expected_order.first().copied(), Some(1029));

    run_timed(
        "scheduler_spawn_next_charge_full",
        "fresh Scheduler per cycle: spawn 32 mixed-class tasks, drain via next_ready+charge in expected priority order, verify capacity limit and final idle state",
        "ns per task (avg spawn+next_ready+charge over 32-task cycle)",
        CYCLES,
        MAX_TASKS as u64,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..CYCLES {
                let mut scheduler = Scheduler::new();
                spawn_mixed_workload(&mut scheduler, 1);
                assert_eq!(
                    scheduler.spawn(9999, TaskClass::Normal, 1, 1),
                    Err(KernelError::CapacityExceeded)
                );
                for expected in &expected_order {
                    let id = scheduler.next_ready().expect("ready task");
                    assert_eq!(id, *expected);
                    scheduler.charge(id, 1).expect("charge task");
                }
                assert_eq!(scheduler.next_ready(), None);
            }
        },
    )
}

fn bench_scheduler_next_ready() -> BenchResult {
    const ITERS: u64 = 200_000;
    let mut scheduler = Scheduler::new();
    spawn_mixed_workload(&mut scheduler, 10);
    let expected = scheduler.next_ready().expect("ready task");
    assert_eq!(expected, 1029);

    run_timed(
        "scheduler_next_ready_32_tasks",
        "immutable next_ready selection over a fixed 32-task mixed-class ready set",
        "ns per next_ready call",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let selected = black_box(scheduler.next_ready());
                assert_eq!(selected, Some(expected));
            }
        },
    )
}

fn print_human_table(results: &[BenchResult]) {
    println!();
    println!("Alphex kernel primitive microbenchmarks");
    println!("Single-host internal baseline only; not a comparison against any other OS.");
    println!(
        "{:<40} {:>12} {:>12} {:>12} {:>12} {:>12}",
        "benchmark", "median ns/op", "p95 ns/op", "min ns/op", "median us/op", "p95 us/op"
    );
    for result in results {
        println!(
            "{:<40} {:>12.3} {:>12.3} {:>12.3} {:>12.6} {:>12.6}",
            result.id,
            result.summary.median,
            result.summary.p95,
            result.summary.min,
            result.summary.median / 1000.0,
            result.summary.p95 / 1000.0,
        );
    }
    println!();
    println!("Units are defined per benchmark in the JSON lines and benchmarks/README.md.");
    println!("All correctness checks passed; process status is success.");
}

fn main() {
    println!(
        "{{\"type\":\"config\",\"harness\":\"{}\",\"version\":\"{}\",\"warmup_reps\":{},\"reps\":{},\"p95_method\":\"nearest-rank over per-repetition ns/op samples\"}}",
        HARNESS_NAME, HARNESS_VERSION, WARMUP_REPS, MEASURE_REPS
    );

    let results = vec![
        bench_frame_alloc_free_single(),
        bench_frame_alloc_free_full_capacity(),
        bench_capability_grant_revoke(),
        bench_capability_full_capacity(),
        bench_message_queue_single(),
        bench_message_queue_burst(),
        bench_scheduler_single_cycle(),
        bench_scheduler_full_cycle(),
        bench_scheduler_next_ready(),
    ];

    print_human_table(&results);
    println!(
        "{{\"type\":\"summary\",\"harness\":\"{}\",\"version\":\"{}\",\"benchmarks\":{},\"status\":\"ok\"}}",
        HARNESS_NAME,
        HARNESS_VERSION,
        results.len()
    );
}
