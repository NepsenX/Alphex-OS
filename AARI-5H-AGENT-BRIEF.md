# AARI / UPUP — Five-Hour Evidence-First Data Mission

## Mission
Prepare an evidence-backed path to qualify at least 1,000,000,000 unique, valid, deduplicated, target-labelled telemetry observations for one named UPUP specialist. The objective is not to fabricate a billion rows or report an unverified count. A genuine rights, volume, schema or compute blocker is a valid result.

## Scope
Target specialist options: CPU utilization/demand, CPU scheduling latency, memory working set/bandwidth pressure, GPU/NPU utilization/queue, storage/network throughput, thermal/power health. Do not blend targets into a generic count. The first selected target must have a clearly defined prediction horizon, units, labels and baseline.

## Work sequence

**Hour 0–1: source inventory and rights**
- List candidate public datasets, immutable revisions, source links, published scale and actual schema.
- Locate exact data licence/terms and determine whether ML training is allowed. Do not infer data rights from an open-source code licence.
- Record privacy, attribution, retention and redistribution constraints.

**Hour 1–2: schema and scale audit**
- Map raw columns to normalized features, event identity, device/cluster group, time and target label.
- Separate CPU, memory, GPU/NPU, power, thermal, storage and network targets.
- Compute actual labelled-row availability using source queries or manifest metadata. Record missing labels and incompatible time intervals.
- Treat a source's advertised total as an upper bound until the target schema is queried.

**Hour 2–3: data quality plan**
- Define dedup keys, duplicate rate, invalid-row rules, units, sampling frequency and clock conversion.
- Design device/cluster-grouped and temporal holdout splits to avoid leakage.
- Produce a source-to-normalized schema map and reproducible adapter plan.

**Hour 3–4: evidence and ingestion**
- Where permitted and feasible, ingest a small real-data sample and verify a raw-to-normalized adapter.
- Produce shard hashes, exact row counts, target-label counts, source revision, dedup report, licence/privacy evidence and split audit.
- Prepare the manifest required by research/upup-1b/verify_manifest.py.

**Hour 4–5: baseline and final report**
- Run a streaming data-integrity check and benchmark a named simple baseline.
- Train a small reference specialist only on approved data. Evaluate MAE/RMSE on validation and untouched test partitions.
- Report actual compute, storage, elapsed runtime, memory, dataset rows, unique rows, target coverage, exclusions, hashes, model artifact and limitations.

## Acceptance conditions
A 1B+ claim is accepted only when an independent reviewer can reproduce the exact dataset revision, training rights, privacy approval, target-specific unique row count, dedup audit, split audit and shard checksums. The manifest verifier must pass with --min-unique 1000000000, and the training job must complete with persisted logs and held-out metrics.

The reference trainer is single-host and CPU-only. It is not a distributed training framework. If scale exceeds available disk, compute or time, do not fake completion; produce adapters, partition plan, storage estimate and a precise blocker report.

## Prohibited shortcuts
- No synthetic or duplicated data counted as real corpus volume.
- No assuming a source licence permits model training.
- No CPU readings labelled as memory/GPU/power targets.
- No random row split that leaks devices or future windows.
- No promotion from a training job directly into kernel privilege.
- No claim of training unless job logs, artifact and held-out metrics exist.

## Deliverables
reports/upup-1b/:
1. source-inventory.md
2. licence-and-privacy-review.md
3. schema-mapping.md
4. data-quality-and-dedup-report.md
5. manifest.json plus SHA-256 evidence files
6. baseline-and-training-report.md, including PASS / BLOCKED / REJECTED status
7. model-card.md and artifact checksum if a model is actually trained

The five-hour mission is a bounded research sprint, not a promise that billion-row training completes within five hours.
