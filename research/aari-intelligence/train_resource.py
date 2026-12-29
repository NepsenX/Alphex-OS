#!/usr/bin/env python3
"""AARI-RDP-02: compare compact CPU-only resource predictors on grouped real traces."""
from __future__ import annotations

import argparse
import copy
import hashlib
import importlib.util
import json
import platform
import resource
import sys
import time
from pathlib import Path

import joblib
import numpy as np
from sklearn.ensemble import ExtraTreesRegressor
from sklearn.linear_model import Ridge


def load_rdp01_module():
    source = Path(__file__).resolve().parents[1] / "aari-rdp-01" / "train.py"
    spec = importlib.util.spec_from_file_location("aari_rdp01_train", source)
    if spec is None or spec.loader is None:
        raise RuntimeError("Could not load the existing AARI-RDP-01 parser.")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def baseline_predictions(x: np.ndarray, name: str, alpha: float = 0.5) -> np.ndarray:
    if name == "persistence":
        return np.column_stack((x[:, 1], x[:, 3]))
    if name == "moving_average_2":
        return np.column_stack(((x[:, 0] + x[:, 1]) / 2.0, (x[:, 2] + x[:, 3]) / 2.0))
    if name == "ewma":
        return np.column_stack((
            alpha * x[:, 1] + (1.0 - alpha) * x[:, 0],
            alpha * x[:, 3] + (1.0 - alpha) * x[:, 2],
        ))
    raise ValueError("Unknown baseline: " + name)


def all_metrics_better(candidate: dict, baseline: dict, targets: list[str]) -> bool:
    for target in targets:
        for metric in ("mae", "rmse"):
            if candidate[target][metric] >= baseline[target][metric]:
                return False
    return True


def metric_ratio_score(candidate: dict, baseline: dict, targets: list[str]) -> float:
    ratios = []
    for target in targets:
        for metric in ("mae", "rmse"):
            denominator = max(float(baseline[target][metric]), 1e-12)
            ratios.append(float(candidate[target][metric]) / denominator)
    return float(np.mean(ratios))


