# Arena Agent Mission — AARI-RDP-02
## Improve and validate one dual-target CPU/RAM predictor against the persistence baseline

**Run location:** https://arena.ai/agent  
**Run this as ONE task in one Arena Agent session.**  
**Time limit:** maximum five hours for this one mission.  
**Do not begin any other Alphex mission during this run.**

## Mission objective

You are a small language model. Follow these instructions literally, in order. Do not assume missing steps, invent data, skip checks or claim success without evidence.

Your ONLY task is to improve and validate the AARI resource-demand predictor created in AARI-RDP-01.

AARI-RDP-01 trained one compact decision tree on real Google Borg ClusterData 2011-2 records. It used 50,000 samples, group-separated train/validation/test sets and a CPU-only C export. Its C export matched Python exactly. However, the learned tree did not reliably beat the simple persistence baseline: it was worse on CPU MAE and both memory error metrics. Do not hide or overwrite this result.

Your one final deliverable is **AARI-RDP-02: an evidence-based model-selection report and one recommended CPU-only predictor package**. The package may recommend persistence/rules instead of ML if no compact ML model improves the baseline reliably.

Do not work on the Linux kernel, bootable images, Mobile, browser Service Worker, P2P, VCloud, code debugger, security filter or unrelated repository research. They are not part of this task.

## Understand the system

Alphex uses **2DSA (Dual DSA)**, both guided by AARI ML:

- **DSA-1 — Data Science & Algorithms:** validates telemetry, performs statistical analysis, prepares features and evaluates algorithm/model quality.
- **DSA-2 — Dynamic Segmentation Algorithm:** consumes approved estimates to divide work into bounded segments, schedule/order them, checkpoint verified results and resume safely.

AARI ML guides both DSA engines, but the OS policy gate controls real permissions and resource limits. Never allow a predictor to acquire privileges or bypass hard limits.

The corrected AARI resource budget is:

- Maximum AARI core RAM: **128 MB**.
- Maximum local ROM/package/configuration/state: **200 MB**.
- CPU may scale up to the maximum capacity permitted by host/device policy. There is no fixed 0.1-CPU cap.
- GPU: **none**.

These limits apply to the AARI core process/package, not the entire Linux operating system, browser, Android framework or offline training host. Measure helper processes separately.

## Fixed baseline and source

Read these exact repository files first:

1. research/aari-rdp-01-results/06-final-report.md
2. research/aari-rdp-01-results/metrics.json
3. research/aari-rdp-01-results/aari_rdp01_model.h
4. research/aari-rdp-01/01-dataset-catalogue.jsonl
5. research/aari-rdp-01/train.py
6. ARCHITECTURE.md

Primary source:

Google Borg ClusterData 2011-2 task_usage:
https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md

The first shard used in AARI-RDP-01:
https://commondatastorage.googleapis.com/clusterdata-2011-2/task_usage/part-00000-of-00500.csv.gz

Licence: CC-BY-4.0:
https://creativecommons.org/licenses/by/4.0/

AARI-RDP-01 source shard SHA-256:
841254d3bc4199c26c82890dcd6bc87fcfb1ff23d75be8e39f0337f0ed1c6e28

AARI-RDP-01 prepared 50,000 consecutive task samples from 323,179 raw rows. Train/validation/test counts were 35,084 / 7,427 / 7,489. The split groups records by job/task/machine identity.

The held-out metrics from the fixed baseline:

| Target | Metric | Persistence | Decision tree |
|---|---|---:|---:|
| CPU | MAE | 0.008394 | 0.011482 |
| CPU | RMSE | 0.022057 | 0.018191 |
| Memory | MAE | 0.001276 | 0.007336 |
| Memory | RMSE | 0.004214 | 0.009641 |

The tree is better only on CPU RMSE. It is worse on CPU MAE and both memory metrics. Persistence is therefore the currently preferred fallback.

The source's memory target is **canonical pages**. Do not convert it to bytes unless the exact source/environment page size is independently known and documented.

## Exact steps to complete this ONE mission

### Step 1 — Reproduce the published baseline

- Read the report and metrics.
- Run the AARI-RDP-01 training script on the same official shard, using the same parser settings, sample cap, random seed and group split.
- Confirm that you can reproduce the sample counts and metrics within a documented tolerance.
- If exact source download or access fails, do not substitute unverified data. Record the failure and continue only with artifacts already present.

### Step 2 — Diagnose why the tree loses

Inspect whether:
- memory values are highly persistent or skewed;
- per-task observation counts and gaps are uneven;
- workload groups vary sharply;
- feature distributions or correlations explain the results;
- there are missing/suspicious records;
- the 50,000-sample cap covers too little time or too narrow a workload range;
- group splitting creates train/test distribution shift.

Use plots or summary tables if helpful. Do not select features using test labels.

### Step 3 — Test a small, controlled set of candidates

Use the same measured CPU/RAM source and the same next-contiguous-observation prediction task.

Required comparisons:

