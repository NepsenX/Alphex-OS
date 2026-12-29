#!/usr/bin/env python3
"""AARI-SEC-01: CPU-only, research-only code vulnerability risk ranking.

Reads commit-pinned Parquet files through Polars, avoiding datasets/Arrow's
nested-list conversion path that failed on the upstream file.
"""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import platform
import resource
import time
import urllib.request
from pathlib import Path

import joblib
import numpy as np
import polars as pl
from sklearn.feature_extraction.text import HashingVectorizer
from sklearn.linear_model import SGDClassifier
from sklearn.metrics import (
    accuracy_score,
    average_precision_score,
    balanced_accuracy_score,
    confusion_matrix,
    f1_score,
    precision_recall_curve,
    precision_score,
    recall_score,
    roc_auc_score,
)


DATASET_ID = "ayshajavd/code-security-vulnerability-dataset"
DATASET_REVISION = "9b2f327f6b8bfab9a81411b6e582dd7119c18542"
DATASET_LICENSE = "Apache-2.0 (dataset-card declaration; source-code rights need separate review)"
SPLITS = {
    "train": ("train-00000-of-00001.parquet", 105216488),
    "validation": ("validation-00000-of-00001.parquet", 13369639),
    "test": ("test-00000-of-00001.parquet", 13223285),
}
BASE_URL = (
    "https://huggingface.co/datasets/" + DATASET_ID
    + "/resolve/" + DATASET_REVISION + "/data/"
)
SEED = 41
N_FEATURES = 1 << 17
MAX_CODE_CHARS = 12000
BATCH_SIZE = 256
EPOCHS = 3


def make_vectorizer() -> HashingVectorizer:
    return HashingVectorizer(
        analyzer="char",
        ngram_range=(3, 5),
        n_features=N_FEATURES,
        alternate_sign=False,
        norm="l2",
        lowercase=True,
        dtype=np.float32,
    )


def input_text(language: str, code: str) -> str:
    return "[LANG=" + str(language or "unknown").lower() + "]\n" + str(code or "")[:MAX_CODE_CHARS]


def code_hash(language: str, code: str) -> bytes:
    payload = (
        str(language or "unknown").lower() + "\0" + str(code or "")
    ).encode("utf-8", "replace")
    return hashlib.sha256(payload).digest()


def download_splits(cache_dir: Path) -> tuple[dict[str, pl.DataFrame], dict]:
    cache_dir.mkdir(parents=True, exist_ok=True)
    frames = {}
    files = {}
    for split_name, (filename, expected_size) in SPLITS.items():
        destination = cache_dir / filename
        url = BASE_URL + filename
        if not destination.exists() or destination.stat().st_size != expected_size:
            tmp = destination.with_suffix(destination.suffix + ".part")
            request = urllib.request.Request(
                url, headers={"User-Agent": "Alphex-AARI-Research/1.0"}
            )
            with urllib.request.urlopen(request, timeout=120) as response, tmp.open("wb") as target:
                while True:
                    chunk = response.read(1024 * 1024)
                    if not chunk:
                        break
                    target.write(chunk)
            actual = tmp.stat().st_size
            if actual != expected_size:
                tmp.unlink(missing_ok=True)
                raise RuntimeError(
                    f"{split_name} Parquet size mismatch: expected {expected_size}, got {actual}"
                )
            tmp.replace(destination)
        digest = hashlib.sha256()
        with destination.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                digest.update(chunk)
        files[split_name] = {
            "filename": filename,
            "bytes": destination.stat().st_size,
            "sha256": digest.hexdigest(),
            "url": url,
        }
        frame = pl.read_parquet(
            destination,
            columns=["code", "language", "is_vulnerable"],
            use_pyarrow=False,
        )
        frames[split_name] = frame
    return frames, files


