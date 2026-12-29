# 05 — C Parity Report (AARI-RDP-02)

**Result: PASS (synthetic data only)**

## What was tested

- Component: persistence fallback, `04-model-or-fallback/persistence_predictor.c`.
- Python reference: `04-model-or-fallback/persistence_reference.py`.
- Inputs: 140 fixed synthetic samples generated with seed 41, stored in `04-model-or-fallback/parity_samples_synthetic.csv`.
  - 120 valid samples, 20 invalid samples (NaN, negative values, zero duration, out-of-range sampling rate).
- Result file: `04-model-or-fallback/parity_results.csv` (per sample, with status, CPU and memory values from both implementations and a match flag).
- Summary: `04-model-or-fallback/parity_summary.json`.

## Build

```
gcc -std=c11 -O2 -Wall -Wextra -Werror persistence_predictor.c -o persistence_predictor
```

Compiled with zero warnings and zero errors.

## Result

| Metric | Value |
|---|---:|
| Total samples | 140 |
| Valid | 120 |
| Invalid (must return status 1, outputs 0) | 20 |
| Mismatches (status, CPU or memory) | **0** |
| Comparison | exact equality of IEEE-754 doubles, via `%.17g` round trip |

## Caveats

- These are **synthetic** samples. They verify that the C and Python implementations agree. They do **not** verify prediction accuracy on real traces.
- No learned model was exported, so no learned-model parity was tested.
- Real-data parity must be repeated after the source is unblocked (see `01-reproduction-report.md`).
