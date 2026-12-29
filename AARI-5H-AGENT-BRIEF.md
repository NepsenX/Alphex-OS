# AARI — Five-Hour Research, Dataset and Prototype Mission
## Alphex OS | Agent brief

**Objective:** Research public data and open-source engineering, build a reproducible baseline pipeline, train/evaluate a compact model if possible, and deliver verified artifacts. Maximum time: five hours.

## 1. AARI mission

AARI (Alphex Adaptive Resource Intelligence) is the compact intelligence and system-management layer of Alphex OS. It should monitor system health, predict resource pressure, split large jobs into bounded segments, diagnose code/configuration failures, propose and test reversible repairs, and classify potentially malicious or unauthorized code/tools.

AARI is not allowed unrestricted kernel authority. Its predictions are advisory. Deterministic policy, kernel safeguards, tests, permissions and rollback decide what can happen. Never claim it can guarantee zero bugs or zero security incidents.

The executing agent may be a small language model. Follow the phases, keep a timestamped work log, and prefer verifiable evidence over speculation.

## 2. Hard target budget

| Resource | Target |
|---|---:|
| AARI process RAM | 20 MB maximum |
| AARI local storage | 200 MB maximum |
| CPU quota | 0.1 CPU average |
| GPU | None |

The 20 MB limit applies to the AARI process, not the complete Linux OS, desktop, browser or VM. A full Linux desktop cannot realistically fit in 20 MB RAM. Measure AARI separately. A 0.1 CPU quota means an average equivalent to 10% of one logical CPU; measure it over a documented window.

The five-hour agent may use its own available compute for offline research/training. Do not assume its training environment has the target runtime budget. If suitable data or compute is unavailable, prepare the pipeline and report that no model was trained. Never fabricate model artifacts or metrics.

## 3. Remote storage

BasePic, ImgBasket and TempFile.org are candidate external services, not guaranteed infinite storage. Verify quotas, API access, terms, availability, file limits and retention.

- Keep a local manifest with URL, checksum, size, MIME type, license, source and retention class.
- Never upload credentials, private keys, private user data or unredacted security logs.
- Temporary hosting must not be the only canonical copy of essential artifacts.
- Respect provider terms and rate limits; use retry backoff and resumable transfers.
- Enforce the 200 MB local cap. Mark unverified provider capabilities UNVERIFIED.

## 4. AARI modules

1. **Telemetry Collector:** approved metrics only — PSI, /proc, cgroup v2, CPU, memory, swap, I/O, process metadata, temperature and power where available. No keystrokes, credentials or unrelated private content.
2. **Feature Processor:** validate, normalize, timestamp, bound and version inputs; detect missing, stale and malformed samples.
3. **Pressure Predictor:** memory/CPU/I/O pressure classification and investigate 5–30 second forecasting. Return UNKNOWN when uncertain.
4. **DSA — Dynamic Segmentation Algorithm:** split jobs into bounded, dependency-aware segments; estimate resource cost; run one segment at a time by default; checkpoint; verify output; resume safely; stop on budget violations or repeated failures. ML estimates cost; deterministic limits enforce the budget.
5. **Diagnostics and Repair Manager:** reproduce failures in isolation; propose minimal patches; run formatters, compilers, static analysis, unit/integration/regression tests; apply only reversible approved changes; roll back failed changes.
6. **Security and Code Filter:** classify behavior and context, not keywords alone. Detect indicators of malware, credential theft, unauthorized persistence, destructive behavior and unauthorized remote access. Maintain allowlists for trusted OS components and legitimate administration/security tools. Quarantine uncertain items; never silently delete files or legitimate tools.
7. **Safety Gate:** separate OBSERVE, RECOMMEND, TEST and APPLY permissions. Require administrator approval for kernel, bootloader, security-policy, filesystem, network and privilege changes.
8. **Compact Model Runtime:** CPU-only, bounded memory, checksum-verified model updates.
9. **Health Monitor and Rollback:** monitor liveness, RAM, CPU, correctness and regressions; disable automation and fall back to deterministic policies when needed.

### Architecture

~~~mermaid
flowchart TD
 A[Approved telemetry] --> B[Validate and normalize]
 B --> C[Compact feature window]
 C --> D[Pressure and workload prediction]
 D --> E[DSA: segment and budget]
 E --> F[Safety and policy gate]
 F -->|Permitted action| G[Execute in isolation]
 F -->|Uncertain or high impact| H[Quarantine or admin approval]
 G --> I[Verify tests and health]
 I -->|Pass| J[Checkpoint and audit]
 I -->|Fail| K[Rollback and disable automation]
 H --> J
~~~

## 5. ML plan

Do not use a large LLM in the 20 MB runtime. Use task-specific compact models.