def deduplicate_splits(frames: dict[str, pl.DataFrame]) -> tuple[dict, dict]:
    """Deduplicate exact code-language pairs across splits, preserving train first."""
    seen: set[bytes] = set()
    kept = {}
    counters = {}
    for split_name in ("train", "validation", "test"):
        frame = frames[split_name]
        indices = []
        for index, row in enumerate(frame.select(["language", "code"]).iter_rows(named=True)):
            code = row["code"]
            language = row["language"]
            if code is None or not str(code).strip():
                continue
            digest = code_hash(str(language or "unknown"), str(code))
            if digest not in seen:
                seen.add(digest)
                indices.append(index)
        kept[split_name] = frame[indices]
        counters[split_name] = {
            "rows_before": frame.height,
            "rows_after_exact_dedup": len(indices),
            "exact_duplicates_or_empty_removed": frame.height - len(indices),
        }
    return kept, counters


def batch_texts(frame: pl.DataFrame, start: int, stop: int) -> tuple[list[str], np.ndarray]:
    block = frame.slice(start, stop - start)
    texts = [
        input_text(row["language"], row["code"])
        for row in block.iter_rows(named=True)
    ]
    labels = block.get_column("is_vulnerable").cast(pl.Int32).to_numpy()
    return texts, labels


def evaluate(model, vectorizer, frame: pl.DataFrame, threshold: float | None = None) -> dict:
    all_scores = []
    all_labels = []
    for start in range(0, frame.height, BATCH_SIZE):
        stop = min(start + BATCH_SIZE, frame.height)
        texts, labels = batch_texts(frame, start, stop)
        probabilities = model.predict_proba(vectorizer.transform(texts))[:, 1]
        all_scores.append(probabilities.astype(np.float32))
        all_labels.append(labels)
    scores = np.concatenate(all_scores)
    labels = np.concatenate(all_labels)
    chosen_threshold = 0.5 if threshold is None else float(threshold)
    predictions = (scores >= chosen_threshold).astype(np.int32)
    result = {
        "n": int(len(labels)),
        "threshold": chosen_threshold,
        "accuracy": float(accuracy_score(labels, predictions)),
        "balanced_accuracy": float(balanced_accuracy_score(labels, predictions)),
        "precision": float(precision_score(labels, predictions, zero_division=0)),
        "recall": float(recall_score(labels, predictions, zero_division=0)),
        "f1": float(f1_score(labels, predictions, zero_division=0)),
        "confusion_matrix_tn_fp_fn_tp": confusion_matrix(labels, predictions, labels=[0, 1]).ravel().tolist(),
        "average_precision": float(average_precision_score(labels, scores)),
    }
    if len(np.unique(labels)) == 2:
        result["roc_auc"] = float(roc_auc_score(labels, scores))
    return result


def choose_review_threshold(model, vectorizer, validation: pl.DataFrame) -> dict:
    labels_all = []
    scores_all = []
    for start in range(0, validation.height, BATCH_SIZE):
        texts, labels = batch_texts(validation, start, min(start + BATCH_SIZE, validation.height))
        probabilities = model.predict_proba(vectorizer.transform(texts))[:, 1]
        labels_all.append(labels)
        scores_all.append(probabilities.astype(np.float32))
    labels = np.concatenate(labels_all)
    scores = np.concatenate(scores_all)
    precision, recall, thresholds = precision_recall_curve(labels, scores)
    eligible = [
        (float(recall[i]), float(thresholds[i]), float(precision[i]))
        for i in range(len(thresholds))
        if precision[i] >= 0.90
    ]
    if eligible:
        recall_value, threshold, precision_value = max(eligible, key=lambda item: item[0])
        return {
            "threshold": threshold,
            "validation_precision_at_threshold": precision_value,
            "validation_recall_at_threshold": recall_value,
            "selection_rule": "highest validation recall among thresholds with validation precision >= 0.90",
        }
    return {
        "threshold": 0.5,
        "validation_precision_at_threshold": None,
        "validation_recall_at_threshold": None,
        "selection_rule": "no threshold reached 0.90 validation precision; use 0.5 for reporting and keep review-only policy",
    }


