# Normalized telemetry row schema

Each CSV shard contains one target-specific, normalized observation row. Required columns:

- `event_id`: stable source-event identity for deduplication;
- `device_group`: device/cluster grouping key used to avoid leakage;
- `timestamp_ns`: monotonic or documented normalized timestamp;
- `split`: exactly `train`, `validation` or `test`;
- `baseline`: a declared non-ML prediction baseline for the target;
- `target`: measured next-window label;
- one or more declared numeric feature columns.

No synthetic labels, future-derived features, hidden zero-filling or implied conversions. Feature units, sampling interval, timezone/clock source and target horizon must be documented in the dataset adapter's notes. Group and temporal splits are created upstream and audited before the manifest passes.

Each manifest shard declares relative `path`, `split`, exact `rows` and SHA-256. The trainer verifies the digest, row count, schema and per-row split while streaming in bounded batches. Keep source files, normalized shards, dedup report, licence evidence, privacy review and split audit versioned separately.
