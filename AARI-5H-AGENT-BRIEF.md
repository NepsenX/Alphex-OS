# AARI — Five-Hour Research, Source Catalogue and Tiny-Model Mission
## Alphex OS | Instructions for a small task agent

**Maximum run time:** 5 hours  
**Primary job:** research, catalogue, verify, build a clean dataset inventory and train/evaluate a compact model only when suitable real data and compute are available.  
**Do not:** claim that Alphex OS is complete, change the kernel, apply upstream patches, or invent model/data metrics.

---

## 0. Read this first — mission in simple words

You are a small language model executing a structured engineering assignment. You are not the final authority for Alphex OS architecture. Follow the steps in order. Work in small batches. Save evidence after each phase. When you cannot verify something, write **UNKNOWN** or **NOT VERIFIED** instead of guessing.

Alphex needs one portable intelligence layer for three environments:

1. **Desktop:** native Linux OS. The Linux kernel controls hardware and processes; a Linux distribution supplies the user space.
2. **Mobile:** first integrate with supported Android devices using Android APIs. Android is already a Linux-based software stack, but device kernels, drivers, bootloaders and vendor interfaces vary.
3. **Alphex Server OS:** the product name for a browser-hosted P2P peer runtime. It uses a Service Worker and browser APIs; it is not a conventional always-running Linux server. An idle Service Worker can be terminated and restarted, so it must persist state and resume tasks.

Important corrections:

- **VCloud is a browser Service Worker-based runtime/workspace component. It is not a VPS, physical server or conventional VM.**
- **Do not add a Blackhole SW layer.** Co-Model integrates through native and browser adapters.
- No central application backend is intended for normal peer data processing. However, a P2P connection still needs a peer-discovery/signaling and ICE configuration strategy. Do not claim that a domain name alone connects all users.
- AARI coordinates the system. It does not receive unrestricted kernel privileges. The OS policy gate always has final authority.
- DSA means **Dynamic Segmentation Algorithm**: split work into bounded pieces, checkpoint, verify and resume.
- The requested 20 MiB RAM / 200 MB local storage / 0.1 CPU / no GPU budget applies to the **AARI core process**, not the complete Linux OS, Android platform, browser or desktop. 0.1 CPU means about 10% of one logical CPU on average, not full CPU access.
- Full code repair cannot be assumed to run entirely inside that tiny budget. AARI can triage, coordinate compilers/tests, use safe templates and request a separately budgeted Co-Model/Oracus worker when available.

Repository files to read:

- `README.md`
- `ARCHITECTURE.md`
- `ENGINE-AUDIT.md`
- `kernel/README.md`
- `kernel/configs/*.config`
- `kernel/scripts/build-alphex-kernel.sh`
- `engine/alphex_ml_governor.c`
- `engine/alphex_stream.c`
- `engine/alphex_stream.py`

The audit document contains known issues. Confirm them; do not silently assume they are fixed.

## 1. Your five-hour goal

At the end of five hours, deliver a verified research package that answers:

1. Which upstream OS/kernel/build projects are most useful for Alphex Desktop and Mobile?
2. Which repositories contain relevant resource-management, scheduler, memory, storage, browser/P2P and test-system ideas?
3. Which public issue → merged pull request/commit → test chains demonstrate real fixes that might inform Alphex?
4. Which lawful, public datasets actually exist for resource telemetry, performance, kernel failures, diagnostics and defensive security classification?
5. Is there enough appropriate labelled data to train a useful compact AARI model?
6. Can a candidate model be exported to portable C and fit the real budget after measuring it?
7. What must be implemented in DSA, the debugger, security filter and rollback workflow?
8. What facts remain unknown and need a human decision?

Prioritize high-quality evidence over huge unverified lists. A catalogue entry without a verified URL, date/version and licence status is not a verified source.

## 2. Rules for a small agent

Follow these rules literally:

- Read the repository documents before searching.
- Work one category at a time. Save each batch immediately.
- Use canonical project/repository URLs and exact file/issue/PR/commit links.
- Record when you checked a page. Do not describe old project status as current without a recent check.
- A GitHub issue is not proof of a fix. Link the merged PR or commit and the test evidence.
- A benchmark result is not portable unless hardware, version, options and measurement method are recorded.
- Check the licence for the exact dataset or code component. If unclear, set `license_status=UNKNOWN` and `permitted_use=catalogue_only`.
- Do not clone/download entire kernel or distro repositories just to count files. Use APIs, source indexes, release pages and targeted documents.
- Do not scrape aggressively. Respect API limits, robots rules and project terms. Cache metadata and back off on rate limits.
- Do not collect private data, credentials, keys, personal records or unredacted system logs.
- Do not download or execute unknown binaries, live malware or unreviewed kernel patches.
- Do not modify kernel configs, bootloader settings, security policies or the default branch.
- Do not auto-merge pull requests or install anything on a real device.
- Never invent record counts, dataset sizes, labels, licence names, benchmark scores, training completion or model metrics.
- Mark every result **VERIFIED**, **PARTIAL**, **SYNTHETIC**, **PROPOSED** or **NOT VERIFIED**.
- If time runs low, reduce the number of records and keep evidence. Do not fabricate a full catalogue.

