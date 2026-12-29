# AARI — One Five-Hour Arena Agent Mission
## Build a verified public telemetry dataset and train one compact resource-planning model

**Run this as ONE task in Arena Agent Mode:** https://arena.ai/agent  
**Maximum task duration:** five hours  
**One final objective:** deliver AARI's first evidence-backed Resource Demand Predictor package, including a large verified catalogue of relevant public telemetry-data sources, one prepared training dataset, and one compact trained/evaluated model if the available licensed data supports it.

---

# PART A — COPY THIS MISSION INTO ARENA AGENT MODE

You are working for the Alphex OS project. Complete the single mission described in this document. You have a maximum of five hours in this one agent run.

You are a small language model, so do not rely on vague instructions or assume the user will explain missing steps. Read every section carefully. Follow the order. Use web research, files, coding and the sandbox/bash tools available to you. Work systematically and save artifacts as you go.

## The only task you are assigned

Build the first compact **AARI Resource Demand Predictor (AARI-RDP-01)** for the **2DSA (Dual DSA)** architecture.

The predictor will serve both DSA engines. **DSA-1 — Data Science & Algorithms** owns telemetry preparation, statistical analysis, feature engineering, algorithm/model selection and evaluation. **DSA-2 — Dynamic Segmentation Algorithm** consumes AARI's ML resource estimates to split a workload into bounded segments, plan their order, checkpoint results and resume safely. AARI ML coordinates both: it learns/predicts demand, guides DSA-1 analysis and supplies estimates to DSA-2. The OS policy gate—not ML—enforces actual permissions and resource ceilings.

Your one deliverable is a reproducible research-and-model package that answers:

1. Which public, legally usable operating-system or computing telemetry datasets contain useful CPU and memory measurements?
2. Which sources are large enough and well-documented enough to support AARI model development?
3. Can you combine one or more verified sources into a clean, time-aware training dataset?
4. Can you train and evaluate ONE compact model that predicts a future CPU-demand value and a future memory-demand value?
5. Can the model be exported into a small CPU-only inference form and measured honestly?
6. What is still missing before AARI can safely use this model?

All dataset discovery, source listing, cleaning, training, testing and documentation are steps toward this one final model package. They are NOT separate unrelated projects.

Do not perform a general Alphex repository audit. Do not research every Linux distribution. Do not catalogue unrelated software repositories. Do not collect random GitHub issue lists. Do not implement a debugger, security filter, kernel scheduler or P2P network in this run. Those are different future missions.

## Understand AARI and its actual resource budget

AARI means **Alphex Adaptive Resource Intelligence**. It is the intelligence and workload-planning layer of Alphex OS. The first model you build in this mission is only one narrow part of AARI.

AARI's target limits are:

- Maximum resident RAM for the AARI core process: **128 MB**.
- Maximum local package, model, configuration and bounded state storage: **200 MB**.
- CPU allocation: **may scale up to the maximum CPU capacity allowed by the device/host policy; there is no fixed 0.1-CPU ceiling**.
- GPU: **not used**.

Important: the CPU is not capped at 0.1 CPU. The system may allow AARI/DSA to use the maximum CPU capacity made available by the host/device policy. Do not design the predictor as if it is permanently limited to 10% of one core.

The 128 MB RAM limit still matters. DSA must divide workloads into bounded segments so AARI can process or coordinate them without exceeding its core memory budget. CPU can scale up while RAM remains bounded. Do not assume that the whole Linux operating system or a compiler/test process must fit inside AARI's 128 MB core budget; measure helper tools separately.

AARI uses no GPU. Every model and inference path in this mission must have a CPU-only route.


## Dual DSA control model

Alphex uses **2DSA (Dual DSA)**, and AARI's ML intelligence guides both engines:

- **DSA-1 — Data Science & Algorithms:** validates telemetry, cleans and normalizes data, performs statistical analysis, discovers patterns, engineers features, and evaluates/selects models and algorithms.
- **DSA-2 — Dynamic Segmentation Algorithm:** consumes ML resource estimates to split workloads into bounded segments, order/schedule them, checkpoint verified output, and resume safely.
- **ML control:** ML guides DSA-1's analysis/model choices and provides CPU/RAM demand predictions to DSA-2. Hard OS policy, the 128 MB RAM ceiling, and the host's maximum available CPU policy always override ML decisions. No GPU is used.

This five-hour mission only builds AARI-RDP-01, the compact CPU/RAM demand predictor used by both DSA engines. It does not implement both DSA engines themselves.

## What the first model must predict

Name the model:

**AARI-RDP-01 — Resource Demand Predictor**