def train(frames: dict[str, pl.DataFrame], output_dir: Path, file_manifest: dict | None = None,
          dataset_kind: str = "REAL_PUBLIC_LABELLED_CODE") -> dict:
    output_dir.mkdir(parents=True, exist_ok=True)
    deduped, dedupe_report = deduplicate_splits(frames)
    for name in ("train", "validation", "test"):
        if deduped[name].height < 50:
            raise RuntimeError("Too few unique rows after de-duplication in " + name)

    train_frame = deduped["train"]
    validation = deduped["validation"]
    test = deduped["test"]
    y_train = train_frame.get_column("is_vulnerable").cast(pl.Int32).to_numpy()
    counts = np.bincount(y_train, minlength=2).astype(float)
    if np.any(counts == 0):
        raise RuntimeError("Training split must contain both vulnerability labels.")
    weights_by_class = float(len(y_train)) / (2.0 * counts)
    vectorizer = make_vectorizer()
    classifier = SGDClassifier(
        loss="log_loss",
        alpha=1e-5,
        average=True,
        random_state=SEED,
        max_iter=1,
        tol=None,
    )

    best_ap = -1.0
    best_model = None
    epoch_reports = []
    first_batch = True
    rows_per_epoch = 0
    for epoch in range(EPOCHS):
        order_rng = np.random.default_rng(SEED + epoch)
        order = order_rng.permutation(train_frame.height)
        for start in range(0, len(order), BATCH_SIZE):
            positions = order[start:start + BATCH_SIZE]
            block = train_frame[positions.tolist()]
            texts = [
                input_text(row["language"], row["code"])
                for row in block.iter_rows(named=True)
            ]
            labels = block.get_column("is_vulnerable").cast(pl.Int32).to_numpy()
            sample_weights = weights_by_class[labels]
            matrix = vectorizer.transform(texts)
            if first_batch:
                classifier.partial_fit(
                    matrix, labels, classes=np.asarray([0, 1]),
                    sample_weight=sample_weights,
                )
                first_batch = False
            else:
                classifier.partial_fit(matrix, labels, sample_weight=sample_weights)
        rows_per_epoch = len(order)
        val_metrics = evaluate(classifier, vectorizer, validation, 0.5)
        epoch_reports.append({"epoch": epoch + 1, "validation": val_metrics})
        if val_metrics["average_precision"] > best_ap:
            best_ap = val_metrics["average_precision"]
            best_model = copy.deepcopy(classifier)

    if best_model is None:
        raise RuntimeError("No validation checkpoint was produced.")
    threshold_report = choose_review_threshold(best_model, vectorizer, validation)
    start_time = time.perf_counter()
    test_metrics = evaluate(best_model, vectorizer, test, threshold_report["threshold"])
    latency_ms = (time.perf_counter() - start_time) * 1000.0 / max(test.height, 1)

    model_path = output_dir / "aari_sec01_classifier.joblib"
    joblib.dump(best_model, model_path, compress=3)
    rss_raw = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    rss_mib = rss_raw / 1024.0 if platform.system() != "Darwin" else rss_raw / 1048576.0
    manifest = {
        "model_id": "AARI-SEC-01",
        "model_type": "CPU-only HashingVectorizer + SGD logistic classifier",
        "dataset": DATASET_ID,
        "dataset_revision": DATASET_REVISION,
        "dataset_card_declared_license": DATASET_LICENSE,
        "data_provenance_status": "REVIEW_REQUIRED",
        "deployment_status": "RESEARCH_ONLY_NOT_FOR_PRODUCT_RELEASE",
        "policy_output": "REVIEW_ONLY",
        "classes": {"0": "not marked vulnerable by this dataset", "1": "marked vulnerable by this dataset"},
        "vectorizer": {
            "analyzer": "char", "ngram_range": [3, 5],
            "n_features": N_FEATURES, "max_code_chars": MAX_CODE_CHARS, "normalize": "l2",
        },
        "training": {
            "seed": SEED, "epochs": EPOCHS,
            "batch_size": BATCH_SIZE, "rows_per_epoch": rows_per_epoch,
        },
        "source_files": file_manifest or {},
        "runtime_budget": {
            "aari_core_ram_max_mb": 128, "aari_local_state_max_mb": 200,
            "cpu": "maximum permitted by host/device policy", "gpu": "none",
        },
        "warning": (
            "This dataset's card declares Apache-2.0 but aggregates multiple source datasets. "
            "The classifier remains research-only until source-project rights and record provenance "
            "are fully audited. A model score is not a security boundary or a code-safety certificate."
        ),
    }
    metrics = {
        "model_id": "AARI-SEC-01",
        "status": "TRAINED_RESEARCH_ONLY",
        "dataset_kind": dataset_kind,
        "dataset": DATASET_ID,
        "dataset_revision": DATASET_REVISION,
        "dataset_card_declared_license": DATASET_LICENSE,
        "provenance_gate": "REVIEW_REQUIRED",
        "raw_split_rows": {name: frames[name].height for name in ("train", "validation", "test")},
        "split_counts_after_dedup": {name: deduped[name].height for name in ("train", "validation", "test")},
        "deduplication": dedupe_report,
        "epoch_validation": epoch_reports,
        "selected_epoch_by_validation_average_precision": int(np.argmax([r["validation"]["average_precision"] for r in epoch_reports]) + 1),
        "threshold_selection": threshold_report,
        "held_out_test": test_metrics,
        "test_prediction_latency_ms_per_sample": latency_ms,
        "model_artifact_bytes": model_path.stat().st_size,
        "training_host_peak_rss_mib": rss_mib,
        "runtime_budget": manifest["runtime_budget"],
        "source_files": file_manifest or {},
        "policy": "The ML score is always REVIEW_ONLY; deterministic rules and the OS policy gate control enforcement.",
    }
    (output_dir / "model_manifest.json").write_text(json.dumps(manifest, indent=2))
    (output_dir / "metrics.json").write_text(json.dumps(metrics, indent=2))
    return metrics