## 3. Research priority and source map

Research these categories in order. These are starting points, not an instruction to adopt every project.

### A. Linux kernel and native OS foundations

- Linux kernel source: https://github.com/torvalds/linux
- Linux kernel documentation: https://docs.kernel.org/
- Active stable/LTS releases: https://www.kernel.org/category/releases.html
- Buildroot: https://github.com/buildroot/buildroot
- Buildroot manual: https://buildroot.org/downloads/manual/manual.html
- OpenEmbedded Core: https://github.com/openembedded/openembedded-core
- Yocto Project: https://www.yoctoproject.org/ and https://docs.yoctoproject.org/
- Alpine package/build sources: https://github.com/alpinelinux/aports
- systemd: https://github.com/systemd/systemd

Questions: What does each project build? Which architectures does it support? What is its update model? What licence applies? Is it suited to a full desktop, embedded image or build system? What is the maintenance and hardware-compatibility evidence?

### B. Mobile platform

- Android platform architecture: https://developer.android.com/guide/platform
- Android Open Source Project: https://source.android.com/
- postmarketOS project: https://postmarketos.org/

Questions: Which parts are Linux kernel, Android framework, HAL, bootloader and device-specific drivers? Which APIs can an application/node use without replacing the device OS? Which mobile devices have explicit port support? Do not claim universal compatibility.

### C. Memory, scheduling, storage and measurement

- Linux PSI documentation: https://docs.kernel.org/accounting/psi.html
- Linux DAMON: https://docs.kernel.org/mm/damon/
- sched_ext: https://github.com/sched-ext/scx
- Linux Test Project: https://github.com/linux-test-project/ltp
- Intel LKP tests: https://github.com/intel/lkp-tests
- Phoronix Test Suite: https://github.com/phoronix-test-suite/phoronix-test-suite
- KernelCI: https://kernelci.org/
- syzkaller: https://github.com/google/syzkaller

Questions: Does the source provide a tool, test suite, benchmark, kernel feature or actual labelled dataset? What overhead does it introduce? What kernel version does it require? Is it appropriate for production, experimentation or reference only?

Do not assume that enabling every feature improves a device. Look for repeatable comparisons on similar hardware.

### D. Browser runtime, P2P and VCloud

- Service Worker lifecycle: https://developer.mozilla.org/en-US/docs/Web/API/ServiceWorkerGlobalScope
- WebRTC peer connections: https://webrtc.org/getting-started/peer-connections
- WebRTC connectivity and signaling: https://developer.mozilla.org/en-US/docs/Web/API/WebRTC_API/Connectivity

Questions: What can a Service Worker do? When can it be terminated? What must be persisted? What is the browser's limit on background execution? How are peers introduced to one another? Which ICE/STUN/TURN services or peer-mediated alternatives are required? What happens when a user's browser closes or goes offline?

Do not describe a browser Service Worker as a persistent Linux server.

### E. AARI compact ML

- emlearn: https://github.com/emlearn/emlearn
- emlearn documentation: https://emlearn.readthedocs.io/
- ONNX Runtime custom/minimal builds: https://onnxruntime.ai/docs/build/custom.html

emlearn is a candidate because it can convert supported models trained in Python to C99 inference code. Confirm the exact model types supported by the version you inspect. Measure the actual exported model; published minimum sizes are not guarantees for Alphex.

Do not use a large general-purpose LLM as the first AARI model. The first model should solve one measurable task.

## 4. Dataset catalogue — what to collect

Create a catalogue of at least **20 dataset candidates** where evidence permits. A candidate is not automatically approved for training.

Target domains:

1. CPU/memory/I/O telemetry and pressure.
2. Kernel failures, regressions and test reports.
3. Performance benchmarks with machine metadata.
4. Compiler/static-analysis diagnostics and verified repair examples.
5. Defensive security advisories and software-vulnerability metadata.

For each candidate, record:

- canonical URL and host;
- dataset/project name and owner;
- domain and intended AARI task;
- version or retrieval date;
- exact licence and terms URL, or UNKNOWN;
- file format and schema summary;
- record count and size only when measured or published;
- labels available and how they were produced;
- hardware/software metadata;
- known bias, missing fields, duplicates and leakage risk;
- private/sensitive data review;
- whether it is approved for training, evaluation, catalogue-only or rejected;
- retrieval method and SHA-256 when an actual file is downloaded.

**Important distinction:** kernel source code, GitHub issues, pull requests, test tools and benchmark suites are not necessarily training datasets. Catalogue them in the source inventory unless they provide a real labelled dataset with explicit terms.

Never combine train and test examples from the same host/time window if that would leak nearly identical workload patterns.

## 5. Big public-source inventory

Create a target of:

- **80 repository/project records** across Linux, build systems, mobile, desktop, browser/P2P, memory/scheduling, test systems and compact ML;
- **30 verified issue → merged fix → test evidence chains**;
- **20 dataset candidates** with licence and schema status.

These are targets, not permission to invent. If you can verify only 35 projects, 8 issue-fix chains or 7 dataset candidates in the time available, deliver those and explain why.

### Repository record format — JSONL

One JSON object per line in `02-project-catalogue.jsonl`:

```json
{
  "record_id": "proj-0001",
  "project": "Project name",
  "repository_url": "https://github.com/owner/repo",
  "domain": "kernel|build|desktop|mobile|browser|p2p|memory|scheduler|storage|testing|ml",
  "role": "kernel|distribution|build_system|library|test_suite|benchmark|research",
  "default_branch": "verified value or UNKNOWN",
  "latest_checked_commit_or_release": "exact value or UNKNOWN",
  "last_checked_utc": "ISO-8601 timestamp",
  "license": "SPDX identifier or UNKNOWN",
  "license_source_url": "URL",
  "architectures": ["verified architectures only"],
  "usefulness_to_alphex": "specific evidence-based explanation",
  "adoption_class": "evaluate|reference_only|possible_dependency|not_suitable",
  "integration_cost": "low|medium|high|UNKNOWN",
  "compatibility_risks": ["specific risks"],
  "evidence_urls": ["README, docs, release or test links"],
  "status": "VERIFIED|PARTIAL|NOT VERIFIED"
}
```

Do not copy source code into the catalogue. Record links and a short original summary.

### Verified upstream fix record — JSONL

One object per confirmed chain in `03-upstream-fix-catalogue.jsonl`:

```json
{
  "record_id": "fix-0001",
  "project": "Project name",
  "affected_component": "component",
  "issue_url": "exact issue URL",
  "fix_pr_or_commit_url": "exact merged PR or commit URL",
  "fix_status": "merged|released|partially_verified",
  "affected_versions": "verified range or UNKNOWN",
  "fixed_version": "exact release or UNKNOWN",
  "root_cause_category": "memory|scheduler|driver|storage|race|resource_leak|build|other",
  "test_evidence_url": "CI/test URL or UNKNOWN",
  "licence": "SPDX or UNKNOWN",
  "relevance": "how the engineering lesson may apply to Alphex",
  "porting_warning": "why it cannot be copied blindly",
  "status": "VERIFIED|PARTIAL"
}
```

A fix is VERIFIED only when the issue, accepted fix and relevant test/release evidence can be followed. If any link is absent, mark PARTIAL.

### Dataset record — JSONL

Use this format in `04-dataset-catalogue.jsonl`:

```json
{
  "dataset_id": "data-0001",
  "name": "Dataset name",
  "source_url": "canonical source URL",
  "domain": "telemetry|kernel_failure|benchmark|diagnostics|security",
  "version_or_date": "verified release/retrieval date or UNKNOWN",
  "license": "SPDX identifier or UNKNOWN",
  "terms_url": "exact licence/terms URL",
  "format": "jsonl|csv|parquet|text|other|UNKNOWN",
  "schema_summary": "short description",
  "record_count": null,
  "size_bytes": null,
  "labels": "which real labels exist",
  "hardware_metadata": "available fields or UNKNOWN",
  "sensitive_data_review": "passed|pending|rejected",
  "quality_risks": ["bias, leakage, stale data, missing labels, etc."],
  "permitted_use": "training|evaluation|catalogue_only|rejected",
  "checksum_sha256": null,
  "status": "VERIFIED|PARTIAL|NOT VERIFIED"
}
```

Use JSON null when an exact count/size/hash is unknown. Do not guess.

## 6. AARI model plan — train only what the data supports

### First model candidates