Its purpose is to estimate the near-future CPU and memory demand of a workload or task segment.

Prefer a time-series approach when the selected data contains time-ordered observations.

Suggested inputs, only when the dataset actually contains them:

- recent CPU usage;
- recent memory usage or memory working-set size;
- recent CPU and memory utilization changes;
- number of active tasks, jobs or processes;
- task/job duration or age;
- requested CPU and memory, when available;
- disk I/O rate or bytes read/written, when available;
- network I/O rate, when available;
- timestamp/time-window information, encoded without leaking future information.

Suggested outputs:

- predicted CPU demand for the next time window;
- predicted memory demand for the next time window.

Use the real units supplied by the source, then document normalization. If sources use incompatible units, convert them carefully and write the conversion rule.

Do not invent PSI values if a dataset does not contain PSI. Do not invent process counts, memory labels or hardware metadata. Missing fields must remain missing or be excluded with an explicit explanation.

A practical first baseline is a small decision-tree regressor or another compact regression model supported by the chosen export tool. Compare it against a simple persistence baseline: predict that the next value will equal the latest observed value. The ML model is useful only if it performs better on held-out data without exceeding the target footprint.

## What counts as real training data

Real training data must come from an authentic public dataset or a dataset that the project owner has explicitly provided and authorized for this use.

A public source is not automatically approved for training. Verify the exact dataset version, licence, terms and permitted use.

Keep three kinds of material separate:

1. **REAL DATA:** actual measurements from a real system, cluster, server, device or benchmark run.
2. **SYNTHETIC DATA:** values generated by your own script for testing code paths. Synthetic data may test the pipeline but cannot prove real-world model performance.
3. **METADATA ONLY:** a dataset page, repository, benchmark tool, technical paper or catalogue record that describes data but does not itself provide a usable measurement file.

Do not report metadata-only sources as training datasets. Do not report a benchmark tool as a dataset. Do not report synthetic rows as real observations. Do not invent record counts, dataset sizes, labels, licences, checksums or accuracy.

If no appropriate dataset can be lawfully downloaded or accessed during this run, do not fake training. Finish the verified dataset catalogue, create the preprocessing/training pipeline, test it with clearly marked synthetic smoke data, and report **NO REAL MODEL TRAINED**.

## Your work must stay focused

Only collect sources useful for predicting CPU and RAM demand. A large list of unrelated repositories is not useful.

Your catalogue target is **20 or more dataset candidates or clearly distinguished telemetry-data sources**, if that many can be verified within the time limit. A candidate counts only when you have a canonical source URL and evidence about what measurements it contains. Aim for quality and coverage rather than a fake target count.

Include large cluster traces, cloud workload traces, system performance traces and public benchmark telemetry where permitted. Search for datasets from academic research, research institutions, public cloud/cluster projects, operating-system performance projects and reputable data archives.

For every candidate, say whether it is:
- an actual downloadable measurement dataset;
- a data portal/index;
- a benchmark or telemetry collection tool;
- a paper describing data without a downloadable dataset;
- or unsuitable for the AARI-RDP-01 task.

Do not spend time collecting GitHub issue/fix chains or cataloguing every kernel project.

---

# PART B — EXACT EXECUTION PROCEDURE

Follow these phases in order. They are time blocks inside ONE continuous task whose final deliverable is AARI-RDP-01. Do not switch to a different task when a phase ends.

## Phase 1 — Understand and define the dataset target
**Time budget: first 20 minutes**

1. Read the Alphex files listed below if the repository is accessible:
   - README.md
   - ARCHITECTURE.md
   - ENGINE-AUDIT.md
   - engine/alphex_ml_governor.c
2. Read the resource-budget section in this mission.
3. Create a file called `00-model-scope.md`.
4. In that file, write in your own words:
   - what AARI is;
   - what DSA needs from the model;
   - why CPU demand and memory demand are the first predictions;
   - what the 128 MB maximum AARI RAM budget means;
   - why CPU may scale up to the maximum capacity permitted by the host/device, with no fixed 0.1-CPU cap;
   - why GPU use is prohibited for this model;
   - what counts as real versus synthetic data.
5. Define a single prediction horizon. Prefer the next time window available in the data. If the datasets have different sampling periods, keep their source intervals separate or convert them with a documented method.
6. Create an initial JSON feature-schema draft. Do not guess fields that do not exist.

At the end of this phase you must know exactly what model and data you are searching for.

## Phase 2 — Find and catalogue relevant public datasets
**Time budget: next 70 minutes**

Search widely, but only for CPU/RAM/time-series workload measurements.

