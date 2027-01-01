# Alphex Crypto Primitives Baseline

## Capture metadata

- **Captured (UTC):** 2027-01-01T04:36:38Z (benchmark run completed before this timestamp on the same host)
- **Repository:** `/home/oracusai_nepsenx/alphex-os`
- **Git HEAD:** `64a55a0803241f7af151a0bd8b66d8a0d6a3857c`; `crates/alphex-crypto/` and `benchmarks/` are untracked in git, so source hashes below identify the exact measured code. Nothing was committed or pushed.
- **Compiler:** `rustc 1.101.0 (4fe83d837 2026-12-22)`, LLVM `23.1.8`, host `x86_64-unknown-linux-gnu`
- **Rustc binary:** `/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc`
- **Host kernel:** `Linux cs-739795606997-default 6.18.66+ #1 SMP Sat Dec 5 17:30:37 UTC 2026 x86_64 x86_64 x86_64 GNU/Linux`
- **CPU:** `Intel(R) Xeon(R) CPU @ 2.20GHz`; 2 online vCPUs; shared KVM guest; CPU governor not exposed; benchmark not CPU-pinned
- **Build mode:** `rustc --edition 2024 -O` for both the unmodified `alphex-crypto` rlib and the std benchmark binary; no LTO, no external crates
- **Warmup / measurement:** 3 discarded warmup repetitions, 21 measured repetitions per benchmark
- **Statistic:** per-repetition sample = `elapsed_ns / (iterations_per_rep * units_per_iteration)`; median (p50) and nearest-rank p95 (`ceil(0.95 * 21) = 20`th of 21 sorted samples); raw samples retained
- **Exit status:** 0 (all in-loop correctness assertions passed)

## Scope and honesty statements

- **Internal single-host baseline only.** No other cryptographic library, CPU,
  or operating system was measured on the same workload. These numbers do not
  show that Alphex crypto is faster or safer than any other implementation.
- **Not a formal side-channel audit.** The January 2027 internal review fixed
  practical secret-dependent branches in the Ed25519 scalar-arithmetic helpers
  and hardened comparisons with constant-time scans, but it was an engineering
  review by the project, not an independent audit, formal verification, or
  assembly-level proof. Known remaining risk areas are listed below.
- **Not coverage-guided fuzzing.** The `property_tests` module adds 13
  deterministic property tests (104 crypto tests total). They run fixed-seed
  randomized/structured inputs and no-panic checks, not a fuzzing campaign
  with coverage instrumentation.
- Measurements include harness overhead, `Vec` allocations inside one-shot
  AEAD/sign/verify APIs, cross-crate (non-LTO) function calls, and in-loop
  correctness assertions. They are microbenchmark timings, not isolated
  instruction costs or protocol-level throughput.

## Exact commands

```bash
cd /home/oracusai_nepsenx/alphex-os
RUSTC=/home/oracusai_nepsenx/.rustup/toolchains/stable-x86_64-unknown-linux-gnu/bin/rustc \
  ./benchmarks/run_crypto.sh
```

`run_crypto.sh` performs these compiler invocations with the configured `RUSTC`:

```bash
"$RUSTC" --edition 2024 -O --crate-type rlib --crate-name alphex_crypto \
  /home/oracusai_nepsenx/alphex-os/crates/alphex-crypto/src/lib.rs \
  -o /tmp/libalphex_crypto.rlib

"$RUSTC" --edition 2024 -O \
  /home/oracusai_nepsenx/alphex-os/benchmarks/crypto_primitives.rs \
  --extern alphex_crypto=/tmp/libalphex_crypto.rlib \
  -o /tmp/alphex-crypto-bench

/tmp/alphex-crypto-bench
```

## Source hashes (SHA-256)

