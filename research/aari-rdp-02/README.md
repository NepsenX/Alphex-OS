# AARI-RDP-02 Research Package

**Overall status: BLOCKED for real-trace reproduction. Synthetic C/Python parity passed. No new learned model was trained or selected by this branch experiment.**

This package is retained for research history and must not be confused with the separate GitHub-hosted RDP-02 run reported by the main AARI workflow.

## Contents

- 01-reproduction-report.md — records why the source trace and previous artifact could not be downloaded in that sandbox.
- 04-model-or-fallback/ — deterministic persistence fallback implementation and synthetic parity fixtures/results.
- 04-selected-model-report.md — persistence fallback decision carried forward from prior recorded results.
- 05-c-parity-report.md — exact C/Python parity on 140 synthetic samples only.
- 05-footprint-report.md — standalone predictor component measurement, not full AARI measurement.
- 06-final-report.md — final blocked-status summary.
- NOT_CREATED.md — explicitly lists the real-data diagnostics and model-comparison outputs that were not created.
- SHA256SUMS.txt — hashes for the text/CSV/JSON report files.
- AARI-RDP-02-bundle.zip — source branch's original report bundle.

## Interpretation

The report's PASS applies only to deterministic C/Python output parity on synthetic examples. It does not mean the Google Borg trace was reproduced, real-data prediction quality improved, or the complete AARI system met its memory/storage target.

The separate AARI-RDP-02 GitHub Actions experiment has its own metrics and selection decision. Always cite the corresponding run and report rather than combining measurements from these two attempts.