Search for terms similar to:
- public cluster workload trace CPU memory dataset;
- cloud datacenter workload trace CPU memory;
- public server resource utilization time series;
- operating-system performance telemetry dataset;
- HPC job resource usage trace;
- public virtual-machine CPU memory utilization trace;
- system performance benchmark measurements with machine metadata.

These phrases are search directions, not proof that a dataset exists. Open the original data-provider page or paper. Do not rely on search snippets alone.

For each candidate:

1. Open its canonical source page.
2. Confirm the owner or publisher.
3. Locate the exact dataset version or download location.
4. Identify whether CPU and memory are measured, requested, estimated or merely described.
5. Record the sampling interval or observation granularity.
6. Record format and published/downloadable size, when stated.
7. Locate the dataset-specific licence and terms.
8. Check whether commercial use or model training is permitted. If unclear, mark UNKNOWN and do not train on it.
9. Identify whether it includes time ordering, machine IDs, task IDs or workload identifiers.
10. Note obvious limitations, privacy concerns and missing fields.

Create:

- `01-dataset-catalogue.jsonl` — one JSON object per candidate;
- `01-dataset-catalogue.csv` — a human-readable table with the same key fields;
- `01-source-notes.md` — brief evidence notes and source URLs.

Use this JSONL record structure:

```json
{
  "dataset_id": "rdp-data-0001",
  "dataset_name": "Exact public dataset name",
  "publisher": "Verified publisher",
  "canonical_url": "Original dataset page",
  "download_url": "Exact data URL or UNKNOWN",
  "dataset_version": "Exact release or UNKNOWN",
  "last_checked_utc": "ISO-8601 timestamp",
  "source_type": "measurement_dataset|data_portal|benchmark_tool|paper_only|unsuitable",
  "cpu_measurements": "measured|requested|estimated|not_present|unknown",
  "memory_measurements": "measured|requested|estimated|not_present|unknown",
  "time_series": true,
  "sampling_interval": "Exact value or UNKNOWN",
  "machine_or_host_metadata": "available fields or UNKNOWN",
  "task_or_job_metadata": "available fields or UNKNOWN",
  "format": "CSV|JSON|Parquet|database|other|UNKNOWN",
  "published_size": "Exact published size or UNKNOWN",
  "licence": "Exact name or UNKNOWN",
  "licence_url": "Exact licence URL or UNKNOWN",
  "training_permission": "yes|no|unclear",
  "privacy_review": "passed|pending|rejected",
  "quality_notes": "Specific limitations",
  "aari_relevance": "high|medium|low|none",
  "decision": "selected|reserve|catalogue_only|reject",
  "evidence_status": "VERIFIED|PARTIAL|NOT_VERIFIED"
}
```

Never fill unknown values with guesses. Use `UNKNOWN` where needed. A candidate with unknown training permission can remain in the catalogue but cannot be used to train the model.

The goal is to find a broad source list. Do not download every large dataset. Move only to the strongest lawful candidate sources.

## Phase 3 — Select and obtain the best training data
**Time budget: next 55 minutes**

1. Compare all catalogue entries.
2. Choose one primary dataset, or a small number of compatible datasets, based on:
   - actual measured CPU and memory fields;
   - time-series continuity;
   - documented sampling intervals;
   - accessible files;
   - clear training permission;
   - useful host/task metadata;
   - reasonable data quality.
3. Explain why the selected data is better than the alternatives.
4. Prefer a sample or a small number of shards first. Do not download terabytes or consume the whole sandbox disk.
5. Verify file type, size and checksum after download.
6. Inspect a sample of records and confirm the schema against the original documentation.
7. Check duplicates, missing values, inconsistent units, impossible values and gaps in timestamps.
8. Keep source provenance attached to every derived file.

Create:

- `02-selected-dataset.md`;
- `02-download-manifest.json`;
- `02-data-sample-summary.json`.

If no candidate is suitable, explain exactly why. Do not silently select a dataset with unclear training permission.

## Phase 4 — Prepare one training dataset
**Time budget: next 45 minutes**

Create a reproducible Python preprocessing program called `prepare_data.py`.

It must:

1. Read only the selected, licence-approved source files.
2. Validate input columns and data types.
3. Reject or explicitly handle malformed rows.
4. Normalize CPU and memory units consistently.
5. Preserve timestamps and host/task group identifiers where available.
6. Order observations chronologically within each host or task.
7. Build features from past observations only.
8. Build labels from a later observation only.
9. Never use future values in input features.
10. Split training, validation and test data by host/device or workload group and time to reduce leakage.
11. Report the number of rows before and after cleaning.
12. Report missing values, dropped rows and reasons.
13. Write the processed dataset in a documented format such as Parquet or CSV.
14. Save a provenance file linking each processed dataset to its original source, version, licence and checksum.