```text
fef51f9d8d5c63a00fd3926e2d1851e435febb6e68919de92570427ba64d0d06  crates/alphex-crypto/src/aead.rs
843dcc0199dfc9d9528dcd91a5712de2b62f8b6a43e4d754ddda495b9b533fbf  crates/alphex-crypto/src/blake3.rs
937f4dac760ff18adc3b610f5e28b6e1d29885fa58fb15c74282548c0bb65357  crates/alphex-crypto/src/chacha20.rs
47fda7cdfd79c31659e594a64150e7901d51bedc4bfd3400c12d2f80189f37fd  crates/alphex-crypto/src/ct.rs
eac990bbf1c00514c48b71437fe3c0120cad0bb4947311775659fe62d8428a64  crates/alphex-crypto/src/ed25519.rs
543c1bf08e573becac0271fb571895ad4f651abfb3b998042c40059a5353a6b5  crates/alphex-crypto/src/hkdf.rs
f2d31fec39bc7b87c520f49cb93ebe7b74e1dc2f4dd8c3948172ad4341d930c5  crates/alphex-crypto/src/hmac.rs
648f2ff0d952bf95ef76388189b618df5b80c31c47c4b8084a0a5ee11e040c49  crates/alphex-crypto/src/lib.rs
f1d7bbd68693c2ed277e9a98dc1e91bf0b7ab83d3665d48a6b806ee4af466a4c  crates/alphex-crypto/src/poly1305.rs
0e1e46608bd3793a9aef08ea3ff361952383bd8736ceb07889399f4f82532e0f  crates/alphex-crypto/src/property_tests.rs
3a087c59e775847dedb19e09608c165ea2e4fff30bf4c69ad56148a6b8a6e320  crates/alphex-crypto/src/sha256.rs
e577fe853a5def1f7f135b479ff8acb6a7b1627d3e5620892bd2359f4e9dd4b1  crates/alphex-crypto/src/sha512.rs
05cb605381678c4244d05194034155dab53bdfa7fe2f6ac4cf4cb9b0848a3198  crates/alphex-crypto/src/suite.rs
3f487b9d02c1d1abeb8e543ba768209692fbfada992f3e38d3591620ca9f039a  crates/alphex-crypto/src/x25519.rs
c9f1c898b60b6aa66ab8325d3d956d18c6141a43b3e92bd0746590f73384e34d  crates/alphex-crypto/src/xchacha20.rs
6787106c716458d0f3d345979dde887fdd59225dda5e5975850971e7bcde06e6  benchmarks/crypto_primitives.rs
5c0059a8b911d4516aa18fdcdfb80bbd038938ea96d0d895dbdfebea2a590a17  benchmarks/run_crypto.sh
```

## Summary from this run

| Benchmark | Median (ns/op) | p95 (ns/op) | Median (us/op) | p95 (us/op) | Unit |
|---|---:|---:|---:|---:|---|
| `sha256_1k` | 6940.007 | 12164.880 | 6.940008 | 12.164880 | ns per hash |
| `sha512_1k` | 5048.567 | 5420.680 | 5.048567 | 5.420680 | ns per hash |
| `blake3_1k` | 2400.554 | 2624.028 | 2.400554 | 2.624028 | ns per hash |
| `blake3_64k` | 165421.100 | 176233.100 | 165.421100 | 176.233100 | ns per hash |
| `blake3_keyed_1k` | 2410.942 | 2544.288 | 2.410942 | 2.544288 | ns per MAC |
| `hmac_sha256_1k` | 8149.597 | 9562.467 | 8.149597 | 9.562467 | ns per MAC |
| `hkdf_sha256_32` | 3487.683 | 3831.237 | 3.487683 | 3.831237 | ns per derivation |
| `chacha20_xor_1k` | 2623.909 | 2817.583 | 2.623909 | 2.817583 | ns per cipher call |
| `poly1305_mac_1k` | 1158.932 | 1209.573 | 1.158932 | 1.209573 | ns per MAC |
| `chacha20poly1305_encrypt_1k` | 4120.132 | 4399.940 | 4.120132 | 4.399940 | ns per seal |
| `chacha20poly1305_decrypt_1k` | 4094.538 | 4403.428 | 4.094538 | 4.403428 | ns per open |
| `xchacha20poly1305_encrypt_1k` | 4366.220 | 9909.980 | 4.366220 | 9.909980 | ns per seal |
| `constant_time_eq_32` | 37.846 | 42.065 | 0.037846 | 0.042065 | ns per comparison |
| `x25519_scalarmult` | 181280.200 | 190648.500 | 181.280200 | 190.648500 | ns per scalar multiplication |
| `ed25519_sign_64b` | 779689.000 | 798443.900 | 779.689000 | 798.443900 | ns per signature |
| `ed25519_verify_64b` | 810046.400 | 853086.200 | 810.046400 | 853.086200 | ns per verification |

## Benchmark definitions

