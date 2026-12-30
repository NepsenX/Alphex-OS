#!/usr/bin/env python3
"""Evidence gate for a 1B+ UPUP telemetry corpus. It verifies claims, not legal truth."""
from __future__ import annotations
import argparse, hashlib, json, re, sys
from pathlib import Path

SHA = re.compile(r"^[0-9a-f]{64}$")

class GateError(ValueError): pass

def need(ok: bool, message: str) -> None:
    if not ok: raise GateError(message)

def validate(m: dict, minimum: int) -> dict:
    need(isinstance(m, dict) and m.get("manifest_version") == 1, "manifest_version must be 1")
    for key in ("dataset_id", "source_url", "source_revision", "target_name", "grouping_key"):
        need(isinstance(m.get(key), str) and m[key].strip(), f"{key} is required")
    need(m["source_url"].startswith(("https://", "s3://", "gs://", "az://")), "source_url must be retrievable")
    need(m.get("data_license", "UNVERIFIED").upper() != "UNVERIFIED", "exact data license/terms required")
    need(m.get("license_review_status") == "approved" and m.get("training_use_allowed") is True,
         "data training rights not approved")
    need(m.get("privacy_review_status") == "approved", "privacy review not approved")
    for key in ("source_manifest_sha256", "split_audit_sha256", "license_evidence_sha256", "privacy_evidence_sha256"):
        need(isinstance(m.get(key), str) and SHA.fullmatch(m[key]) is not None, f"{key} must be SHA-256")
    d = m.get("deduplication")
    need(isinstance(d, dict) and d.get("status") == "verified", "deduplication audit missing")
    need(isinstance(d.get("key_fields"), list) and len(d["key_fields"]) > 0, "dedup key fields required")
    need(isinstance(d.get("report_sha256"), str) and SHA.fullmatch(d["report_sha256"]) is not None,
         "dedup report SHA-256 required")
    c = m.get("counts")
    need(isinstance(c, dict), "counts object required")
    for k in ("unique_valid_total", "train", "validation", "test"):
        need(isinstance(c.get(k), int) and not isinstance(c[k], bool) and c[k] >= 0, f"invalid count: {k}")
    need(c["train"] + c["validation"] + c["test"] == c["unique_valid_total"], "split counts do not sum")
    need(c["unique_valid_total"] >= minimum, f"fewer than {minimum:,} unique valid rows")
    need(c["train"] > c["validation"] > 0 and c["test"] > 0, "train/validation/test must be non-empty")
    need(m.get("temporal_holdout") is True, "temporal holdout audit is required")
    shards = m.get("shards")
    need(isinstance(shards, list) and len(shards) > 0, "normalized shard list required")
    totals = {"train": 0, "validation": 0, "test": 0}
    for i, s in enumerate(shards):
        need(isinstance(s, dict), f"shard {i} must be an object")
        need(isinstance(s.get("path"), str) and s["path"].strip(), f"shard {i} path required")
        need(s.get("split") in totals, f"shard {i} has invalid split")
        need(isinstance(s.get("rows"), int) and not isinstance(s["rows"], bool) and s["rows"] > 0,
             f"shard {i} rows must be positive integer")
        need(isinstance(s.get("sha256"), str) and SHA.fullmatch(s["sha256"]) is not None,
             f"shard {i} SHA-256 required")
        totals[s["split"]] += s["rows"]
    need(totals == {k: c[k] for k in totals}, "shard totals differ from declared split counts")
    targets = m.get("target_counts")
    need(isinstance(targets, dict) and targets.get(m["target_name"]) == c["unique_valid_total"],
         "target-specific labelled-row count must equal unique valid total")
    return {"status": "MANIFEST_GATE_PASS", "dataset_id": m["dataset_id"],
            "unique_valid_rows": c["unique_valid_total"], "minimum": minimum,
            "split_counts": totals, "target": m["target_name"],
            "note": "Metadata gate only; auditors must verify the actual source, rights, rows, and deduplication."}

def self_test() -> int:
    h = hashlib.sha256(b"test-evidence").hexdigest()
    m = {"manifest_version": 1, "dataset_id": "fixture", "source_url": "https://example.org/data",
         "source_revision": "v1", "target_name": "cpu_next", "grouping_key": "device",
         "data_license": "CC-BY-4.0", "license_review_status": "approved", "training_use_allowed": True,
         "privacy_review_status": "approved", "source_manifest_sha256": h, "split_audit_sha256": h,
         "license_evidence_sha256": h, "privacy_evidence_sha256": h, "temporal_holdout": True,
         "deduplication": {"status": "verified", "key_fields": ["device", "time"], "report_sha256": h},
         "counts": {"unique_valid_total": 100, "train": 70, "validation": 15, "test": 15},
         "target_counts": {"cpu_next": 100},
         "shards": [{"path": "train.csv", "split": "train", "rows": 70, "sha256": h},
                    {"path": "validation.csv", "split": "validation", "rows": 15, "sha256": h},
                    {"path": "test.csv", "split": "test", "rows": 15, "sha256": h}]}
    validate(m, 100)
    for field, value in (("license_review_status", "pending"), ("privacy_review_status", "pending"),
                         ("training_use_allowed", False)):
        bad = dict(m); bad[field] = value
        try: validate(bad, 100)
        except GateError: continue
        raise GateError(f"self-test accepted {field}={value}")
    bad = dict(m); bad["counts"] = dict(m["counts"], train=True)
    try: validate(bad, 100)
    except GateError: pass
    else: raise GateError("self-test accepted boolean row count")
    print("UPUP_MANIFEST_GATE_SELF_TEST=PASS")
    return 0

def main() -> int:
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("manifest", nargs="?", type=Path)
    p.add_argument("--min-unique", type=int, default=1_000_000_000)
    p.add_argument("--self-test", action="store_true")
    a = p.parse_args()
    if a.min_unique < 1: p.error("--min-unique must be positive")
    if a.self_test: return self_test()
    if not a.manifest: p.error("manifest path required")
    try: result = validate(json.loads(a.manifest.read_text(encoding="utf-8")), a.min_unique)
    except (OSError, json.JSONDecodeError, GateError) as e:
        print(f"UPUP_MANIFEST_GATE=REJECTED: {e}", file=sys.stderr); return 1
    print(json.dumps(result, indent=2, sort_keys=True)); return 0

if __name__ == "__main__": raise SystemExit(main())