Suggested feature schema (use only fields that actually exist):

- `cpu_util_t`: CPU utilization in the current observation;
- `cpu_util_t_minus_1`: CPU utilization in the previous observation;
- `memory_util_t`: memory utilization in the current observation;
- `memory_util_t_minus_1`: memory utilization in the previous observation;
- `cpu_delta`: change from previous to current CPU utilization;
- `memory_delta`: change from previous to current memory utilization;
- `active_task_count`: current task count, only if present;
- `requested_cpu`: requested CPU, only if present;
- `requested_memory`: requested memory, only if present;
- `io_read_rate` and `io_write_rate`: only if present and well-defined.

Targets:

- `target_cpu_next`: observed CPU demand in the next selected time window;
- `target_memory_next`: observed memory demand in the next selected time window.

If the source contains only job-level records rather than repeated time-series samples, change the task to a clearly documented job-demand estimate. Do not pretend it is a next-window time-series prediction.

Create:

- `03-feature-schema.json`;
- `03-preprocessing-report.md`;
- `03-preprocessing-report.json`;
- `03-training-data/` with the processed approved dataset or approved sample.

Keep the data small enough to process safely. If necessary, stream one chunk at a time and save intermediate outputs.

## Phase 5 — Train ONE compact CPU-only model
**Time budget: next 50 minutes**

Train only the AARI-RDP-01 predictor. Do not train separate classifiers for security, debugging or other unrelated tasks in this run.

1. Create `train_model.py`.
2. Implement a simple baseline that predicts the next value from the current value.
3. Train a compact model, preferably a shallow decision-tree regressor or another small model supported by an appropriate C exporter.
4. Train a CPU-demand predictor and a memory-demand predictor. These may be two small outputs/models within the same AARI-RDP-01 package.
5. Tune only a small number of parameters. Do not spend the time on a huge hyperparameter search.
6. Use the already-separated training and validation sets.
7. Do not look at the final test labels while choosing model parameters.
8. Save the trained model and exact library versions.
9. Save the random seed and all feature definitions.
10. If the dataset does not contain enough usable observations, stop training and explain the blocker.

Do not use a large language model. Do not use a GPU. Do not claim the model has learned how to repair code. Its only task is to estimate near-future resource demand.

Create:

- `04-training-report.md`;
- `04-model-manifest.json`;
- `04-model-artifacts/`;
- `04-training-metrics.json`.

## Phase 6 — Evaluate and check export/footprint
**Time budget: next 35 minutes**

Evaluate on the untouched test split.

For both CPU and memory predictions, report:

- mean absolute error (MAE);
- root mean squared error (RMSE);
- baseline MAE/RMSE;
- improvement or regression relative to the baseline;
- prediction latency;
- model artifact size;
- number of test observations.

If the dataset supports grouping by host, report performance by host or workload group. Do not report only one aggregate number if it hides major failures.

Check:

- train/test leakage;
- unrealistic predictions outside valid ranges;
- missing/unknown input handling;
- behavior when a feature is absent;
- behavior on a host or workload not seen during training.

Return UNKNOWN or a conservative fallback when the input is outside the training distribution.

If an export tool such as emlearn supports the selected model type:

1. Export the model to CPU-only C inference code.
2. Compile the exported code if the environment has the required compiler.
3. Compare C predictions with the original Python model on the same test samples.
4. Record the maximum numerical difference.
5. Measure the exported model's binary and data size.

Do not force an unsupported exporter. If export is not possible, document why and provide the smallest verified inference format available.

Measure memory and CPU in the available environment. State clearly that a sandbox measurement is not the same as a real Alphex device measurement. The final 128 MB resident budget is met only if measured under an explicitly documented workload using an appropriate process/cgroup measurement.

Create:

- `05-evaluation-report.md`;
- `05-evaluation-metrics.json`;
- `05-export-validation.md`;
- `05-footprint-report.md`.

## Phase 7 — Package the exact final result
**Time budget: final 25 minutes**

1. Check that every required file exists.
2. Check that the dataset manifest matches the actual processed files.
3. Compute SHA-256 checksums for final model/data/scripts.
4. Remove credentials, tokens, private data and temporary files.
5. Do not upload private or unclear-licence datasets to public hosting.
6. Write a concise final report that distinguishes verified facts from assumptions.
7. Create a single ZIP bundle if the sandbox supports it.
8. Do not modify Alphex's kernel configs, bootloader, production code or default branch.
9. Do not create a GitHub PR unless the user explicitly requested that action in this task.

