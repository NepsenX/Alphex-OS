# AARI-RDP-01 — Real-Data Training and Evaluation Report

**Run date:** 2026-12-29  
**Workflow run:** https://github.com/NepsenX/Alphex-OS/actions/runs/52428767972  
**Result:** Real dataset downloaded, 50,000 samples prepared, one compact model trained/evaluated, C export passed.  
**Release status:** Research baseline only — not approved as the default AARI resource controller.

## 1. Mission result

The AARI-RDP-01 pipeline completed successfully on a real public workload trace. The workflow installed a pinned CPU-only environment, passed a synthetic pipeline/C-export smoke test, downloaded one official Google Borg ClusterData task-usage shard, parsed 323,179 raw records, built 50,000 contiguous next-observation samples, split task groups into train/validation/test sets, trained one multi-output decision tree, compared it against persistence, exported C inference, checked Python/C parity, recompiled the C smoke program and uploaded the artifacts.

A successful workflow proves that the research pipeline and artifacts were produced. It does not prove that the learned model is better than the simple baseline.

## 2. Dataset and provenance

**Selected dataset:** Google Borg ClusterData 2011-2, task_usage table.

- Official description: https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md
- Downloaded shard: https://commondatastorage.googleapis.com/clusterdata-2011-2/task_usage/part-00000-of-00500.csv.gz
- Licence: CC-BY-4.0 — https://creativecommons.org/licenses/by/4.0/
- Downloaded compressed bytes: **91,723,415**
- SHA-256: 841254d3bc4199c26c82890dcd6bc87fcfb1ff23d75be8e39f0337f0ed1c6e28
- Raw rows read: **323,179**
- Valid rows: **323,179**
- Invalid/malformed rows: **0**
- Contiguous next-observation samples built: **50,000**

Google documents this as a 29-day Borg trace from May 2011 covering approximately 12,500 machines. The complete trace is approximately 41 GB compressed; this experiment downloaded only one task_usage shard.

The public catalogue contains 26 candidate sources. Only Google Borg 2011-2 was selected for this training run because its dual CPU/memory measurements and CC-BY training licence were sufficiently clear. Useful Alibaba traces were left catalogue-only because the inspected public pages did not establish clear model-training rights.

## 3. Measurement semantics

The model predicts the next contiguous task_usage observation, typically the next 300-second (five-minute) interval.

- CPU target: mean CPU use in core-seconds per second.
- Memory target: Google canonical memory usage in pages.
- Memory is retained in its source-defined unit. No guessed conversion to bytes is applied.
- Features use two earlier observations from the same task/machine sequence: previous CPU, previous memory, deltas and interval durations.
- No future observation is used as an input feature.

This is task-level workload prediction, not whole-machine or whole-OS memory prediction. It does not estimate Alphex's total 128 MB AARI resident-memory footprint.

## 4. Train/validation/test split

A stable SHA-256 bucket derived from job, task and machine identity assigns each task group to one split. A task group cannot appear in more than one split.

| Split | Samples |
|---|---:|
| Train | 35,084 |
| Validation | 7,427 |
| Test | 7,489 |
| **Total** | **50,000** |

## 5. Model

**Model ID:** AARI-RDP-01  
**Type:** Multi-output DecisionTreeRegressor  
**Parameters:** maximum depth 4; minimum samples per leaf 20; random seed 41  
**Tree size:** 29 nodes  
**Outputs:** next CPU usage and next canonical memory pages.

The model is CPU-only. No GPU was used.

## 6. Held-out test results

The persistence baseline predicts that the next observation equals the latest observed value. It is the required first baseline and must not be discarded merely because a learned model exists.

| Target | Metric | Persistence baseline | Decision tree | Tree vs baseline |
|---|---|---:|---:|---:|
| CPU | MAE | 0.008394 | 0.011482 | 36.78% worse |
| CPU | RMSE | 0.022057 | 0.018191 | 17.53% better |
| Memory | MAE | 0.001276 | 0.007336 | 474.80% worse |
| Memory | RMSE | 0.004214 | 0.009641 | 128.77% worse |

