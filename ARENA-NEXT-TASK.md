# Arena Agent Mission — AARI-RDP-02
## Improve and validate one dual-target CPU/RAM predictor against the persistence baseline

**Run this as ONE task in one Arena Agent session:** https://arena.ai/agent  
**Maximum duration:** five hours. Do not begin any unrelated Alphex task during this run.

## Your only objective

You are a small language model. Follow these instructions literally. Do not invent data, licences, metrics, checksums or completed work.

Improve or correctly reject the AARI-RDP-01 CPU/RAM predictor. Deliver one evidence-based model-selection report and one recommended CPU-only inference package. Selecting persistence/rules is a valid outcome if no compact learned model reliably beats it.

## System context

Alphex uses 2DSA under AARI ML guidance:

- **DSA-1 — Data Science & Algorithms:** validates telemetry, performs statistical analysis, prepares features and evaluates algorithms/models.
- **DSA-2 — Dynamic Segmentation Algorithm:** uses approved estimates to split work into bounded segments, schedule/order, checkpoint verified output and resume.
- AARI ML guides both. The OS policy gate controls actual permissions and resource limits.

Budget: maximum **128 MB AARI RAM**, maximum **200 MB local ROM/package/state**, CPU may scale to the maximum permitted by host/device policy, **no GPU**. These are AARI-core limits, not whole-OS or offline training-host limits.

## Read first

1. research/aari-rdp-01-results/06-final-report.md
2. research/aari-rdp-01-results/metrics.json
3. research/aari-rdp-01-results/aari_rdp01_model.h
4. research/aari-rdp-01/01-dataset-catalogue.jsonl
5. research/aari-rdp-01/train.py
6. ARCHITECTURE.md

Primary source: https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md  
Licence: CC-BY-4.0 — https://creativecommons.org/licenses/by/4.0/

AARI-RDP-01 trained on 50,000 task samples from 323,179 valid raw rows. Train/validation/test counts were 35,084 / 7,427 / 7,489, grouped by job/task/machine.

Fixed test results:

| Target | Metric | Persistence | Tree |
|---|---|---:|---:|
| CPU | MAE | 0.008394 | 0.011482 |
| CPU | RMSE | 0.022057 | 0.018191 |
| Memory | MAE | 0.001276 | 0.007336 |
| Memory | RMSE | 0.004214 | 0.009641 |

The tree improves CPU RMSE only. It is worse on CPU MAE and both memory metrics. Persistence remains the preferred fallback. The memory target is canonical pages, not bytes; do not guess page size.

## Required steps — all belong to this one mission

### 1. Reproduce the baseline
Use the same Google shard, parser, caps, random seed and group split. Confirm sample counts and metrics within a stated tolerance. If the source is inaccessible, use only existing verified artifacts and document the blocker.

### 2. Diagnose why the tree loses
Inspect memory distribution/persistence, task observation counts and gaps, task-group variation, feature distributions/correlations, data coverage and train/test group shift. Do not use test labels for feature or model selection.

### 3. Compare a small candidate set
Keep the same next-contiguous-observation prediction task and same group split. Compare:
- persistence;
- moving average over the last two observations;
- EWMA tuned on validation only;
- small linear/ridge regression;
- shallow multi-output tree;
- at most one additional compact CPU-only candidate, if justified.

Do not perform a large hyperparameter search. Never choose settings from the test metrics.

### 4. Evaluate both targets honestly
On the untouched test split report CPU and memory MAE/RMSE, relative change against persistence, sample count, group split, inference latency and artifact size. Show group-level metrics where enough samples exist. Do not hide regressions.

### 5. Select one strategy
Select learned ML only if it improves CPU and memory MAE reliably without severe RMSE regression on held-out groups. Otherwise select persistence or a deterministic hybrid fallback. Return a conservative fallback for invalid or out-of-distribution input.

The predictor must never directly change quotas, kill processes, alter kernel settings, grant privileges or bypass OS policy. DSA and the host policy decide execution.

### 6. Export and measure the selected strategy
For learned ML: export CPU-only C, compile with warnings, compare C/Python output over at least 100 fixed examples, report maximum difference, model size, inference latency and measured memory.

For persistence: implement a small deterministic C reference with input validation/fallback, test against Python on at least 100 examples, and report binary size, latency and RSS. Do not call it a trained ML model.

State exactly which process was measured. Do not claim full AARI 128 MB compliance unless the complete AARI process was measured.

### 7. Create one result package

Create:
- 01-reproduction-report.md
- 02-diagnostic-analysis.md
- 03-candidate-comparison.csv
- 03-validation-metrics.json
- 04-selected-model-report.md
- 04-model-or-fallback/
- 05-c-parity-report.md
- 05-footprint-report.md
- 06-final-report.md
- SHA256SUMS.txt
- AARI-RDP-02-bundle.zip

If any artifact cannot be made, explain why and mark it NOT_CREATED. Do not leave fake empty files. Do not edit kernel, boot, OS permission or unrelated Alphex files. Do not merge or open a PR; return the package for human review.

## Five-hour schedule

- 00:00–00:30 reproduce the baseline.
- 00:30–01:15 diagnose data/model weakness.
- 01:15–02:45 train/tune the small candidate set using train/validation only.
- 02:45–03:30 final held-out test.
- 03:30–04:15 select one strategy and check C parity.
- 04:15–04:45 measure size, latency and process memory.
- 04:45–05:00 package report and checksums.

If time is short, reduce optional analysis, never test integrity or honest reporting.

## Mandatory rules

- Never fabricate rows, licences, sizes, checksums, metrics or training outcomes.
- Keep synthetic data separate from real data.
- No GPU.
- Preserve 128 MB maximum AARI RAM and 200 MB local storage.
- CPU may use the maximum host/device-permitted capacity.
- Do not confuse offline training-host RAM with AARI runtime RAM.
- Never use future values as model inputs.
- Keep test labels untouched until final evaluation.
- Preserve Google attribution and CC-BY terms.
- Do not claim a May 2011 trace proves generalization to every Alphex device.
- ML cannot bypass OS policy or directly execute privileged actions.
- A persistence/no-ML recommendation is acceptable if the evidence supports it.

## Final report questions

1. Was AARI-RDP-01 reproduced?
2. Why did the tree lose to persistence on memory?
3. Which candidate was best on CPU and on memory?
4. Did one method reliably improve both targets?
5. Which strategy should DSA-1/DSA-2 consume?
6. Did C parity pass?
7. What were actual model/binary size, inference latency and measured RSS?
8. Was the full 128 MB AARI process measured?
9. What remains before the selected strategy can be used?

End with exactly one status:

- REAL MODEL IMPROVED — RESEARCH ONLY
- PERSISTENCE BASELINE SELECTED — ML NOT YET JUSTIFIED
- PARTIAL — MORE DATA OR COMPUTE REQUIRED
- BLOCKED — SOURCE OR REPRODUCTION FAILED

**One mission. One result. Improve or correctly reject the current AARI resource predictor.**