1. Persistence baseline — must remain in every comparison.
2. Moving average over the last two observations.
3. Exponential weighted moving average; tune smoothing on validation data only.
4. Small linear/ridge regression.
5. Shallow multi-output decision tree.
6. At most one additional compact CPU-only candidate, only if there is a clear reason.

Do not perform a large model search. Keep train/validation/test separation strict. Choose hyperparameters using train/validation only, never test metrics.

### Step 4 — Evaluate fairly

For CPU and canonical-memory targets, report on the untouched test split:

- MAE;
- RMSE;
- relative change compared with persistence;
- number of test observations;
- group-split method;
- inference latency;
- model size.

Also report performance by workload/task group where sample counts permit.

A predictor is not acceptable merely because one metric improves. Explain CPU and memory trade-offs separately. Do not hide a metric that becomes worse.

### Step 5 — Select one recommended inference strategy

Use this rule:

- Select a learned predictor only if it gives a stable, defensible improvement on CPU and memory MAE without a severe RMSE regression, on a group-separated held-out test.
- If no model meets that standard, recommend persistence or a deterministic hybrid fallback. This is a valid result; do not force ML into the controller.
- Return a conservative fallback for missing, invalid or out-of-distribution input.
- Do not give the predictor permission to change CPU quotas, kill processes, alter kernel settings or modify security policy. DSA and OS policy decide execution.

### Step 6 — Export and footprint-check only the selected candidate

If a learned model is selected:

- Export to CPU-only C inference code.
- Compile the export with warnings enabled.
- Compare C and Python output over at least 100 fixed test samples.
- Report maximum absolute prediction difference.
- Measure header/model/binary size and inference latency.
- Attempt a process memory test under a 128 MB limit, clearly describing the exact process and dependencies measured.

If persistence is selected:

- Produce a small deterministic C implementation of persistence and input-validation/fallback behavior.
- Test it against the Python reference over at least 100 fixed samples.
- Measure code/binary size and process RSS.
- Do not describe it as a trained ML model.

### Step 7 — Produce the one final package

Create:

research/aari-rdp-02/
  01-reproduction-report.md
  02-diagnostic-analysis.md
  03-candidate-comparison.csv
  03-validation-metrics.json
  04-selected-model-report.md
  04-model-or-fallback/
  05-c-parity-report.md
  05-footprint-report.md
  06-final-report.md
  SHA256SUMS.txt
  AARI-RDP-02-bundle.zip

If an artifact cannot be produced, create a short explanation and mark it NOT_CREATED. Do not create empty placeholder files.

Do not modify kernel files, boot code, OS permissions or unrelated Alphex components. Do not merge or open a PR. Return the package for human review.

## Five-hour time budget

All phases belong to this one predictor-validation mission:

- 00:00–00:30 — read prior report and reproduce baseline.
- 00:30–01:15 — diagnose data quality and baseline weakness.
- 01:15–02:45 — train and tune the small candidate set using train/validation only.
- 02:45–03:30 — run final held-out group test and comparison.
- 03:30–04:15 — choose one inference strategy and C-export/parity-test it.
- 04:15–04:45 — measure artifact size, latency and process memory.
- 04:45–05:00 — package the report, scripts, checksums and bundle.

If an earlier step takes longer, reduce optional analysis, not the correctness of the split or honesty of the metrics.

## Mandatory accuracy and safety rules

- Never fabricate a data record, licence, file size, metric, checksum or training result.
- Mark synthetic tests as SYNTHETIC. Do not count them as real-world model evidence.
- Do not use GPU.
- Preserve the 128 MB AARI RAM maximum and 200 MB local package/state maximum.
- CPU may use the maximum host/device-permitted capacity.
- Do not confuse offline training-host RAM with AARI runtime RAM.
- Never use future observations as input features.
- Keep the test split untouched until final evaluation.
- Retain the Google dataset attribution and CC-BY terms.
- Do not claim the model can forecast arbitrary code or all Alphex applications from one 2011 cluster trace.
- Do not allow ML to bypass OS policy or directly perform privileged actions.
- A no-ML/persistence recommendation is acceptable when supported by measured results.

## Final report must answer

1. Was the AARI-RDP-01 baseline reproduced?
2. Why does the current decision tree lose to persistence on memory?
3. Which candidate performed best on CPU and which on memory?
4. Did any one model reliably improve both targets?
5. Which single strategy is recommended for DSA-1 and DSA-2 to consume?
6. Did C export/parity pass?
7. What were actual model/binary size, inference latency and measured RSS?
8. Was the complete 128 MB AARI process measured? If not, say so.
9. What is the remaining limitation before the selected strategy can be used by AARI?

End the report with exactly one status:

- REAL MODEL IMPROVED — RESEARCH ONLY
- PERSISTENCE BASELINE SELECTED — ML NOT YET JUSTIFIED
- PARTIAL — MORE DATA OR COMPUTE REQUIRED
- BLOCKED — SOURCE OR REPRODUCTION FAILED

**One mission. One result. Improve or correctly reject the current AARI resource predictor.**
