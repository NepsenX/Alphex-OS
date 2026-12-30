#!/usr/bin/env python3
"""CPU-only bounded-memory SGD trainer for normalized UPUP telemetry CSV shards."""
from __future__ import annotations
import argparse, csv, hashlib, json, math, random, sys, tempfile
from collections import defaultdict
from pathlib import Path
from typing import Iterator
import joblib
import numpy as np
from sklearn.linear_model import SGDRegressor
from sklearn.preprocessing import StandardScaler
from verify_manifest import validate, GateError

REQUIRED = {"event_id", "device_group", "timestamp_ns", "split", "baseline", "target"}

class TrainError(RuntimeError): pass

def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1024 * 1024), b""): h.update(block)
    return h.hexdigest()

def shards_for(manifest_path: Path, manifest: dict) -> list[dict]:
    root = manifest_path.resolve().parent
    result = []
    for item in manifest["shards"]:
        p = (root / item["path"]).resolve()
        if not p.is_relative_to(root): raise TrainError("shard path escapes manifest directory")
        if not p.is_file(): raise TrainError(f"missing shard: {p}")
        if sha256_file(p) != item["sha256"]: raise TrainError(f"SHA-256 mismatch: {p}")
        result.append({**item, "resolved": p})
    return result

def batches(shards: list[dict], split: str, features: list[str], size: int) -> Iterator[tuple[np.ndarray,np.ndarray,np.ndarray]]:
    required = REQUIRED | set(features)
    for shard in shards:
        if shard["split"] != split: continue
        path = shard["resolved"]
        rows = 0; xs=[]; ys=[]; bs=[]
        with path.open("r", encoding="utf-8", newline="") as f:
            reader = csv.DictReader(f)
            missing = required - set(reader.fieldnames or [])
            if missing: raise TrainError(f"{path}: missing columns {sorted(missing)}")
            for line, row in enumerate(reader, start=2):
                rows += 1
                if row["split"] != split: raise TrainError(f"{path}:{line}: row split differs from manifest")
                if not row["event_id"].strip() or not row["device_group"].strip():
                    raise TrainError(f"{path}:{line}: missing event/device identity")
                try:
                    ts=int(row["timestamp_ns"]); y=float(row["target"]); b=float(row["baseline"])
                    x=[float(row[k]) for k in features]
                except (ValueError, KeyError) as e: raise TrainError(f"{path}:{line}: invalid numeric field: {e}") from e
                vals=x+[y,b]
                if ts < 0 or not all(math.isfinite(v) for v in vals):
                    raise TrainError(f"{path}:{line}: non-finite or invalid observation")
                xs.append(x); ys.append(y); bs.append(b)
                if len(ys) >= size:
                    yield np.asarray(xs, dtype=np.float64), np.asarray(ys), np.asarray(bs)
                    xs.clear(); ys.clear(); bs.clear()
        if rows != shard["rows"]: raise TrainError(f"{path}: row count {rows} != {shard['rows']}")
        if ys: yield np.asarray(xs,dtype=np.float64), np.asarray(ys), np.asarray(bs)

def metrics(model, scaler, shards, features, split, batch_size):
    n=0; sums={"model_abs":0.0,"model_sq":0.0,"base_abs":0.0,"base_sq":0.0}
    for x,y,b in batches(shards, split, features, batch_size):
        p=model.predict(scaler.transform(x)); n += len(y)
        sums["model_abs"] += float(np.abs(p-y).sum()); sums["model_sq"] += float(np.square(p-y).sum())
        sums["base_abs"] += float(np.abs(b-y).sum()); sums["base_sq"] += float(np.square(b-y).sum())
    if not n: raise TrainError(f"split has no rows: {split}")
    return {"rows":n, "model_mae":sums["model_abs"]/n, "model_rmse":math.sqrt(sums["model_sq"]/n),
            "baseline_mae":sums["base_abs"]/n, "baseline_rmse":math.sqrt(sums["base_sq"]/n)}