Test observations: 7,489 for each target.

### Interpretation

The decision tree improves CPU RMSE but is worse on CPU MAE. It is substantially worse than persistence on both memory error metrics.

- Do not make the tree the default AARI controller.
- Keep persistence as the current conservative baseline/fallback.
- Do not let this tree control DSA-2 segment sizes yet.
- Retain the tree only as an experimental candidate.
- The next experiment must improve memory prediction and demonstrate reliable gains on held-out workloads before a learned predictor is promoted.

A successful workflow is not the same as a successful model. These metrics are the model-quality result.

## 7. C export and parity

- Generated C header: **2,698 bytes**
- C smoke executable: **16,232 bytes**
- Maximum absolute difference between C and Python prediction: **0.0**
- Export compilation: PASS
- C execution: PASS

The standalone exported C smoke executable was separately run under a 128 MiB address-space limit. In this local measurement its maximum resident set size was **512 KiB** and it exited successfully.

This tests only the tiny generated inference executable. It does not measure the full AARI process, DSA-1/DSA-2, telemetry collectors, logging, storage, Co-Model or Oracus.

## 8. Resource budget and footprint status

The corrected Alphex target is:

| Resource | AARI target |
|---|---:|
| Maximum AARI core RAM | **128 MB** |
| Maximum local ROM/package/state | **200 MB** |
| CPU | Up to maximum capacity permitted by host/device policy |
| GPU | **None** |

The GitHub Actions training process peaked at about **352.91 MiB** on the research runner. This is offline training-host memory, not deployed AARI runtime memory.

The small exported C smoke executable stayed well below 128 MB in the measured run. The complete AARI runtime has not been implemented or benchmarked, so the full 128 MB RAM cap and 200 MB local-storage cap remain unverified.

## 9. 2DSA relationship

- **DSA-1 — Data Science & Algorithms:** validates and analyzes telemetry, prepares features, evaluates the model and determines whether predictions are trustworthy.
- **DSA-2 — Dynamic Segmentation Algorithm:** may consume approved resource estimates to split and schedule tasks, checkpoint verified outputs and resume.
- **AARI ML:** guides both engines, but host OS policy remains authoritative for CPU access, permissions and hard memory limits.

AARI-RDP-01 supplies an experimental demand estimate. It does not implement either DSA engine and is not a privileged scheduler.

## 10. Limitations

1. The Google workload is from May 2011 and may not represent current desktop, mobile or browser-hosted Alphex workloads.
2. Only one shard and 323,179 raw rows were used; the full trace was not downloaded.
3. The model's memory target is canonical pages, not bytes or a direct 128 MB process-memory forecast.
4. The tree loses to persistence on three of the four held-out test metrics and should not control resource scheduling.
5. No second dataset was used for cross-dataset validation.
6. No full AARI service or 2DSA implementation exists in this experiment.
7. No actual Alphex device benchmark was performed.
8. No production-readiness claim is made.

## 11. Recommended next action

Run one narrowly scoped follow-up experiment: **AARI-RDP-02 — Improve and validate the dual-target CPU/RAM predictor against the persistence baseline.** Reproduce these results first, compare compact alternatives using train/validation-only selection and group-separated held-out tests, and only accept a learned model if it improves both CPU and memory metrics reliably. If no model meets that standard, retain the deterministic persistence/rule-based fallback.

## 12. Artifact

The GitHub Actions artifact for this successful run:

- Artifact name: AARI-RDP-01-training
- Artifact ID: 18104619710
- Artifact SHA-256: 86c2bd59261ea2d15f0da3b7183b889287e6912a78b99c138fd75a730d166983
- Contents: metrics, model manifest, generated C header, C smoke source/binary, prepared 2,000-row sample and source checksum.
- Raw source data is not included in the artifact or repository.

---

**Final status: REAL DATA MODEL TRAINED — RESEARCH BASELINE ONLY**
