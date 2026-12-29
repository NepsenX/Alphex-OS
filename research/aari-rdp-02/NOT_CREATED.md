# NOT_CREATED items (AARI-RDP-02)

These items were not created because they require real trace data that could not be obtained (see `01-reproduction-report.md`). No placeholder or empty files were written.

| Item | Status | Reason |
|---|---|---|
| `02-diagnostic-analysis.md` | NOT_CREATED | Requires value distributions, per-task counts and group shift from the real 50,000-sample dataset. Source download blocked. |
| `03-candidate-comparison.csv` | NOT_CREATED | Requires training and held-out evaluation of the candidate set on real data. Source download blocked. |
| `03-validation-metrics.json` | NOT_CREATED | Requires validation-split metrics on real data. Source download blocked. |

Required to unblock: network access to `commondatastorage.googleapis.com` (or a mirror with SHA-256 `841254d3bc4199c26c82890dcd6bc87fcfb1ff23d75be8e39f0337f0ed1c6e28`), or a CI run that returns the artifacts.
