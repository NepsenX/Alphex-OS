# UPUP 1B+ Telemetry Training Program

**Goal:** at least **1,000,000,000 unique, valid, deduplicated telemetry observations with usable labels for one declared prediction target**. This is not a parameter count or token count. Synthetic rows never count toward the target.

## Candidate public sources — verify before training

| Source | Published scale / content | Gate |
|---|---|---|
| Azure Public Dataset V2 | Documentation reports about 1.94B five-minute CPU-utilization readings, roughly 156 GB compressed. The schema includes CPU measurements and memory-size categories, not a dynamic memory-usage time series. | Confirm dataset-specific terms and model-training rights; do not infer permission from availability. |
| Google Borg ClusterData 2019 | Eight Borg cells; five-minute CPU usage histograms; approximately 2.4 TiB compressed and distributed through BigQuery. Documentation identifies CC-BY for the data and documentation. | Verify attribution/version and query exact usable row counts; derive other targets only when true labels exist. |
| Alibaba GPU cluster trace | Large six-month GPU-cluster traces covering utilization, requests, devices, topology and networking. | Confirm separate data-file license and terms; a code-repository license does not automatically license the trace data. |

Sources: [Azure V2 documentation](https://github.com/Azure/AzurePublicDataset/blob/master/AzurePublicDatasetV2.md), [Google Borg ClusterData 2019](https://github.com/google/cluster-data), [Alibaba GPU trace dataset](https://github.com/alibaba/clusterdata).

The Azure figures show that a dataset may pass a raw volume threshold while still failing to provide a desired target. Do not describe CPU samples as RAM labels. Do not mix units or time intervals without documented conversion.

## Training gate

- exact dataset revision and retrievable source;
- data licence and explicit model-training permission approved;
- privacy review approved;
- source, rights, privacy, split and deduplication evidence hashes;
- deduplication keys and an audit report;
- unique labelled-row counts and non-empty train/validation/test splits;
- temporal holdout and device/cluster grouping;
- per-target label coverage and immutable shard checksums.

The manifest gate validates evidence metadata; it cannot grant rights or independently prove billions of raw rows. An external audit of ingestion and deduplication remains necessary.

## Reference trainer

`train_streaming.py` is a **single-host, CPU-only, bounded-batch reference trainer** using `StandardScaler.partial_fit` and `SGDRegressor.partial_fit`. It streams normalized CSV shards, checks file SHA-256 and row counts, fits on train only, compares validation/test MAE and RMSE against a declared baseline and exports a research-only artifact. It is not a distributed 1B training cluster or a raw-source adapter.

Example after data normalization and review:

```bash
python research/upup-1b/verify_manifest.py approved-manifest.json --min-unique 1000000000
python research/upup-1b/train_streaming.py --manifest approved-manifest.json --features cpu_recent,cpu_delta --output-dir out/cpu-specialist --batch-size 16384 --epochs 3 --min-unique 1000000000
```

A model is a research candidate only if it beats the baseline on every declared MAE/RMSE validation and test gate. Otherwise keep the baseline. No candidate is automatically promoted into UPUP or kernel control. Distributed training, raw dataset adapters, hardware calibration, drift checks and independent review remain open work.