def synthetic_self_test(output_dir: Path) -> dict:
    rows = []
    for i in range(360):
        vulnerable = i % 2 == 1
        code = (
            "function validateInput(value) { return checkSchema(value); }"
            if not vulnerable else
            "function validateInput(value) { return unsafeDynamicEvaluation(value); }"
        )
        rows.append({
            "code": code + " // test-sample-" + str(i),
            "language": "JavaScript",
            "is_vulnerable": vulnerable,
        })
    full = pl.DataFrame(rows)
    indices = np.arange(full.height)
    rng = np.random.default_rng(SEED)
    indices = rng.permutation(indices)
    a = int(len(indices) * 0.70)
    b = int(len(indices) * 0.85)
    frames = {
        "train": full[indices[:a].tolist()],
        "validation": full[indices[a:b].tolist()],
        "test": full[indices[b:].tolist()],
    }
    return train(frames, output_dir, dataset_kind="SYNTHETIC_SMOKE_ONLY")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--cache-dir", type=Path, default=Path("/tmp/aari-sec-dataset"))
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        metrics = synthetic_self_test(args.output_dir)
    else:
        frames, file_manifest = download_splits(args.cache_dir)
        metrics = train(frames, args.output_dir, file_manifest=file_manifest)
    print(json.dumps({
        "model_id": "AARI-SEC-01",
        "status": metrics["status"],
        "split_counts_after_dedup": metrics.get("split_counts_after_dedup"),
        "held_out_test": metrics.get("held_out_test"),
        "artifact_bytes": metrics.get("model_artifact_bytes"),
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
