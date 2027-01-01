//! Host-side microbenchmark harness for the Alphex OS crypto core.
//!
//! This binary links the unmodified `alphex-crypto` crate (compiled as an
//! optimized rlib by `run_crypto.sh`) and measures the hash, MAC, KDF, stream
//! cipher, AEAD, signature, and key-exchange primitives used by the OS.
//!
//! Output is dependency-free: one JSON object line per benchmark followed by a
//! human-readable table. Every timed loop checks its result, and a failure
//! panics and aborts with a non-zero exit status instead of reporting numbers
//! for broken operations.

use std::hint::black_box;
use std::time::Instant;

use alphex_crypto::aead;
use alphex_crypto::blake3::{blake3, blake3_keyed};
use alphex_crypto::chacha20::chacha20_xor;
use alphex_crypto::ct::constant_time_eq;
use alphex_crypto::ed25519::{public_key, sign, verify};
use alphex_crypto::hkdf::hkdf_sha256;
use alphex_crypto::hmac::hmac_sha256;
use alphex_crypto::poly1305::poly1305_mac;
use alphex_crypto::sha256::sha256;
use alphex_crypto::sha512::sha512;
use alphex_crypto::x25519::x25519_base;
use alphex_crypto::xchacha20;

const HARNESS_NAME: &str = "alphex-crypto-primitives";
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

fn deterministic_bytes(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        out.push((state >> 24) as u8);
    }
    out
}

fn bench_sha256_1k() -> BenchResult {
    const ITERS: u64 = 400;
    let data = deterministic_bytes(1024, 0x0101);
    let expected = sha256(&data);
    run_timed(
        "sha256_1k",
        "SHA-256 over a 1024-byte message",
        "ns per hash",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let digest = sha256(black_box(&data));
                assert_eq!(digest, expected);
            }
        },
    )
}

fn bench_sha512_1k() -> BenchResult {
    const ITERS: u64 = 300;
    let data = deterministic_bytes(1024, 0x0202);
    let expected = sha512(&data);
    run_timed(
        "sha512_1k",
        "SHA-512 over a 1024-byte message",
        "ns per hash",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let digest = sha512(black_box(&data));
                assert_eq!(digest, expected);
            }
        },
    )
}

fn bench_blake3_1k() -> BenchResult {
    const ITERS: u64 = 500;
    let data = deterministic_bytes(1024, 0x0303);
    let expected = blake3(&data);
    run_timed(
        "blake3_1k",
        "BLAKE3 over a 1024-byte message",
        "ns per hash",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let digest = blake3(black_box(&data));
                assert_eq!(digest, expected);
            }
        },
    )
}

fn bench_blake3_64k() -> BenchResult {
    const ITERS: u64 = 20;
    let data = deterministic_bytes(65_536, 0x0404);
    let expected = blake3(&data);
    run_timed(
        "blake3_64k",
        "BLAKE3 over a 65536-byte message",
        "ns per hash",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let digest = blake3(black_box(&data));
                assert_eq!(digest, expected);
            }
        },
    )
}

fn bench_blake3_keyed_1k() -> BenchResult {
    const ITERS: u64 = 500;
    let key = [0x5au8; 32];
    let data = deterministic_bytes(1024, 0x0505);
    let expected = blake3_keyed(&key, &data);
    run_timed(
        "blake3_keyed_1k",
        "keyed BLAKE3 over a 1024-byte message",
        "ns per MAC",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let digest = blake3_keyed(black_box(&key), black_box(&data));
                assert_eq!(digest, expected);
            }
        },
    )
}

fn bench_hmac_sha256_1k() -> BenchResult {
    const ITERS: u64 = 300;
    let key = [0x11u8; 32];
    let data = deterministic_bytes(1024, 0x0606);
    let expected = hmac_sha256(&key, &data);
    run_timed(
        "hmac_sha256_1k",
        "HMAC-SHA-256 with a 32-byte key over a 1024-byte message",
        "ns per MAC",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let mac = hmac_sha256(black_box(&key), black_box(&data));
                assert_eq!(mac, expected);
            }
        },
    )
}

fn bench_hkdf_sha256_32() -> BenchResult {
    const ITERS: u64 = 1_000;
    let salt = b"alphex-benchmark-salt";
    let ikm = deterministic_bytes(32, 0x0707);
    let info = b"alphex-benchmark-info";
    let (expected_prk, expected_okm) = hkdf_sha256(Some(salt), &ikm, info, 32).expect("hkdf");
    run_timed(
        "hkdf_sha256_32",
        "HKDF-SHA-256 extract + expand to a 32-byte output",
        "ns per derivation",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let (prk, okm) =
                    hkdf_sha256(Some(black_box(salt)), black_box(&ikm), info, 32)
                        .expect("hkdf");
                assert_eq!(prk, expected_prk);
                assert_eq!(okm, expected_okm);
            }
        },
    )
}