| Model | Input | Output | Suggested baseline |
|---|---|---|---|
| Resource pressure | normalized RAM, PSI, CPU, I/O and swap samples | low / medium / high / UNKNOWN | Small decision tree; compare a linear baseline |
| Short-horizon pressure | time-window summary | near-future pressure band | EWMA first; compare small regression only if data supports it |
| Task cost | task class, input bytes, recent measured cost | estimated RAM/time/CPU bucket | Small decision tree/regression |
| Diagnostic triage | normalized compiler/test error category and context fields | error family / severity suggestion | Deterministic mapping first; small classifier only with labelled examples |
| Security-policy triage | verified package provenance and approved behaviour metadata | allow / review / deny suggestion | Deterministic rules and signed allowlists; ML must not grant permission |

### Training procedure

1. Inspect the dataset licence and label semantics before using it.
2. Select one narrow task. Do not train five weak models at once.
3. Write a feature schema with units, scaling, missing-value rules and version.
4. Split data by machine/device and time, not random adjacent rows alone.
5. Keep a final held-out test set untouched until model selection is complete.
6. Train a simple baseline first.
7. Compare against a deterministic baseline and a small tree model.
8. Evaluate precision, recall, F1, confusion matrix, calibration, false negatives and false positives.
9. Check out-of-distribution inputs. Return UNKNOWN rather than a confident guess.
10. Export to C using emlearn only if the selected estimator is supported by the inspected version; otherwise document a simple hand-coded inference implementation or choose another proven exporter.
11. Compare host-language prediction and C prediction on the same test rows.
12. Measure actual binary size, model size, peak RSS, CPU time and inference latency on a documented target-like environment.
13. Save the exact random seed, library versions, dataset version, feature schema and model checksum.

**Do not claim a model is trained on real data if only synthetic samples were used.** Synthetic rows are acceptable for testing parsing, serialization and CI, but must be labelled SYNTHETIC and must not appear as real-world accuracy.

### What not to do

- Do not attempt to train a general-purpose LLM within this five-hour task.
- Do not assume a 20 MiB language model can generate reliable, complex kernel or application fixes.
- Do not train from arbitrary GitHub comments as if they were labelled telemetry.
- Do not use data with unknown licence/provenance.
- Do not optimize only accuracy; a false negative or false positive can have different operational costs.
- Do not let a model call privileged kernel or filesystem operations.

If no suitable public labelled telemetry dataset exists, the correct result is: **NO REAL MODEL TRAINED**. Deliver the feature schema, data plan, training script and synthetic pipeline test separately.

## 7. Debugger, filter and DSA specification

### AARI Debugger

Use this workflow:

1. Capture the smallest relevant compiler/test/runtime error and remove secrets/private data.
2. Identify language, toolchain, source revision and affected component.
3. Classify severity and confidence.
4. Reproduce in a disposable worktree/container/VM with a strict resource limit.
5. Identify the likely cause using compiler output, static analysis, tests and known issue/fix evidence.
6. Propose the smallest patch or a deterministic repair template.
7. Run formatter, compiler, static checks, unit tests and focused regression tests.
8. Compare behaviour with the baseline.
9. Apply only low-risk approved changes in a branch.
10. Roll back if any required test or health check fails.

Severity suggestion:

- **P0:** boot failure, data loss, privilege boundary issue or severe security regression — stop automation, require administrator.
- **P1:** critical feature/service failure — rollback to known-good state where safe.
- **P2:** contained functional defect — propose and test a minimal patch.
- **P3:** warning or optimization — report/queue.

A test pass is evidence, not a guarantee that the patch cannot cause another problem.

### Defensive code filter

The user asks AARI to filter out disallowed system-hacking code. Implement this as a defensive **policy filter**, not a filename keyword deletion tool.

- Deny integration or execution of clearly unauthorized destructive behaviour, credential theft, unauthorized persistence, privilege abuse or attempts to bypass permission checks.
- Use source provenance, package signatures, declared purpose and behaviour context.
- Maintain an explicit allowlist for trusted OS components and legitimate development/diagnostic tools.
- If uncertain, classify UNKNOWN and prevent execution until reviewed.
- Never silently delete user files or trusted tools.
- Never allow the ML model to edit its own filter rules or grant itself permissions.

### DSA

DSA is deterministic. ML only helps estimate task cost.

- Validate the task and inputs.
- Estimate memory, CPU, I/O and time.
- Split by dependencies and bounded resource cost.
- Run one segment at a time by default.
- Checkpoint after verified output.
- Stop on quota violation or repeated test failure.
- Resume only from a verified checkpoint.
- Never publish partial output as completed.
- Parallelize only when safe and budgeted.

