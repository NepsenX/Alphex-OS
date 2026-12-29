# 01 — Reproduction Report (AARI-RDP-02)

**Status: NOT REPRODUCED — BLOCKED (source download failed in this sandbox)**

## Goal

Reproduce the AARI-RDP-01 baseline (Google Borg ClusterData 2011-2, `part-00000-of-00500.csv.gz`, first 1.5M raw rows, 50,000 samples, seed 41, SHA-256 group split) with the same parser, caps and metrics.

## What was attempted

| # | Action | Result |
|---|---|---|
| 1 | `curl` the official shard `https://commondatastorage.googleapis.com/clusterdata-2011-2/task_usage/part-00000-of-00500.csv.gz` | **Failed**: `SSL_ERROR_SYSCALL` (curl exit 35). Host is not on this sandbox's outbound allowlist (allowed: github.com, codeload.github.com, api.github.com, registry.npmjs.org, pypi.org, files.pythonhosted.org). |
| 2 | Download the AARI-RDP-01 workflow artifact (`AARI-RDP-01-training`, run `52428767972`, 44,484 bytes, not expired) via `gh run download` | **Failed**: artifact storage host `productionresultssa5.blob.core.windows.net` is not reachable (HTTP `000`, then `EOF`). The GitHub API itself is reachable. |
| 3 | Read the prior research files from the draft branch `design/alphex-multiplatform-aari` (commit `0ca5811`, PR #8 DRAFT) via `git show` | **OK**: `research/aari-rdp-01/train.py`, `research/aari-rdp-01/01-source-notes.md`, `research/aari-rdp-01/01-dataset-catalogue.jsonl`, `research/aari-rdp-01-results/metrics.json`, `research/aari-rdp-01-results/06-final-report.md`, `research/aari-rdp-01-results/aari_rdp01_model.h`, `ARCHITECTURE.md`. These files are not on the current branch. Nothing was copied into the working branch except this package. |

## Consequence

- The raw trace was **not** downloaded. Its SHA-256 (`841254d3bc4199c26c82890dcd6bc87fcfb1ff23d75be8e39f0337f0ed1c6e28`) and size (`91,723,415` bytes) are **recorded** in `metrics.json` from the earlier run. They were **not verified** here.
- The row counts (`323,179` raw/valid, `50,000` samples), split counts (`35,084 / 7,427 / 7,489`) and test metrics are **recorded** values from the earlier run. They were **not reproduced** here.
- No fallback data was substituted. No unverified data was used.
- The `prepared_sample.csv` from the workflow artifact could not be fetched, so no group identifiers were available either. A valid group-separated comparison is therefore impossible in this run.

## Recorded baseline (quoted from `metrics.json`, NOT re-verified)

| Target | Metric | Persistence | Decision tree |
|---|---|---:|---:|
| CPU | MAE | 0.008394213724 | 0.011481655730 |
| CPU | RMSE | 0.022056692971 | 0.018190570677 |
| Memory (canonical pages) | MAE | 0.001276270276 | 0.007335981764 |
| Memory (canonical pages) | RMSE | 0.004214264951 | 0.009640867780 |

## Tolerance and verdict

Reproduction tolerance was defined as "identical counts and metrics to 6 significant digits". **No comparison was possible**, so the verdict is **BLOCKED**, not PASS.

## Unblock requirements

1. Network access to `commondatastorage.googleapis.com` (or a mirror with the same SHA-256), **or**
2. Network access to `productionresultssa5.blob.core.windows.net`, so the artifact can be downloaded, **or**
3. A CI run that is allowed to download the shard (for example the existing workflow on a GitHub-hosted runner), with its outputs returned as artifacts.

Attribution: Google Borg ClusterData 2011-2, John Wilkes and Charles Reiss, CC-BY-4.0 (https://creativecommons.org/licenses/by/4.0/). Source documentation: https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md
