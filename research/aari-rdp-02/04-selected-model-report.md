# 04 — Selected Model Report (AARI-RDP-02)

**Selection: persistence fallback (deterministic). No learned model selected.**

**Evidence level: carried forward from AARI-RDP-01 recorded metrics. Not re-validated in this run.** Steps 2 to 4 of the mission (diagnostics, candidate comparison, held-out evaluation) were **not performed** because the source data could not be obtained (see `01-reproduction-report.md`).

## Decision rule (from the mission)

A learned model is selected only if it improves CPU and memory MAE reliably, without severe RMSE regression, on held-out groups. Otherwise persistence or a deterministic hybrid fallback is selected.

## Application

| Candidate | Evidence available | Decision |
|---|---|---|
| Persistence (`next = last observed`) | Recorded test MAE is the lowest on both targets (AARI-RDP-01) | **Selected** as the fallback |
| Decision tree, depth 4 (AARI-RDP-01) | Recorded: CPU MAE worse (+36.78%), memory MAE much worse (+474.80%), memory RMSE worse (+128.77%); CPU RMSE better (-17.53%) | **Rejected** for control use |
| Two-point moving average, validation-tuned EWMA, ridge regression, shallow tree, extra candidate | Not evaluated (no data) | **Not decided** |

## Recommended strategy for DSA-1 / DSA-2

- **DSA-1 (analysis, evaluation):** may read the persistence estimate as a baseline only.
- **DSA-2 (segmentation):** may use the persistence estimate for segment sizing only after the OS policy gate approves it. An estimate is treated as "unknown" whenever the predictor returns `AARI_P_INVALID`, and the caller then uses its own safe default.
- **No predictor** may change CPU quotas, kill processes, change kernel settings or bypass OS policy.

## Implementation

- C reference: `04-model-or-fallback/persistence_predictor.c` and `persistence_predictor.h`.
- Python reference: `04-model-or-fallback/persistence_reference.py`.
- Parity: `05-c-parity-report.md` (synthetic data only).

## Limits

- The persistence estimate has no learning and cannot adapt to new workloads. Its accuracy on Alphex devices is unknown.
- The 2011 Google trace does not prove generalization to any Alphex device.
- Sanity bounds in the C code are a-priori limits, not fitted to data, and must be reviewed before production use.