## 8. Five-hour schedule

| Time | Work | Deliverable |
|---|---|---|
| 00:00–00:20 | Read repo files and confirm audit findings | `01-repository-review.md` |
| 00:20–01:05 | Compare kernel/build/mobile/browser foundations | `02-platform-matrix.csv` + source notes |
| 01:05–02:00 | Catalogue upstream repositories and tools | `02-project-catalogue.jsonl` |
| 02:00–02:45 | Find verified issue → merged fix → test chains | `03-upstream-fix-catalogue.jsonl` |
| 02:45–03:25 | Catalogue public datasets and licence/schema evidence | `04-dataset-catalogue.jsonl` |
| 03:25–03:45 | Define feature schema and leakage-safe split | `05-feature-schema.json` + `05-model-plan.md` |
| 03:45–04:25 | Train/evaluate one compact model only if suitable real data exists; otherwise test the pipeline with labelled synthetic data | `06-training/` |
| 04:25–04:45 | Detail DSA, debugger, defensive filter and policy gate | `07-aari-workflows.md` |
| 04:45–05:00 | Validate files, hashes, metrics and limitations | `08-final-report.md` |

Save work after every phase. If a phase is incomplete at its time boundary, mark it PARTIAL and move on.

## 9. Required output folder and files

Create the following structure:

```text
research/aari-5h/
  01-repository-review.md
  02-platform-matrix.csv
  02-project-catalogue.jsonl
  03-upstream-fix-catalogue.jsonl
  04-dataset-catalogue.jsonl
  04-dataset-summary.md
  05-feature-schema.json
  05-model-plan.md
  06-training/
    train_baseline.py
    evaluate_model.py
    synthetic_smoke_test.py
    metrics.json
    model_manifest.json
    exported/
  07-aari-workflows.md
  08-final-report.md
  SHA256SUMS.txt
```

Files that do not apply must contain a short explanation rather than fabricated content. Do not commit changes to kernel or production source code during this assignment. Return the report and artifacts for human review on a separate branch or as a downloadable bundle.

## 10. Acceptance criteria

The mission passes only when:

- Each catalogue record has a canonical URL and evidence status.
- Dataset licence and data-handling status are explicit.
- Issue/fix records link the original issue and accepted fix; tests are linked or marked UNKNOWN.
- The model's dataset split prevents obvious machine/time leakage.
- Metrics are computed on held-out data and are reproducible.
- Synthetic data is clearly separated from real data.
- A C-exported model (if any) is checked against host predictions.
- Peak RSS, CPU usage, latency and artifact sizes are measured, not guessed.
- AARI's model cannot bypass deterministic policy.
- No kernel config, bootloader, privilege or production system change has been made.
- All unrun checks are marked NOT TESTED.

AARI runtime target to test later on the actual target OS:

- AARI process peak RSS ≤ 20 MiB;
- local AARI package/model/config/log/cache ≤ 200 MB;
- average CPU ≤ 0.1 CPU over a stated window;
- no GPU dependency.

These are not claimed as met merely because the exported model is small.

## 11. Final report template

Start the final report with:

1. **Completed:** list only tasks actually completed.
2. **Partially completed:** list missing evidence and why.
3. **Repository findings:** confirmed issues and priority.
4. **Platform comparison:** recommended desktop, mobile and browser-runtime direction.
5. **Project catalogue:** verified count and partial count.
6. **Issue/fix catalogue:** verified count and partial count.
7. **Dataset catalogue:** number of usable training/evaluation candidates and licence status.
8. **Model:** task, model type, real or synthetic data, split method, metrics, C export and checksums.
9. **Footprint:** actual model/binary size, peak RSS, CPU time and latency.
10. **AARI workflows:** DSA/debugger/filter implementation notes.
11. **Risks and open decisions:** facts that need owner approval.
12. **Next engineering actions:** ranked, evidence-based tasks.

End with exactly one status:

- `RESEARCH COMPLETE — NO MODEL TRAINED`
- `BASELINE TRAINED ON REAL DATA — NOT PRODUCTION READY`
- `SYNTHETIC PIPELINE TESTED — NO REAL-WORLD MODEL CLAIM`
- `PARTIAL — MORE VERIFIED DATA REQUIRED`
- `BLOCKED — ACCESS / LICENCE / COMPUTE LIMITATION`

Never use “production-ready” for a five-hour research result.

---

## Mission principle

**AARI should make Alphex safer and more reliable, not more reckless.** The model predicts; DSA bounds work; the policy gate authorizes; tests provide evidence; rollback protects the system.
