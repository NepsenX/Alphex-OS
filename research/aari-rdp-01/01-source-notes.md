# AARI-RDP-01 — Public CPU/RAM Dataset Audit

**Checked:** 2026-12-29. **Catalogue:** 26 candidate sources are recorded in the companion JSONL and CSV files.

## Selected source: Google Borg ClusterData 2011-2

Official publisher page: https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md

Google documents a 29-day Borg workload trace from May 2011 covering about 12,500 machines. The task_usage table contains start/end times, job/task/machine identifiers, mean CPU usage, and canonical memory usage. Measurement intervals are usually 300 seconds. The trace is published as timestamp-sorted, headerless, gzip-compressed CSV shards. The complete trace is approximately 41 GB compressed. Google makes the trace and its documentation available under CC-BY.

The training workflow downloads only the first task_usage shard and caps parsing at 1.5 million raw rows. It records the exact downloaded shard SHA-256 and does not commit raw trace data to this repository.

### Source measurement semantics

- CPU: mean CPU use in core-seconds per second.
- Memory: canonical memory usage, defined by the schema as user-accessible pages including page cache (excluding some pages marked stale).
- Time: start/end timestamps in microseconds; typical usage window is 300 seconds.
- Missing measurements do not necessarily mean a task stopped.
- Use mean CPU and canonical-memory columns only; do not train on CPI/MAI or derived maxima.

Memory is retained in the source unit (canonical pages). No assumed page-size-to-byte conversion is applied.

## Dataset comparison

Alibaba 2017 and 2018 traces provide actual CPU/memory utilization. Alibaba's 2021 microservices trace is particularly promising: it documents 30-second CPU/memory samples for 1,300+ bare-metal nodes and 90,000+ containers. However, the public programme pages inspected do not specify a clear CC-BY/SPDX training licence, so these datasets remain catalogue-only until permission is confirmed.

Azure VM 2017/2019 datasets have large CPU time series but memory is VM capacity metadata, not measured consumption. Azure Functions 2019 includes memory allocation samples but no CPU usage target. Azure Pod 2026 includes requested CPU/memory rather than actual usage. The catalogue distinguishes these from measured dual-target datasets.

## Model scope

The initial predictor uses two prior observations from the same task on the same machine to predict the next contiguous task_usage observation (normally the next five-minute window). Train, validation and test are split by a stable hash of job/task/machine IDs so one task group cannot leak across splits. A persistence baseline is compared with one shallow multi-output DecisionTreeRegressor. A generated C header is tested for prediction parity with Python.

The CI training host's memory use is not reported as AARI runtime memory. A separate future target-device test must prove that the full AARI core stays under 128 MB.

## Attribution

Google Borg ClusterData 2011-2, John Wilkes and Charles Reiss. Licence: CC-BY 4.0. https://creativecommons.org/licenses/by/4.0/

Raw trace shards are fetched at CI run time rather than redistributed in this repository.
