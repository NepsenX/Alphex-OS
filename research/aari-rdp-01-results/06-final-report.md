# AARI-RDP-01 — Real-Data Training and Evaluation Report

**Date:** 2026-12-29  
**Successful workflow:** https://github.com/NepsenX/Alphex-OS/actions/runs/52428767972  
**Status:** REAL DATA MODEL TRAINED — RESEARCH BASELINE ONLY

## Mission result

The research pipeline completed successfully on a real public trace: synthetic smoke test, official shard download, preprocessing, group-split training/evaluation, C export, C/Python parity, C compile/run and artifact upload.

- Raw rows: 323,179; valid: 323,179; rejected: 0.
- Prepared contiguous next-observation samples: 50,000.
- Grouped split: train 35,084; validation 7,427; test 7,489.
- Model: multi-output DecisionTreeRegressor, depth 4, 29 nodes, minimum leaf size 20.
- C header: 2,698 bytes. C smoke binary: 16,232 bytes.
- Python/C maximum absolute prediction difference: 0.0.

## Dataset and provenance

**Google Borg ClusterData 2011-2**, task_usage table.

- Official documentation: https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md
- Downloaded shard: https://commondatastorage.googleapis.com/clusterdata-2011-2/task_usage/part-00000-of-00500.csv.gz
- Licence: CC-BY-4.0 — https://creativecommons.org/licenses/by/4.0/
- Downloaded size: 91,723,415 bytes.
- SHA-256: 841254d3bc4199c26c82890dcd6bc87fcfb1ff23d75be8e39f0337f0ed1c6e28.

Google documents a 29-day Borg trace from May 2011, covering approximately 12,500 machines. The full trace is about 41 GB compressed; this experiment used one shard only. The catalogue has 26 candidate sources; only Google Borg 2011-2 was selected for training because its measured CPU/memory fields and CC-BY terms were clear. Promising Alibaba sources remain catalogue-only until training rights are confirmed.

CPU target unit: core-seconds per second. Memory target: canonical memory pages, retained in source units without assuming a page-size conversion. The target is the next contiguous task_usage observation, typically 300 seconds later.

## Held-out test metrics

Persistence predicts that the next observation equals the most recent observation. It remains the baseline and fallback.

| Target | Metric | Persistence | Decision tree | Tree vs baseline |
|---|---|---:|---:|---:|
| CPU | MAE | 0.008394 | 0.011482 | 36.78% worse |
| CPU | RMSE | 0.022057 | 0.018191 | 17.53% better |
| Memory | MAE | 0.001276 | 0.007336 | 474.80% worse |
| Memory | RMSE | 0.004214 | 0.009641 | 128.77% worse |

Test observations: 7,489 per target.

**Decision:** do not promote the tree as AARI's default predictor. It improves CPU RMSE but is worse on CPU MAE and both memory metrics. Keep persistence as the conservative fallback. Do not let this tree control DSA-2 segment sizes.

## Export and footprint

- C export compile/run: PASS.
- C/Python parity maximum absolute difference: 0.0.
- Header: 2,698 bytes.
- Smoke binary: 16,232 bytes.
- Standalone C smoke executable under a 128 MiB address-space limit: 512 KiB peak RSS, exit status 0.
- Offline training runner peak RSS: 352.91 MiB. This is research-host memory, not AARI runtime memory.

The smoke test measures only the tiny inference executable, not full AARI, DSA-1/DSA-2, telemetry, storage, Co-Model or Oracus. The full 128 MB AARI RAM and 200 MB local-storage limits are not yet proven on target hardware.

## 2DSA relationship

- DSA-1 — Data Science & Algorithms: validates/analyses telemetry, prepares features and evaluates predictions.
- DSA-2 — Dynamic Segmentation Algorithm: consumes approved demand estimates to split, schedule, checkpoint and resume tasks.
- AARI ML guides both; the host OS policy remains authoritative.

This experiment does not implement either complete DSA engine.

## Limitations

1. May 2011 data may not generalize to current desktop, mobile or browser workloads.
2. Only one shard was used, not the full trace.
3. Canonical memory pages are not bytes or process RSS.
4. The tree loses to persistence on three of four held-out metrics.
5. No cross-dataset validation, full AARI service, 2DSA implementation, bootable OS or target-device benchmark was performed.

## Next action

Run one follow-up experiment: improve and validate the dual-target predictor against persistence using a small, controlled candidate set and a group-separated held-out test. If no learned model beats persistence reliably, retain deterministic persistence/rules.

**Final status: REAL DATA MODEL TRAINED — RESEARCH BASELINE ONLY**