Create:

- `06-final-report.md`;
- `SHA256SUMS.txt`;
- `AARI-RDP-01-bundle.zip` if practical.

---

# PART C — REQUIRED OUTPUT STRUCTURE

Create this directory:

```text
aari-rdp-01/
  00-model-scope.md
  01-dataset-catalogue.jsonl
  01-dataset-catalogue.csv
  01-source-notes.md
  02-selected-dataset.md
  02-download-manifest.json
  02-data-sample-summary.json
  03-feature-schema.json
  03-preprocessing-report.md
  03-preprocessing-report.json
  03-training-data/
  04-training-report.md
  04-model-manifest.json
  04-model-artifacts/
  04-training-metrics.json
  05-evaluation-report.md
  05-evaluation-metrics.json
  05-export-validation.md
  05-footprint-report.md
  06-final-report.md
  SHA256SUMS.txt
  AARI-RDP-01-bundle.zip
```

If an artifact cannot be produced, create a short file explaining why and mark it `NOT_CREATED`. Do not leave an empty file that appears complete.

---

# PART D — QUALITY RULES

Follow every rule:

1. One mission only: AARI-RDP-01 resource-demand prediction.
2. A dataset record must point to its original publisher or dataset host.
3. Verify the actual dataset-specific licence. If unknown, do not train on it.
4. Never fabricate dataset sizes, counts, labels, checksums or metrics.
5. Keep real and synthetic data in different files and clearly label them.
6. Never treat benchmark software, kernel source code or an issue tracker as a dataset.
7. Never use future observations as model inputs.
8. Split data to prevent host/time leakage.
9. Compare the model against a simple baseline.
10. Keep the model CPU-only and compact.
11. The model only estimates CPU and memory demand. It does not make privileged system changes.
12. DSA and the OS policy gate decide actual resource allocation.
13. CPU use may scale up to the maximum host/device capacity permitted by policy; there is no fixed 0.1-CPU ceiling.
14. The AARI core memory target is a maximum of 128 MB. Report actual measurements; do not infer it from the model size.
15. No GPU.
16. Do not download or execute unknown binaries or samples.
17. Respect rate limits and download only the data needed for this model.
18. If data access, licence or time blocks training, report the limitation honestly.
19. Save progress after each phase so a timeout does not destroy the work.
20. Do not claim production readiness. This is a first research baseline.

---

# PART E — FINAL REPORT FORMAT

The first section of `06-final-report.md` must contain:

## Mission result
State whether one real AARI-RDP-01 model was trained, whether it was exported, and whether the package is complete.

## Dataset discovery
Give the exact count of candidates catalogued, verified, partial, selected and rejected. Distinguish actual datasets from tools, portals and papers.

## Selected data
Name the selected dataset(s), source URLs, versions, licences, measured file sizes and actual record counts. Include checksums if files were downloaded.

## Data quality
Explain the available CPU/memory fields, time granularity, missing values, dropped rows, host/task grouping and possible bias.

## Model
Explain the exact model type, inputs, output targets, training split, validation method, random seed and software versions.

## Evaluation
Show CPU and memory MAE/RMSE next to the simple baseline. Include test sample counts and limitations.

## Export and footprint
State whether C export worked, model/binary size, prediction latency, measured peak RSS, CPU usage, test environment and whether the 128 MB RAM target was actually tested.

## Limitations
List missing telemetry fields, licensing uncertainty, data bias, distribution shift and anything not tested.

## Next step
Recommend only the next action required to make AARI-RDP-01 more reliable.

End with exactly ONE of these statuses:

- `REAL DATA MODEL TRAINED — RESEARCH BASELINE ONLY`
- `REAL DATA PREPARED — MODEL NOT TRAINED`
- `DATA CATALOGUED — NO TRAINING DATA CLEARED`
- `SYNTHETIC PIPELINE TESTED — NO REAL MODEL CLAIM`
- `PARTIAL — TIME OR DATA ACCESS LIMITATION`
- `BLOCKED — LICENCE OR SOURCE ACCESS ISSUE`

Do not use any other completion status.

---

# Final instruction

Do the one mission thoroughly. Do not try to finish unrelated Alphex tasks. The output must help the next engineer decide whether AARI can safely use a real, compact CPU/RAM demand predictor to plan DSA segments.

**The model estimates resource demand. DSA divides the work. The host policy controls CPU access. The AARI core stays within its RAM budget. No GPU is used.**