| Task | Baseline | Alternative |
|---|---|---|
| Memory/CPU pressure | Logistic Regression | Small Gradient-Boosted Trees |
| Resource forecasting | EWMA / linear regression | Small tree model |
| Workload classification | Rules + Logistic Regression | Small decision tree |
| Anomaly detection | Robust thresholds / EWMA | Offline-trained Isolation Forest |
| Code diagnostics | Compiler + static analyzers | Small prioritization classifier |
| Security filtering | Rules + signatures + metadata | Small supervised classifier |

**Initial recommendation:** Logistic Regression for pressure classification, EWMA forecasting and deterministic policies. Adopt a more complex model only if held-out tests show meaningful improvement relative to its RAM, CPU and storage cost.

Training rules:
- Split data by machine, workload and time to avoid leakage.
- Keep train, validation and test sets separate.
- Record dataset/model versions, feature schema, seed, metrics and hardware.
- Measure actual peak RSS, CPU time, inference latency and model file size.
- Evaluate precision, recall, F1, confusion matrix, calibration, false-positive rate and out-of-distribution behavior.
- Synthetic data may test the pipeline but must not be presented as real-world model performance.
- Do not train on private data or data with unclear provenance/licensing.

## 6. Public datasets and open-source research

Catalogue five domains: Linux telemetry; kernel/system failures; performance benchmarks; code diagnostics and verified fixes; security classification and vulnerability metadata.

Verify availability, schema, date, license, access terms and commercial-use rights before downloading or training.

Candidate sources:
- Linux kernel source/selftests/KUnit: https://git.kernel.org/pub/scm/linux/kernel/git/torvalds/linux.git/
- Kernel documentation: https://docs.kernel.org/
- Linux perf: https://perf.wiki.kernel.org/
- Phoronix Test Suite: https://github.com/phoronix-test-suite/phoronix-test-suite
- Intel LKP tests: https://github.com/intel/lkp-tests
- Linux Test Project: https://github.com/linux-test-project/ltp
- KernelCI: https://kernelci.org/
- Syzkaller: https://github.com/google/syzkaller
- LLVM: https://github.com/llvm/llvm-project
- Clang Static Analyzer: https://clang.llvm.org/docs/ClangStaticAnalyzer.html
- CodeQL: https://github.com/github/codeql
- OSV: https://osv.dev/
- NVD: https://nvd.nist.gov/
- CVE Program: https://www.cve.org/
- EMBER: https://github.com/elastic/ember (verify dataset version/license)
- CIC datasets: https://www.unb.ca/cic/datasets/ (verify individual terms)
- Hugging Face Datasets: https://huggingface.co/datasets
- KML research: https://github.com/sbu-fsl/kernel-ml
- sched_ext/scx: https://github.com/sched-ext/scx
- Linux DAMON/DAMOS: https://docs.kernel.org/mm/damon/
- AutoFDO: https://docs.kernel.org/dev-tools/autofdo.html
- CachyOS kernel: https://github.com/CachyOS/linux-cachyos

For GitHub/GitLab, find real issue → merged fix/commit → test evidence chains. Record affected versions, license, upstream status and compatibility. Do not copy whole repositories, automatically cherry-pick patches, or claim a fix applies to Alphex until it builds and passes relevant tests against the selected kernel baseline.

Do not download, execute or redistribute live malware samples for this task. Unknown licensing means catalogue-only.

### Dataset manifest

Create one JSONL record per dataset or shard:

~~~json
{
 "dataset_id": "unique-id",
 "name": "dataset name",
 "domain": "telemetry|kernel_failure|benchmark|code_repair|security",
 "source_url": "canonical URL",
 "version_or_date": "verified release or retrieval date",
 "license": "SPDX identifier or UNKNOWN",
 "terms_url": "license or terms URL",
 "format": "jsonl|csv|parquet|text|other",
 "schema_summary": "short description",
 "record_count": null,
 "size_bytes": null,
 "sensitive_data_review": "passed|pending|rejected",
 "quality_status": "verified|partial|unverified",
 "permitted_use": "training|evaluation|catalogue_only|rejected",
 "checksum_sha256": null,
 "notes": ""
}
~~~

Never invent record counts, sizes, licenses or checksums. Use null/UNKNOWN when not verified.

## 7. Repair, security and DSA policy

Repair lifecycle:
1. Detect and capture minimal sanitized evidence.
2. Classify severity and affected component.
3. Reproduce in isolation.
4. Identify likely cause and confidence.
5. Generate the smallest proposed patch.
6. Run formatter, compiler, static analysis, unit and regression tests.
7. Compare against baseline.
8. Require approval for high-impact changes.
9. Apply only approved changes.
10. Monitor and roll back if checks fail.

Severity:
- **P0:** boot failure, data loss, privilege escalation or security-boundary failure — stop automation and require admin intervention.
- **P1:** critical service failure or severe regression — roll back to known-good checkpoint when safe.
- **P2:** contained functional defect — propose and test a patch.
- **P3:** warning or optimization opportunity — report or queue.

