#!/usr/bin/env python3
"""AARI-RDP-02 persistence fallback — Python reference and C parity check.

Uses SYNTHETIC fixed samples only (seed 41). Real Google trace data is NOT used
here because the source could not be downloaded in this run (see 01-reproduction-report.md).

Usage:
    python3 persistence_reference.py --workdir <dir>
Writes samples.csv, parity_results.csv and parity_summary.json into <dir>.
"""
from __future__ import annotations

import argparse
import json
import math
import random
import subprocess
from pathlib import Path

FEATURES = 9
CPU_MAX, MEM_MAX, DUR_MAX, RATE_MAX = 16.0, 1.0e12, 420.0, 300.0


def is_valid(x):
    if len(x) != FEATURES or any(not math.isfinite(v) for v in x):
        return False
    if not (0.0 <= x[0] <= CPU_MAX and 0.0 <= x[1] <= CPU_MAX):
        return False
    if not (0.0 <= x[2] <= MEM_MAX and 0.0 <= x[3] <= MEM_MAX):
        return False
    if not (0.0 < x[6] <= DUR_MAX and 0.0 < x[7] <= DUR_MAX):
        return False
    if not (0.0 < x[8] <= RATE_MAX):
        return False
    return True


def predict(x):
    """Return (status, cpu, mem). status 0 = OK, 1 = invalid (outputs 0.0)."""
    if not is_valid(x):
        return 1, 0.0, 0.0
    return 0, float(x[1]), float(x[3])


def make_samples(seed: int = 41, valid: int = 120, invalid: int = 20):
    rng = random.Random(seed)
    rows = []
    for _ in range(valid):
        cpu2, cpu1 = rng.uniform(0, 1.5), rng.uniform(0, 1.5)
        mem2, mem1 = rng.uniform(0, 5e6), rng.uniform(0, 5e6)
        rows.append([cpu2, cpu1, mem2, mem1, cpu1 - cpu2, mem1 - mem2,
                     rng.uniform(1, 420), rng.uniform(1, 420), rng.uniform(1, 300)])
    bad_templates = [
        [float("nan")] + [0.1] * 8,
        [0.1, -0.2, 1.0, 1.0, 0.0, 0.0, 300.0, 300.0, 300.0],
        [0.1, 0.1, 1.0, 1.0, 0.0, 0.0, 0.0, 300.0, 300.0],
        [0.1, 0.1, 1.0, 1.0, 0.0, 0.0, 300.0, 300.0, 1000.0],
        [0.1, 99.0, 1.0, 1.0, 0.0, 0.0, 300.0, 300.0, 300.0],
    ]
    for i in range(invalid):
        rows.append(list(bad_templates[i % len(bad_templates)]))
    return rows


def fmt(v):
    return "nan" if math.isnan(v) else repr(float(v))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--workdir", type=Path, required=True)
    ap.add_argument("--binary", type=Path, required=True)
    a = ap.parse_args()
    a.workdir.mkdir(parents=True, exist_ok=True)

    samples = make_samples()
    csv_in = a.workdir / "samples.csv"
    csv_in.write_text("\n".join(",".join(fmt(v) for v in r) for r in samples) + "\n")

    run = subprocess.run([str(a.binary), "parity"], input=csv_in.read_text(),
                         capture_output=True, text=True, check=True)
    c_lines = run.stdout.strip().splitlines()
    assert len(c_lines) == len(samples), "C output count mismatch"

    mismatches = 0
    rows_out = ["index,py_status,c_status,py_cpu,c_cpu,py_mem,c_mem,match"]
    for i, (r, line) in enumerate(zip(samples, c_lines)):
        ps, pc, pm = predict(r)
        cs_s, cc_s, cm_s = line.split(",")
        cs, cc, cm = int(cs_s), float(cc_s), float(cm_s)
        match = (ps == cs) and (pc == cc) and (pm == cm)
        mismatches += 0 if match else 1
        rows_out.append(f"{i},{ps},{cs},{pc!r},{cc!r},{pm!r},{cm!r},{int(match)}")

    valid_n = sum(1 for r in samples if is_valid(r))
    summary = {
        "data": "SYNTHETIC_FIXED_SAMPLES_SEED_41_NOT_REAL_TRACE",
        "total_samples": len(samples),
        "valid_samples": valid_n,
        "invalid_samples": len(samples) - valid_n,
        "mismatches": mismatches,
        "status": "PASS" if mismatches == 0 else "FAIL",
    }
    (a.workdir / "parity_results.csv").write_text("\n".join(rows_out) + "\n")
    (a.workdir / "parity_summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps(summary, indent=2))
    return 0 if mismatches == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