- `sha256_1k`, `sha512_1k`: one-shot digest over a 1024-byte message.
- `blake3_1k`, `blake3_64k`: one-shot BLAKE3 over 1024 / 65536 bytes.
- `blake3_keyed_1k`: keyed BLAKE3 MAC over 1024 bytes with a fixed 32-byte key.
- `hmac_sha256_1k`: HMAC-SHA-256 with a 32-byte key over 1024 bytes.
- `hkdf_sha256_32`: HKDF-Extract + HKDF-Expand to 32 output bytes.
- `chacha20_xor_1k`: in-place ChaCha20 XOR (counter 1) over 1024 bytes; includes copying the plaintext back into the working buffer each iteration.
- `poly1305_mac_1k`: Poly1305 MAC over 1024 bytes.
- `chacha20poly1305_encrypt_1k` / `chacha20poly1305_decrypt_1k`: one-shot AEAD seal/open with 1024-byte plaintext and 19-byte AAD (allocates the output `Vec`).
- `xchacha20poly1305_encrypt_1k`: one-shot XChaCha20-Poly1305 seal with 1024-byte plaintext and 19-byte AAD.
- `constant_time_eq_32`: comparison of two equal 32-byte tags.
- `x25519_scalarmult`: fixed-clamped scalar times the Curve25519 base point (u = 9).
- `ed25519_sign_64b` / `ed25519_verify_64b`: sign / verify a 64-byte message (verify includes strict checks and SHA-512 hashing).

## Remaining side-channel and engineering risks (honest)

- **No assembly-level verification.** Branchless behavior relies on typical
  safe-Rust codegen (masked selects, value-position comparisons,
  `core::hint::black_box` in `constant_time_eq`); this is not checked per
  compiler version or optimization level.
- **Secret-independent table/field arithmetic only by construction.** Ed25519
  and X25519 use hand-written limb arithmetic; no verified constant-time
  primitives, no blinding, and no defense against power, electromagnetic, or
  cache-probing attacks is claimed.
- **`constant_time_eq` leaks length equality.** Equal-length content
  comparison scans the full slice, but differing lengths return early;
  lengths are treated as public metadata in current call sites.
- **Ed25519 `verify` is intentionally variable-time on public inputs**
  (decompression, strict `S >= L`, small-order rejection) and does not claim
  defense against cache attacks on the secret key during signing beyond the
  reviewed scalar helpers.
- **No secret zeroization.** Intermediate secrets (SHA-512 blocks, scalar
  limbs, AEAD plaintext buffers, keys passed by reference) are not wiped from
  memory on drop.
- **Pure-Rust performance only.** No SIMD, parallel tree hashing, or
  assembly acceleration is implemented; BLAKE3 and Ed25519 numbers above
  reflect scalar portable code and are substantially slower than optimized
  libraries (for example the benchmark's BLAKE3 ~165 us per 64 KiB and
  Ed25519 ~780 us per signature on this host); these are observations from
  this run, not head-to-head measurements against another library.
- **Deterministic property tests only.** See `crates/alphex-crypto/src/property_tests.rs`
  for the 13 added tests; no fuzzing corpus, no sanitizer run, no formal proof.
- **Production guidance:** use an independently audited cryptographic library
  for production secrets until this implementation receives external review.

## Captured raw output (verbatim)

