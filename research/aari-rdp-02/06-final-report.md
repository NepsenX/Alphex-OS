# 06 — Final Report: AARI-RDP-02

**Mission:** improve or correctly reject the AARI-RDP-01 CPU/RAM predictor.

## Final status

**BLOCKED — SOURCE OR REPRODUCTION FAILED**

The Google ClusterData shard could not be downloaded from this sandbox (`commondatastorage.googleapis.com` failed TLS; the GitHub artifact blob host is unreachable). The baseline was not reproduced, and no new model comparison could be run on real data. The only verified new work is the persistence fallback reference, validated on synthetic data.

## Answers

1. **Was AARI-RDP-01 reproduced?** No. Blocked at step 1 (source download). The recorded metrics were not re-derived. See `01-reproduction-report.md`.
2. **Why did the tree lose to persistence on memory?** Not determined. No diagnostic was possible without data. Any explanation is untested. Do not treat hypotheses as findings.
3. **Which method was best for CPU and memory?** From the recorded AARI-RDP-01 table only: persistence has the lower MAE on both targets. The tree has the lower CPU RMSE. Other candidates were not evaluated in this run.
4. **Did any single method reliably improve both?** No, based on the recorded evidence. The tree improves only CPU RMSE. This was not re-verified.
5. **Which strategy should DSA-1 / DSA-2 consume?** The persistence fallback, with conservative handling of invalid input. The tree must not control DSA. See `04-selected-model-report.md`.
6. **Did C parity pass?** Yes, for the persistence reference only, on 140 **synthetic** samples with 0 mismatches. Real-data parity was not tested. See `05-c-parity-report.md`.
7. **Actual model/binary size, latency and measured RSS?**
   - Persistence reference: 16,576-byte binary; state 0 bytes; 7.473 ns per prediction; 884 KiB peak RSS of the bench process.
   - Tree smoke executable from AARI-RDP-01 (recorded, not re-measured): 16,232 bytes; 512 KiB peak RSS.
8. **Was the full 128 MB AARI process measured?** No. Only the persistence reference binary was measured. See `05-footprint-report.md`.
9. **What remains before the selected strategy can be used?**
   - Unblock the source (network access, a mirror with the same SHA-256, or a CI run that returns artifacts).
   - Reproduce the AARI-RDP-01 baseline within tolerance.
   - Run steps 2 to 4 (diagnostics, the candidate set, a single held-out evaluation with group split).
   - Repeat C parity on real data.
   - Measure the full AARI process on target hardware against 128 MB RAM and 200 MB storage.
   - Review the a-priori sanity bounds in the C code.
   - Keep the Google CC-BY-4.0 attribution with any shipped artifact.

## Package

| File | Status |
|---|---|
| `01-reproduction-report.md` | Created: BLOCKED |
| `02-diagnostic-analysis.md` | NOT_CREATED (see `NOT_CREATED.md`) |
| `03-candidate-comparison.csv` | NOT_CREATED (see `NOT_CREATED.md`) |
| `03-validation-metrics.json` | NOT_CREATED (see `NOT_CREATED.md`) |
| `04-selected-model-report.md` | Created: persistence fallback, carried forward, not re-validated |
| `04-model-or-fallback/` | Created: persistence C reference, Python reference, synthetic parity outputs |
| `05-c-parity-report.md` | Created: PASS on synthetic data |
| `05-footprint-report.md` | Created: component measurement only |
| `06-final-report.md` | Created (this file) |
| `SHA256SUMS.txt` | Created |
| `AARI-RDP-02-bundle.zip` | Created |

No pull request was opened or merged, as the mission requires.