def run(input_path: Path | None, output_dir: Path, max_rows: int, max_samples: int,
        self_test: bool) -> dict:
    rdp = load_rdp01_module()
    output_dir.mkdir(parents=True, exist_ok=True)
    if self_test:
        rng = np.random.default_rng(41)
        x = rng.uniform(0.0, 1.0, (2400, len(rdp.FEATURES)))
        y = np.column_stack((
            0.5 * x[:, 1] + 0.5 * x[:, 4],
            0.7 * x[:, 3] + 0.2 * x[:, 5],
        ))
        groups = np.arange(len(x)) % 100
        source_stats = {"synthetic_only": True, "samples_kept": len(x)}
        source_hash = None
    else:
        if input_path is None or not input_path.exists():
            raise FileNotFoundError("Pass --input with the licensed Google Borg shard.")
        x, y, groups, source_stats = rdp.build_samples(input_path, max_rows, max_samples)
        digest = hashlib.sha256()
        with input_path.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                digest.update(chunk)
        source_hash = digest.hexdigest()

    train_mask = groups < 70
    valid_mask = (groups >= 70) & (groups < 85)
    test_mask = groups >= 85
    if min(train_mask.sum(), valid_mask.sum(), test_mask.sum()) < 30:
        raise RuntimeError("Group split is too small; refusing to report unstable metrics.")

    x_train, y_train = x[train_mask], y[train_mask]
    x_valid, y_valid = x[valid_mask], y[valid_mask]
    x_test, y_test = x[test_mask], y[test_mask]
    targets = list(rdp.TARGETS)

    val_persistence = rdp.scores(y_valid, baseline_predictions(x_valid, "persistence"))
    val_candidates = {
        "moving_average_2": rdp.scores(y_valid, baseline_predictions(x_valid, "moving_average_2")),
    }
    ewma_options = []
    for alpha in (0.2, 0.4, 0.6, 0.8):
        scores = rdp.scores(y_valid, baseline_predictions(x_valid, "ewma", alpha))
        ewma_options.append((metric_ratio_score(scores, val_persistence, targets), alpha, scores))
    ewma_options.sort(key=lambda item: item[0])
    best_ewma = ewma_options[0]
    val_candidates["ewma_alpha_" + str(best_ewma[1])] = best_ewma[2]

    model_specs = [
        ("ridge_alpha_0.1", Ridge(alpha=0.1)),
        ("ridge_alpha_1.0", Ridge(alpha=1.0)),
        ("ridge_alpha_10.0", Ridge(alpha=10.0)),
        ("extra_trees_small", ExtraTreesRegressor(
            n_estimators=64, max_depth=10, min_samples_leaf=15,
            max_features=0.9, n_jobs=2, random_state=41,
        )),
    ]
    learned_candidates = []
    for name, estimator in model_specs:
        estimator.fit(x_train, y_train)
        prediction = estimator.predict(x_valid)
        candidate_scores = rdp.scores(y_valid, prediction)
        val_candidates[name] = candidate_scores
        if all_metrics_better(candidate_scores, val_persistence, targets):
            learned_candidates.append((
                metric_ratio_score(candidate_scores, val_persistence, targets),
                name, estimator,
            ))

    chosen_name = None
    chosen_model = None
    chosen_validation = None
    if learned_candidates:
        learned_candidates.sort(key=lambda item: item[0])
        _, chosen_name, chosen_model = learned_candidates[0]
        chosen_validation = val_candidates[chosen_name]

    # Test labels are first accessed after model choice is locked by validation.
    persistence_test = rdp.scores(y_test, baseline_predictions(x_test, "persistence"))
    test_result = {
        "promoted_model": False,
        "selected_candidate": chosen_name,
        "persistence": persistence_test,
    }
    if chosen_model is not None:
        final_model = copy.deepcopy(chosen_model)
        final_model.fit(np.concatenate((x_train, x_valid)), np.concatenate((y_train, y_valid)))
        start = time.perf_counter()
        final_prediction = final_model.predict(x_test)
        latency_ms = (time.perf_counter() - start) * 1000.0 / max(len(x_test), 1)
        final_scores = rdp.scores(y_test, final_prediction)
        test_result["candidate"] = final_scores
        test_result["candidate_latency_ms_per_sample"] = latency_ms
        if all_metrics_better(final_scores, persistence_test, targets):
            model_path = output_dir / "aari_rdp02_model.joblib"
            joblib.dump(final_model, model_path, compress=3)
            test_result["promoted_model"] = True
            test_result["artifact_bytes"] = model_path.stat().st_size
            test_result["final_scores"] = final_scores
            chosen_model = final_model
        else:
            # A candidate that fails the untouched test set is rejected, never tuned on test.
            test_result["rejection_reason"] = (
                "Selected candidate did not beat persistence on all CPU/RAM MAE and RMSE test metrics."
            )
            chosen_name = None
            chosen_model = None
            chosen_validation = None
            candidate_path = output_dir / "aari_rdp02_model.joblib"
            if candidate_path.exists():
                candidate_path.unlink()

    rss_raw = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    rss_mib = rss_raw / 1024.0 if platform.system() != "Darwin" else rss_raw / 1048576.0
    report = {
        "model_id": "AARI-RDP-02",
        "status": "PROMOTED_RESEARCH_CANDIDATE" if test_result["promoted_model"] else "PERSISTENCE_FALLBACK",
        "dataset_kind": "SYNTHETIC_SMOKE_ONLY" if self_test else "REAL_PUBLIC_TRACE",
        "source_url": rdp.SOURCE_URL,
        "source_sha256": source_hash,
        "source_stats": source_stats,
        "split": {
            "method": "task/job/machine SHA-256 bucket, 70/15/15",
            "train": int(train_mask.sum()),
            "validation": int(valid_mask.sum()),
            "test": int(test_mask.sum()),
        },
        "units": {
            "cpu": "core-seconds per second",
            "memory": "Google canonical memory pages; not converted to bytes",
            "horizon": "next contiguous task_usage observation, usually 300 seconds",
        },
        "validation": {
            "persistence": val_persistence,
            "candidates": val_candidates,
            "selected_learned_candidate": chosen_name,
        },
        "validation_selection_rule": (
            "A learned model is eligible only if CPU and memory MAE and RMSE all beat persistence."
        ),
        "test": test_result,
        "runtime_budget": {
            "aari_core_ram_max_mb": 128,
            "aari_local_state_max_mb": 200,
            "cpu": "maximum permitted by host/device policy",
            "gpu": "none",
        },
        "training_host_peak_rss_mib": rss_mib,
        "warning": (
            "Research result only. Historical Borg cluster traces do not prove generalization "
            "to current PCs, phones, browser workloads, large AI models, or games. "
            "A missing learned artifact means persistence remains the fallback."
        ),
    }
    (output_dir / "metrics.json").write_text(json.dumps(report, indent=2))
    manifest = {
        "model_id": "AARI-RDP-02",
        "artifact": "aari_rdp02_model.joblib" if test_result["promoted_model"] else None,
        "selected_candidate": chosen_name,
        "cpu_only": True,
        "deployment_authorized": False,
        "runtime_budget": report["runtime_budget"],
        "feature_schema": rdp.FEATURES,
        "target_schema": rdp.TARGETS,
        "data_license": "CC-BY-4.0",
        "data_source": rdp.SOURCE_URL,
        "policy": "Use persistence when the learned candidate fails any required metric or input validation.",
    }
    (output_dir / "model_manifest.json").write_text(json.dumps(manifest, indent=2))
    return report


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--input", type=Path)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--max-raw-rows", type=int, default=1500000)
    parser.add_argument("--max-examples", type=int, default=50000)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    report = run(args.input, args.output_dir, args.max_raw_rows, args.max_examples, args.self_test)
    print(json.dumps({
        "model_id": report["model_id"],
        "status": report["status"],
        "split": report["split"],
        "test": report["test"],
        "training_host_peak_rss_mib": report["training_host_peak_rss_mib"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