```text
{"type":"config","harness":"alphex-crypto-primitives","version":"1","warmup_reps":3,"reps":21,"p95_method":"nearest-rank over per-repetition ns/op samples"}
{"type":"measurement","benchmark":"sha256_1k","unit":"ns per hash","description":"SHA-256 over a 1024-byte message","iterations_per_rep":400,"units_per_iteration":1,"total_ops_per_rep":400,"warmup_reps":3,"reps":21,"min_ns_per_op":6789.075,"median_ns_per_op":6940.007,"p95_ns_per_op":12164.880,"max_ns_per_op":12388.077,"median_us_per_op":6.940008,"p95_us_per_op":12.164880,"samples_ns_per_op":[8494.702,12388.077,12164.880,8505.565,6934.682,6838.805,6931.555,6940.007,7144.502,6995.805,6951.930,6793.045,7323.538,6900.693,6872.235,6789.075,6964.938,6838.517,6898.212,7218.670,6840.248]}
{"type":"measurement","benchmark":"sha512_1k","unit":"ns per hash","description":"SHA-512 over a 1024-byte message","iterations_per_rep":300,"units_per_iteration":1,"total_ops_per_rep":300,"warmup_reps":3,"reps":21,"min_ns_per_op":4727.663,"median_ns_per_op":5048.567,"p95_ns_per_op":5420.680,"max_ns_per_op":5537.380,"median_us_per_op":5.048567,"p95_us_per_op":5.420680,"samples_ns_per_op":[5155.853,4761.413,5146.280,4821.227,4776.300,4747.323,4781.453,5141.247,4901.023,5055.127,4729.563,5537.380,5068.697,4745.207,5048.567,5284.587,5137.267,4745.613,4727.663,5130.453,5420.680]}
{"type":"measurement","benchmark":"blake3_1k","unit":"ns per hash","description":"BLAKE3 over a 1024-byte message","iterations_per_rep":500,"units_per_iteration":1,"total_ops_per_rep":500,"warmup_reps":3,"reps":21,"min_ns_per_op":2381.132,"median_ns_per_op":2400.554,"p95_ns_per_op":2624.028,"max_ns_per_op":2673.582,"median_us_per_op":2.400554,"p95_us_per_op":2.624028,"samples_ns_per_op":[2394.642,2424.072,2408.142,2400.554,2510.422,2399.640,2382.204,2435.986,2381.132,2673.582,2624.028,2386.998,2382.076,2393.976,2399.106,2448.558,2453.896,2472.134,2387.470,2469.884,2392.392]}
{"type":"measurement","benchmark":"blake3_64k","unit":"ns per hash","description":"BLAKE3 over a 65536-byte message","iterations_per_rep":20,"units_per_iteration":1,"total_ops_per_rep":20,"warmup_reps":3,"reps":21,"min_ns_per_op":162101.000,"median_ns_per_op":165421.100,"p95_ns_per_op":176233.100,"max_ns_per_op":176664.150,"median_us_per_op":165.421100,"p95_us_per_op":176.233100,"samples_ns_per_op":[162414.500,176233.100,176664.150,164108.200,166700.250,166455.600,162516.200,162355.650,162508.850,162151.850,162101.000,171148.850,166949.300,171448.250,164054.700,172906.550,166288.750,168990.050,165421.100,162973.750,163208.050]}
{"type":"measurement","benchmark":"blake3_keyed_1k","unit":"ns per MAC","description":"keyed BLAKE3 over a 1024-byte message","iterations_per_rep":500,"units_per_iteration":1,"total_ops_per_rep":500,"warmup_reps":3,"reps":21,"min_ns_per_op":2387.794,"median_ns_per_op":2410.942,"p95_ns_per_op":2544.288,"max_ns_per_op":2690.262,"median_us_per_op":2.410942,"p95_us_per_op":2.544288,"samples_ns_per_op":[2407.304,2512.408,2391.356,2413.594,2393.404,2399.668,2405.992,2515.378,2544.288,2441.804,2407.472,2419.104,2496.700,2387.794,2690.262,2405.454,2411.278,2404.016,2409.524,2415.836,2410.942]}
{"type":"measurement","benchmark":"hmac_sha256_1k","unit":"ns per MAC","description":"HMAC-SHA-256 with a 32-byte key over a 1024-byte message","iterations_per_rep":300,"units_per_iteration":1,"total_ops_per_rep":300,"warmup_reps":3,"reps":21,"min_ns_per_op":7999.343,"median_ns_per_op":8149.597,"p95_ns_per_op":9562.467,"max_ns_per_op":9736.910,"median_us_per_op":8.149597,"p95_us_per_op":9.562467,"samples_ns_per_op":[8080.673,8061.150,8010.493,8249.087,8671.393,8530.603,9205.057,8149.597,8124.693,8195.000,8102.400,9562.467,8075.693,9736.910,9422.283,8507.220,8549.653,8080.760,8046.563,8037.393,7999.343]}
{"type":"measurement","benchmark":"hkdf_sha256_32","unit":"ns per derivation","description":"HKDF-SHA-256 extract + expand to a 32-byte output","iterations_per_rep":1000,"units_per_iteration":1,"total_ops_per_rep":1000,"warmup_reps":3,"reps":21,"min_ns_per_op":3358.098,"median_ns_per_op":3487.683,"p95_ns_per_op":3831.237,"max_ns_per_op":3878.386,"median_us_per_op":3.487683,"p95_us_per_op":3.831237,"samples_ns_per_op":[3387.745,3377.951,3383.329,3608.937,3487.683,3413.519,3549.258,3584.834,3444.939,3547.830,3378.442,3831.237,3423.117,3512.683,3878.386,3607.680,3531.901,3429.620,3371.462,3358.098,3740.096]}
{"type":"measurement","benchmark":"chacha20_xor_1k","unit":"ns per cipher call","description":"ChaCha20 XOR over a 1024-byte buffer (in place)","iterations_per_rep":1000,"units_per_iteration":1,"total_ops_per_rep":1000,"warmup_reps":3,"reps":21,"min_ns_per_op":2580.748,"median_ns_per_op":2623.909,"p95_ns_per_op":2817.583,"max_ns_per_op":2925.555,"median_us_per_op":2.623909,"p95_us_per_op":2.817583,"samples_ns_per_op":[2597.956,2580.748,2623.909,2769.264,2589.689,2607.404,2693.401,2925.555,2594.045,2594.008,2625.961,2590.451,2605.316,2607.972,2689.407,2701.610,2747.650,2627.705,2805.231,2600.351,2817.583]}
{"type":"measurement","benchmark":"poly1305_mac_1k","unit":"ns per MAC","description":"Poly1305 MAC over a 1024-byte message","iterations_per_rep":1000,"units_per_iteration":1,"total_ops_per_rep":1000,"warmup_reps":3,"reps":21,"min_ns_per_op":1151.988,"median_ns_per_op":1158.932,"p95_ns_per_op":1209.573,"max_ns_per_op":1251.976,"median_us_per_op":1.158932,"p95_us_per_op":1.209573,"samples_ns_per_op":[1196.931,1158.761,1153.849,1163.168,1157.229,1155.674,1152.566,1152.669,1156.427,1158.932,1151.988,1209.573,1166.457,1156.007,1153.040,1197.511,1159.211,1251.976,1194.714,1164.619,1180.722]}
{"type":"measurement","benchmark":"chacha20poly1305_encrypt_1k","unit":"ns per seal","description":"ChaCha20-Poly1305 seal (1024-byte plaintext, 19-byte AAD)","iterations_per_rep":500,"units_per_iteration":1,"total_ops_per_rep":500,"warmup_reps":3,"reps":21,"min_ns_per_op":4081.834,"median_ns_per_op":4120.132,"p95_ns_per_op":4399.940,"max_ns_per_op":4594.246,"median_us_per_op":4.120132,"p95_us_per_op":4.399940,"samples_ns_per_op":[4399.940,4290.722,4101.468,4108.988,4114.686,4118.444,4105.674,4081.834,4097.244,4193.322,4594.246,4184.166,4124.848,4310.680,4100.210,4120.132,4180.902,4127.228,4104.406,4272.806,4120.112]}
{"type":"measurement","benchmark":"chacha20poly1305_decrypt_1k","unit":"ns per open","description":"ChaCha20-Poly1305 open (1024-byte plaintext, 19-byte AAD)","iterations_per_rep":500,"units_per_iteration":1,"total_ops_per_rep":500,"warmup_reps":3,"reps":21,"min_ns_per_op":4056.732,"median_ns_per_op":4094.538,"p95_ns_per_op":4403.428,"max_ns_per_op":4990.614,"median_us_per_op":4.094538,"p95_us_per_op":4.403428,"samples_ns_per_op":[4990.614,4139.966,4070.070,4090.636,4068.854,4102.636,4079.648,4192.592,4181.302,4081.152,4403.428,4101.292,4078.414,4089.008,4067.258,4098.642,4056.732,4197.310,4060.040,4116.540,4094.538]}
{"type":"measurement","benchmark":"xchacha20poly1305_encrypt_1k","unit":"ns per seal","description":"XChaCha20-Poly1305 seal (1024-byte plaintext, 19-byte AAD)","iterations_per_rep":300,"units_per_iteration":1,"total_ops_per_rep":300,"warmup_reps":3,"reps":21,"min_ns_per_op":4214.803,"median_ns_per_op":4366.220,"p95_ns_per_op":9909.980,"max_ns_per_op":10734.257,"median_us_per_op":4.366220,"p95_us_per_op":9.909980,"samples_ns_per_op":[4242.473,4226.030,4512.613,4456.190,4233.803,4880.907,4344.260,4276.830,4332.230,4234.347,4506.590,4230.070,4241.387,4366.220,4214.803,5638.627,9302.373,10734.257,7452.400,9909.980,6776.220]}
{"type":"measurement","benchmark":"constant_time_eq_32","unit":"ns per comparison","description":"constant_time_eq over two equal 32-byte tags","iterations_per_rep":500000,"units_per_iteration":1,"total_ops_per_rep":500000,"warmup_reps":3,"reps":21,"min_ns_per_op":37.011,"median_ns_per_op":37.846,"p95_ns_per_op":42.065,"max_ns_per_op":43.613,"median_us_per_op":0.037846,"p95_us_per_op":0.042065,"samples_ns_per_op":[40.336,40.617,37.325,37.170,37.525,38.149,38.167,37.636,38.210,38.306,42.065,37.846,37.148,37.011,37.191,38.757,40.306,43.613,37.608,37.253,37.735]}
{"type":"measurement","benchmark":"x25519_scalarmult","unit":"ns per scalar multiplication","description":"X25519 scalar multiplication (base point, 32-byte scalar)","iterations_per_rep":20,"units_per_iteration":1,"total_ops_per_rep":20,"warmup_reps":3,"reps":21,"min_ns_per_op":179473.250,"median_ns_per_op":181280.200,"p95_ns_per_op":190648.500,"max_ns_per_op":193097.900,"median_us_per_op":181.280200,"p95_us_per_op":190.648500,"samples_ns_per_op":[183112.750,179998.700,179568.050,180274.100,181931.450,188879.450,182349.650,182226.350,181280.200,180340.450,179862.250,179862.200,193097.900,190648.500,184714.650,189426.850,181827.000,180224.650,179473.250,180694.950,179478.150]}
{"type":"measurement","benchmark":"ed25519_sign_64b","unit":"ns per signature","description":"Ed25519 sign over a 64-byte message","iterations_per_rep":10,"units_per_iteration":1,"total_ops_per_rep":10,"warmup_reps":3,"reps":21,"min_ns_per_op":764158.800,"median_ns_per_op":779689.000,"p95_ns_per_op":798443.900,"max_ns_per_op":802236.800,"median_us_per_op":779.689000,"p95_us_per_op":798.443900,"samples_ns_per_op":[786658.800,791709.000,783714.000,779689.000,764920.700,771773.800,798443.900,784411.200,781784.600,770462.700,802236.800,767162.700,767157.400,772776.300,779256.200,764158.800,784258.700,780528.300,774045.000,789459.400,771207.300]}
{"type":"measurement","benchmark":"ed25519_verify_64b","unit":"ns per verification","description":"Ed25519 verify over a 64-byte message","iterations_per_rep":5,"units_per_iteration":1,"total_ops_per_rep":5,"warmup_reps":3,"reps":21,"min_ns_per_op":802590.200,"median_ns_per_op":810046.400,"p95_ns_per_op":853086.200,"max_ns_per_op":860023.000,"median_us_per_op":810.046400,"p95_us_per_op":853.086200,"samples_ns_per_op":[811970.400,802590.200,804859.400,807768.600,806171.600,836480.600,812650.800,809821.800,845374.600,852262.200,804081.200,810046.400,860023.000,830820.600,803969.000,839104.600,853086.200,814223.400,805943.800,806885.400,803227.200]}

Alphex crypto primitive microbenchmarks
Single-host internal baseline only; not a formal side-channel audit.
benchmark                            median ns/op    p95 ns/op    min ns/op median us/op    p95 us/op
sha256_1k                                6940.007    12164.880     6789.075     6.940008    12.164880
sha512_1k                                5048.567     5420.680     4727.663     5.048567     5.420680
blake3_1k                                2400.554     2624.028     2381.132     2.400554     2.624028
blake3_64k                             165421.100   176233.100   162101.000   165.421100   176.233100
blake3_keyed_1k                          2410.942     2544.288     2387.794     2.410942     2.544288
hmac_sha256_1k                           8149.597     9562.467     7999.343     8.149597     9.562467
hkdf_sha256_32                           3487.683     3831.237     3358.098     3.487683     3.831237
chacha20_xor_1k                          2623.909     2817.583     2580.748     2.623909     2.817583
poly1305_mac_1k                          1158.932     1209.573     1151.988     1.158932     1.209573
chacha20poly1305_encrypt_1k              4120.132     4399.940     4081.834     4.120132     4.399940
chacha20poly1305_decrypt_1k              4094.538     4403.428     4056.732     4.094538     4.403428
xchacha20poly1305_encrypt_1k             4366.220     9909.980     4214.803     4.366220     9.909980
constant_time_eq_32                        37.846       42.065       37.011     0.037846     0.042065
x25519_scalarmult                      181280.200   190648.500   179473.250   181.280200   190.648500
ed25519_sign_64b                       779689.000   798443.900   764158.800   779.689000   798.443900
ed25519_verify_64b                     810046.400   853086.200   802590.200   810.046400   853.086200

Units are defined per benchmark in the JSON lines and benchmarks/CRYPTO-BASELINE.md.
All correctness checks passed; process status is success.
{"type":"summary","harness":"alphex-crypto-primitives","version":"1","benchmarks":16,"status":"ok"}
```