fn bench_chacha20_xor_1k() -> BenchResult {
    const ITERS: u64 = 1_000;
    let key = [0x22u8; 32];
    let nonce = [0x33u8; 12];
    let plaintext = deterministic_bytes(1024, 0x0808);
    let mut expected = plaintext.clone();
    chacha20_xor(&key, 1, &nonce, &mut expected);
    let mut buffer = plaintext.clone();
    run_timed(
        "chacha20_xor_1k",
        "ChaCha20 XOR over a 1024-byte buffer (in place)",
        "ns per cipher call",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                buffer.copy_from_slice(&plaintext);
                chacha20_xor(black_box(&key), 1, black_box(&nonce), &mut buffer);
                assert_eq!(buffer, expected);
            }
        },
    )
}

fn bench_poly1305_mac_1k() -> BenchResult {
    const ITERS: u64 = 1_000;
    let key = [0x44u8; 32];
    let message = deterministic_bytes(1024, 0x0909);
    let expected = poly1305_mac(&key, &message);
    run_timed(
        "poly1305_mac_1k",
        "Poly1305 MAC over a 1024-byte message",
        "ns per MAC",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let tag = poly1305_mac(black_box(&key), black_box(&message));
                assert_eq!(tag, expected);
            }
        },
    )
}

fn bench_chacha20poly1305_encrypt_1k() -> BenchResult {
    const ITERS: u64 = 500;
    let key = [0x55u8; 32];
    let nonce = [0x66u8; 12];
    let aad = b"alphex-benchmark-aad";
    let plaintext = deterministic_bytes(1024, 0x0a0a);
    let expected = aead::encrypt(&key, &nonce, aad, &plaintext).expect("encrypt");
    run_timed(
        "chacha20poly1305_encrypt_1k",
        "ChaCha20-Poly1305 seal (1024-byte plaintext, 19-byte AAD)",
        "ns per seal",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let sealed = aead::encrypt(
                    black_box(&key),
                    black_box(&nonce),
                    black_box(aad),
                    black_box(&plaintext),
                )
                .expect("encrypt");
                assert_eq!(sealed, expected);
            }
        },
    )
}

fn bench_chacha20poly1305_decrypt_1k() -> BenchResult {
    const ITERS: u64 = 500;
    let key = [0x55u8; 32];
    let nonce = [0x66u8; 12];
    let aad = b"alphex-benchmark-aad";
    let plaintext = deterministic_bytes(1024, 0x0a0a);
    let sealed = aead::encrypt(&key, &nonce, aad, &plaintext).expect("encrypt");
    run_timed(
        "chacha20poly1305_decrypt_1k",
        "ChaCha20-Poly1305 open (1024-byte plaintext, 19-byte AAD)",
        "ns per open",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let opened = aead::decrypt(
                    black_box(&key),
                    black_box(&nonce),
                    black_box(aad),
                    black_box(&sealed),
                )
                .expect("decrypt");
                assert_eq!(opened, plaintext);
            }
        },
    )
}

fn bench_xchacha20poly1305_encrypt_1k() -> BenchResult {
    const ITERS: u64 = 300;
    let key = [0x77u8; 32];
    let nonce = [0x88u8; 24];
    let aad = b"alphex-benchmark-aad";
    let plaintext = deterministic_bytes(1024, 0x0b0b);
    let expected = xchacha20::encrypt(&key, &nonce, aad, &plaintext).expect("encrypt");
    run_timed(
        "xchacha20poly1305_encrypt_1k",
        "XChaCha20-Poly1305 seal (1024-byte plaintext, 19-byte AAD)",
        "ns per seal",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let sealed = xchacha20::encrypt(
                    black_box(&key),
                    black_box(&nonce),
                    black_box(aad),
                    black_box(&plaintext),
                )
                .expect("encrypt");
                assert_eq!(sealed, expected);
            }
        },
    )
}

fn bench_constant_time_eq_32() -> BenchResult {
    const ITERS: u64 = 500_000;
    let a = deterministic_bytes(32, 0x0c0c);
    let b = a.clone();
    run_timed(
        "constant_time_eq_32",
        "constant_time_eq over two equal 32-byte tags",
        "ns per comparison",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                assert!(constant_time_eq(black_box(&a), black_box(&b)));
            }
        },
    )
}