def train(manifest_path: Path, features: list[str], out: Path, batch_size: int,
          epochs: int, seed: int, minimum: int) -> dict:
    manifest=json.loads(manifest_path.read_text(encoding="utf-8"))
    validate(manifest, minimum)
    if not features or len(set(features)) != len(features): raise TrainError("features must be unique and non-empty")
    shards=shards_for(manifest_path, manifest)
    scaler=StandardScaler()
    for x,_,_ in batches(shards,"train",features,batch_size): scaler.partial_fit(x)
    model=SGDRegressor(loss="squared_error", penalty="l2", alpha=1e-5,
                       learning_rate="invscaling", eta0=0.01, power_t=0.25,
                       random_state=seed, average=True)
    for epoch in range(epochs):
        seen=0
        for x,y,_ in batches(shards,"train",features,batch_size):
            model.partial_fit(scaler.transform(x),y); seen += len(y)
        if seen != manifest["counts"]["train"]: raise TrainError("training pass row count mismatch")
    scores={s:metrics(model,scaler,shards,features,s,batch_size) for s in ("validation","test")}
    beats=all(scores[s]["model_"+m] < scores[s]["baseline_"+m] for s in scores for m in ("mae","rmse"))
    out.mkdir(parents=True,exist_ok=True)
    artifact=out/"upup_specialist.joblib"
    joblib.dump({"scaler":scaler,"model":model,"features":features,"target":manifest["target_name"]},artifact,compress=3)
    result={"status":"RESEARCH_CANDIDATE" if beats else "REJECTED_KEEP_BASELINE",
            "dataset_id":manifest["dataset_id"],"unique_valid_rows":manifest["counts"]["unique_valid_total"],
            "target":manifest["target_name"],"features":features,"batch_size":batch_size,"epochs":epochs,
            "metrics":scores,"beats_baseline_on_all_gates":beats,"artifact":artifact.name,
            "artifact_bytes":artifact.stat().st_size,
            "authority":"research only; UPUP hints remain advisory; kernel policy is authoritative"}
    (out/"metrics.json").write_text(json.dumps(result,indent=2,sort_keys=True),encoding="utf-8")
    return result

def self_test() -> int:
    with tempfile.TemporaryDirectory(prefix="upup-trainer-") as tmp:
        root=Path(tmp); rng=random.Random(11); rows_by={"train":[],"validation":[],"test":[]}
        # Distinct synthetic device groups for each split; fixture rows are never training evidence.
        for i in range(1200):
            split="train" if i<800 else "validation" if i<1000 else "test"
            x=(i%100)/100.0; target=0.8*x+0.1; baseline=0.5
            rows_by[split].append({"event_id":f"e{i}","device_group":f"g{i//10}",
                "timestamp_ns":str(1_000_000+i*1000),"split":split,"baseline":str(baseline),
                "target":str(target),"cpu_feature":str(x)})
        shards=[]; counts={}
        for split,rows in rows_by.items():
            p=root/f"{split}.csv"
            with p.open("w",newline="",encoding="utf-8") as f:
                w=csv.DictWriter(f,fieldnames=list(rows[0])); w.writeheader(); w.writerows(rows)
            shards.append({"path":p.name,"split":split,"rows":len(rows),"sha256":sha256_file(p)})
            counts[split]=len(rows)
        h=hashlib.sha256(b"fixture evidence").hexdigest()
        manifest={"manifest_version":1,"dataset_id":"synthetic-self-test-only",
          "source_url":"https://example.org/synthetic-fixture","source_revision":"self-test-v1",
          "target_name":"target","grouping_key":"device_group","data_license":"CC0-1.0",
          "license_review_status":"approved","training_use_allowed":True,"privacy_review_status":"approved",
          "source_manifest_sha256":hashlib.sha256(json.dumps(shards,sort_keys=True,separators=(",",":")).encode()).hexdigest(),
          "split_audit_sha256":h,"license_evidence_sha256":h,"privacy_evidence_sha256":h,
          "deduplication":{"status":"verified","key_fields":["event_id"],"report_sha256":h},
          "counts":{"unique_valid_total":sum(counts.values()),**counts},"target_counts":{"target":sum(counts.values())},
          "target_name":"target","temporal_holdout":True,"shards":shards}
        mp=root/"manifest.json"; mp.write_text(json.dumps(manifest),encoding="utf-8")
        result=train(mp,["cpu_feature"],root/"out",128,8,41,100)
        if result["status"]!="RESEARCH_CANDIDATE": raise TrainError("synthetic smoke model failed its fixture baseline")
    print("UPUP_STREAMING_TRAINER_SELF_TEST=PASS")
    return 0

def main() -> int:
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--manifest",type=Path); p.add_argument("--features",help="comma-separated normalized numeric features")
    p.add_argument("--output-dir",type=Path); p.add_argument("--batch-size",type=int,default=16384)
    p.add_argument("--epochs",type=int,default=3); p.add_argument("--seed",type=int,default=41)
    p.add_argument("--min-unique",type=int,default=1_000_000_000); p.add_argument("--self-test",action="store_true")
    a=p.parse_args()
    if a.self_test: return self_test()
    if not a.manifest or not a.features or not a.output_dir: p.error("--manifest, --features and --output-dir are required")
    if not 1<=a.batch_size<=1_000_000 or not 1<=a.epochs<=100: p.error("batch-size or epochs out of range")
    try: result=train(a.manifest,[x.strip() for x in a.features.split(",") if x.strip()],a.output_dir,a.batch_size,a.epochs,a.seed,a.min_unique)
    except (OSError, ValueError, KeyError, GateError, TrainError) as e:
        print(f"UPUP_TRAINING=REJECTED: {e}",file=sys.stderr); return 1
    print(json.dumps(result,indent=2,sort_keys=True)); return 0

if __name__=="__main__": raise SystemExit(main())