Never automatically delete suspicious files. Quarantine with evidence and a restore path. Do not classify legitimate debuggers, compilers, penetration-testing tools or administration utilities as malicious solely by name or keyword.

DSA must split work into bounded segments with dependencies, estimate resource use, checkpoint, validate every output, stop on budget violations and resume from valid checkpoints. Parallelize only when dependencies and resource budget permit.

## 8. Five-hour schedule

Keep a timestamped work log. Save outputs after each phase.

**00:00–00:25 — Repository audit**
- Inspect Alphex-OS tree, kernel configs, build scripts and engine prototypes.
- Record kernel assumptions, gaps and contradictions.
- Deliver: 01-repository-audit.md.

**00:25–01:20 — Open-source research**
- Review sched_ext/scx, DAMON/DAMOS, AutoFDO, LKP, LTP, KernelCI, syzkaller, Phoronix and KML.
- Find concrete issue/fix/test examples; verify license and compatibility.
- Deliver: 02-open-source-research.md and 02-open-source-research.csv.

**01:20–02:20 — Dataset inventory**
- Catalogue data, schema, date, license, access, size and permitted use.
- Do not mass-download; download only small clearly licensed samples if useful.
- Deliver: 03-dataset-catalogue.jsonl and 03-dataset-summary.md.

**02:20–03:10 — Feature/model plan**
- Define telemetry schema, missing-value handling, leakage prevention and splits.
- Specify Logistic Regression + EWMA baseline.
- Deliver: 04-feature-schema.json and 04-model-plan.md.

**03:10–04:15 — Training/evaluation**
- Train only if licensed data and available compute permit.
- Otherwise prepare a reproducible pipeline and label synthetic tests clearly.
- Measure metrics and footprint.
- Deliver training/evaluation scripts, metrics.json and a model artifact only if genuinely trained.

**04:15–04:45 — DSA, repair and security**
- Specify DSA state machine, bounded execution, repair approvals, rollback and quarantine.
- Deliver: 05-safety-and-dsa-design.md.

**04:45–05:00 — Final validation**
- Verify artifacts and hashes; list what ran, what did not, blockers and reproduction commands.
- Deliver: 06-final-report.md.

If a phase overruns, reduce scope and report truthfully. Never fabricate completion.

## 9. Required deliverables

1. 01-repository-audit.md
2. 02-open-source-research.md
3. 02-open-source-research.csv
4. 03-dataset-catalogue.jsonl
5. 03-dataset-summary.md
6. 04-feature-schema.json
7. 04-model-plan.md
8. train_baseline.py or equivalent
9. evaluate_model.py or equivalent
10. metrics.json
11. 05-safety-and-dsa-design.md
12. 06-final-report.md
13. Compact model artifact only if genuinely trained and evaluated.

Label every artifact VERIFIED, PARTIAL, SYNTHETIC or PROPOSED.

## 10. Acceptance tests

- AARI process peak RSS <= 20 MB.
- CPU quota respects 0.1 CPU over a documented measurement window.
- No GPU dependency.
- Model and local metadata <= 200 MB.
- Bounded queues and caches.
- Safe handling of missing/malformed telemetry.
- UNKNOWN for out-of-distribution inputs.
- No automatic destructive file deletion.
- No automatic kernel, bootloader or security-policy patching.
- Failed repairs roll back.
- DSA stops on budget violations and resumes from a valid checkpoint.
- Model output cannot bypass deterministic policy controls.

Mark unrun tests NOT TESTED. No claim of success without measurements.

## 11. Guardrails

Do not modify kernel configs during this research phase. Do not change the kernel version without evidence and owner review. Do not install/boot an unverified kernel on a primary machine. Do not execute unknown binaries or untrusted patches. Do not expose credentials or personal data. Do not train on data with unknown provenance/license. Do not claim performance improvements without repeatable baseline comparisons. Keep future code changes on a separate branch and submit a patch/PR for review.

## 12. Final report

Start with completed work, actually executed work, incomplete work, dataset count and verified license status, model/data/metrics, measured RAM/CPU/storage/latency, risks/blockers and next actions.

End with exactly one status:
- RESEARCH COMPLETE — NO MODEL TRAINED
- BASELINE TRAINED — NOT PRODUCTION READY
- PROTOTYPE EVALUATED — RESOURCE TARGETS MET
- PROTOTYPE EVALUATED — RESOURCE TARGETS NOT MET
- BLOCKED — INSUFFICIENT DATA / COMPUTE / ACCESS

Never call this five-hour result production-ready.

## Mission principle

**AARI should make Alphex more reliable, not more reckless.** Intelligence predicts and proposes; deterministic safety controls decide what is permitted; tests provide evidence; rollback protects the system.