fn bench_x25519_scalarmult() -> BenchResult {
    const ITERS: u64 = 20;
    let scalar = deterministic_bytes(32, 0x0d0d);
    let mut scalar = *<&[u8; 32]>::try_from(scalar.as_slice()).expect("32 bytes");
    scalar[0] &= 248;
    scalar[31] &= 127;
    scalar[31] |= 64;
    let mut point = [0u8; 32];
    point[0] = 9;
    let expected = alphex_crypto::x25519::x25519(&scalar, &point);
    assert_eq!(expected, x25519_base(&scalar));
    run_timed(
        "x25519_scalarmult",
        "X25519 scalar multiplication (base point, 32-byte scalar)",
        "ns per scalar multiplication",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let shared = alphex_crypto::x25519::x25519(black_box(&scalar), black_box(&point));
                assert_eq!(shared, expected);
            }
        },
    )
}

fn bench_ed25519_sign() -> BenchResult {
    const ITERS: u64 = 10;
    let seed = deterministic_bytes(32, 0x0e0e);
    let seed = *<&[u8; 32]>::try_from(seed.as_slice()).expect("32 bytes");
    let message = deterministic_bytes(64, 0x0f0f);
    let public = public_key(&seed);
    let expected = sign(&seed, &message);
    assert!(verify(&public, &message, &expected));
    run_timed(
        "ed25519_sign_64b",
        "Ed25519 sign over a 64-byte message",
        "ns per signature",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                let signature = sign(black_box(&seed), black_box(&message));
                assert_eq!(signature, expected);
            }
        },
    )
}

fn bench_ed25519_verify() -> BenchResult {
    const ITERS: u64 = 5;
    let seed = deterministic_bytes(32, 0x1010);
    let seed = *<&[u8; 32]>::try_from(seed.as_slice()).expect("32 bytes");
    let message = deterministic_bytes(64, 0x1111);
    let public = public_key(&seed);
    let signature = sign(&seed, &message);
    assert!(verify(&public, &message, &signature));
    run_timed(
        "ed25519_verify_64b",
        "Ed25519 verify over a 64-byte message",
        "ns per verification",
        ITERS,
        1,
        WARMUP_REPS,
        MEASURE_REPS,
        || {
            for _ in 0..ITERS {
                assert!(verify(black_box(&public), black_box(&message), black_box(&signature)));
            }
        },
    )
}

fn print_human_table(results: &[BenchResult]) {
    println!();
    println!("Alphex crypto primitive microbenchmarks");
    println!("Single-host internal baseline only; not a formal side-channel audit.");
    println!(
        "{:<36} {:>12} {:>12} {:>12} {:>12} {:>12}",
        "benchmark", "median ns/op", "p95 ns/op", "min ns/op", "median us/op", "p95 us/op"
    );
    for result in results {
        println!(
            "{:<36} {:>12.3} {:>12.3} {:>12.3} {:>12.6} {:>12.6}",
            result.id,
            result.summary.median,
            result.summary.p95,
            result.summary.min,
            result.summary.median / 1000.0,
            result.summary.p95 / 1000.0,
        );
    }
    println!();
    println!("Units are defined per benchmark in the JSON lines and benchmarks/CRYPTO-BASELINE.md.");
    println!("All correctness checks passed; process status is success.");
}

fn main() {
    println!(
        "{{\"type\":\"config\",\"harness\":\"{}\",\"version\":\"{}\",\"warmup_reps\":{},\"reps\":{},\"p95_method\":\"nearest-rank over per-repetition ns/op samples\"}}",
        HARNESS_NAME, HARNESS_VERSION, WARMUP_REPS, MEASURE_REPS
    );

    let results = vec![
        bench_sha256_1k(),
        bench_sha512_1k(),
        bench_blake3_1k(),
        bench_blake3_64k(),
        bench_blake3_keyed_1k(),
        bench_hmac_sha256_1k(),
        bench_hkdf_sha256_32(),
        bench_chacha20_xor_1k(),
        bench_poly1305_mac_1k(),
        bench_chacha20poly1305_encrypt_1k(),
        bench_chacha20poly1305_decrypt_1k(),
        bench_xchacha20poly1305_encrypt_1k(),
        bench_constant_time_eq_32(),
        bench_x25519_scalarmult(),
        bench_ed25519_sign(),
        bench_ed25519_verify(),
    ];

    print_human_table(&results);
    println!(
        "{{\"type\":\"summary\",\"harness\":\"{}\",\"version\":\"{}\",\"benchmarks\":{},\"status\":\"ok\"}}",
        HARNESS_NAME,
        HARNESS_VERSION,
        results.len()
    );
}
