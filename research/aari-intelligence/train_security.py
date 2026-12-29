#!/usr/bin/env python3
"""AARI-SEC-01: CPU-only, research-only code vulnerability risk ranking."""
from __future__ import annotations

import argparse
import copy
import hashlib
import json
import platform
import resource
import time
from pathlib import Path

import joblib
import numpy as np
from datasets import load_dataset
from sklearn.feature_extraction.text import HashingVectorizer
from sklearn.linear_model import SGDClassifier
from sklearn.model_selection import train_test_split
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


def _code_hash(language: str, code: str) -> bytes:
    payload = (str(language or "unknown").lower() + "\0" + str(code or "")).encode("utf-8", "replace")
    return hashlib.sha256(payload).digest()


def deduplicate_splits(dataset_dict) -> tuple[dict, dict]:
    """Keep the first exact language+code occurrence; later split duplicates are removed."""
    seen: set[bytes] = set()
    kept = {}
    counters = {}
    for split_name in ("train", "validation", "test"):
        split = dataset_dict[split_name]
        indices = []
        for start in range(0, len(split), 512):
            batch = split[start:start + 512]
            for offset, code in enumerate(batch["code"]):
                digest = _code_hash(batch["language"][offset], code)
                if digest not in seen:
                    seen.add(digest)
                    indices.append(start + offset)
        kept[split_name] = split.select(indices)
        counters[split_name] = {
            "rows_before": len(split),
            "rows_after_exact_dedup": len(indices),
            "exact_duplicates_removed": len(split) - len(indices),
        }
    return kept, counters


def weighted_sample_weights(labels: np.ndarray) -> np.ndarray:
    counts = np.bincount(labels.astype(int), minlength=2).astype(float)
    if np.any(counts == 0):
        raise RuntimeError("Training data must contain both safe and vulnerable labels.")
    total = counts.sum()
    weights = total / (2.0 * counts)
    return weights[labels.astype(int)]


def batch_texts(split, start: int, stop: int) -> tuple[list[str], np.ndarray]:
    batch = split[start:stop]
    texts = [input_text(lang, code) for lang, code in zip(batch["language"], batch["code"])]
    labels = np.asarray(batch["is_vulnerable"], dtype=np.int32)
    return texts, labels


def evaluate(model, vectorizer, split, threshold: float | None = None) -> dict:
    all_scores = []
    all_labels = []
    for start in range(0, len(split), BATCH_SIZE):
        stop = min(start + BATCH_SIZE, len(split))
        texts, labels = batch_texts(split, start, stop)
        matrix = vectorizer.transform(texts)
        probabilities = model.predict_proba(matrix)[:, 1]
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


def choose_review_threshold(model, vectorizer, validation) -> dict:
    labels_all = []
    scores_all = []
    for start in range(0, len(validation), BATCH_SIZE):
        texts, labels = batch_texts(validation, start, min(start + BATCH_SIZE, len(validation)))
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


def train(dataset_dict, output_dir: Path) -> dict:
    output_dir.mkdir(parents=True, exist_ok=True)
    deduped, dedupe_report = deduplicate_splits(dataset_dict)
    for name in ("train", "validation", "test"):
        if len(deduped[name]) < 50:
            raise RuntimeError("Too few rows after de-duplication in " + name)

    train_split = deduped["train"]
    validation = deduped["validation"]
    test = deduped["test"]
    y_train = np.asarray(train_split["is_vulnerable"], dtype=np.int32)
    if len(np.unique(y_train)) != 2:
        raise RuntimeError("Training split is missing one of the binary vulnerability labels.")
    sample_weights = weighted_sample_weights(y_train)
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
    trained_rows = 0
    first_batch = True
    for epoch in range(EPOCHS):
        shuffled = train_split.shuffle(seed=SEED + epoch)
        weights = weighted_sample_weights(np.asarray(shuffled["is_vulnerable"], dtype=np.int32))
        row_offset = 0
        for start in range(0, len(shuffled), BATCH_SIZE):
            stop = min(start + BATCH_SIZE, len(shuffled))
            texts, labels = batch_texts(shuffled, start, stop)
            matrix = vectorizer.transform(texts)
            kwargs = {"sample_weight": weights[start:stop]}
            if first_batch:
                classifier.partial_fit(matrix, labels, classes=np.asarray([0, 1]), **kwargs)
                first_batch = False
            else:
                classifier.partial_fit(matrix, labels, **kwargs)
            row_offset += len(labels)
        trained_rows = row_offset
        val_metrics = evaluate(classifier, vectorizer, validation, 0.5)
        ap = val_metrics["average_precision"]
        epoch_reports.append({"epoch": epoch + 1, "validation": val_metrics})
        if ap > best_ap:
            best_ap = ap
            best_model = copy.deepcopy(classifier)

    if best_model is None:
        raise RuntimeError("No validation checkpoint was produced.")
    threshold_report = choose_review_threshold(best_model, vectorizer, validation)
    start_time = time.perf_counter()
    test_metrics = evaluate(best_model, vectorizer, test, threshold_report["threshold"])
    predict_latency_ms = (time.perf_counter() - start_time) * 1000.0 / max(len(test), 1)

    model_path = output_dir / "aari_sec01_classifier.joblib"
    joblib.dump(best_model, model_path, compress=3)
    rss_raw = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    rss_mib = rss_raw / 1024.0 if platform.system() != "Darwin" else rss_raw / 1048576.0
    manifest = {
        "model_id": "AARI-SEC-01",
        "model_type": "CPU-only HashingVectorizer + SGD logistic classifier",
        "dataset": DATASET_ID,
        "dataset_card_declared_license": "Apache-2.0",
        "data_provenance_status": "REVIEW_REQUIRED",
        "deployment_status": "RESEARCH_ONLY_NOT_FOR_PRODUCT_RELEASE",
        "policy_output": "REVIEW_ONLY",
        "classes": {"0": "not marked vulnerable by this dataset", "1": "marked vulnerable by this dataset"},
        "vectorizer": {
            "analyzer": "char",
            "ngram_range": [3, 5],
            "n_features": N_FEATURES,
            "max_code_chars": MAX_CODE_CHARS,
            "normalize": "l2",
        },
        "training": {"seed": SEED, "epochs": EPOCHS, "batch_size": BATCH_SIZE, "trained_rows_per_epoch": trained_rows},
        "runtime_budget": {
            "aari_core_ram_max_mb": 128,
            "aari_local_state_max_mb": 200,
            "cpu": "maximum permitted by host/device policy",
            "gpu": "none",
        },
        "warning": (
            "The dataset card declares Apache-2.0 but aggregates several source datasets and does not "
            "provide per-record source-project rights. Research only until a complete provenance/licence "
            "audit is finished. This classifier is not a security boundary and cannot certify code as safe."
        ),
    }
    metrics = {
        "model_id": "AARI-SEC-01",
        "status": "TRAINED_RESEARCH_ONLY",
        "dataset": DATASET_ID,
        "dataset_card_declared_license": "Apache-2.0",
        "provenance_gate": "REVIEW_REQUIRED",
        "split_counts_after_dedup": {name: len(deduped[name]) for name in ("train", "validation", "test")},
        "deduplication": dedupe_report,
        "epoch_validation": epoch_reports,
        "selected_epoch_by_validation_average_precision": int(np.argmax([r["validation"]["average_precision"] for r in epoch_reports]) + 1),
        "threshold_selection": threshold_report,
        "held_out_test": test_metrics,
        "test_prediction_latency_ms_per_sample": predict_latency_ms,
        "model_artifact_bytes": model_path.stat().st_size,
        "training_host_peak_rss_mib": rss_mib,
        "runtime_budget": manifest["runtime_budget"],
        "policy": "The ML score is always REVIEW_ONLY; deterministic rules and the OS policy gate control enforcement.",
    }
    (output_dir / "model_manifest.json").write_text(json.dumps(manifest, indent=2))
    (output_dir / "metrics.json").write_text(json.dumps(metrics, indent=2))
    return metrics


def synthetic_self_test(output_dir: Path) -> dict:
    from datasets import Dataset, DatasetDict
    rows = []
    for i in range(240):
        vulnerable = i % 2 == 1
        code = (
            "function parseInput(value) { return validateSchema(value); }"
            if not vulnerable else
            "function parseInput(value) { return unsafeDynamicEvaluation(value); }"
        )
        rows.append({
            "code": code + " // fixture " + str(i),
            "language": "JavaScript",
            "is_vulnerable": vulnerable,
            "code_fixed": "",
            "cwe_id": "CWE-TEST" if vulnerable else "safe",
            "owasp": "test",
            "source": "original-synthetic-fixture",
            "labels": [],
        })
    full = Dataset.from_list(rows).shuffle(seed=SEED)
    indices = np.arange(len(full))
    labels = np.asarray(full["is_vulnerable"], dtype=np.int32)
    train_idx, heldout_idx = train_test_split(
        indices, test_size=0.2, random_state=SEED, stratify=labels
    )
    valid_idx, test_idx = train_test_split(
        heldout_idx, test_size=0.5, random_state=SEED, stratify=labels[heldout_idx]
    )
    splits = DatasetDict({
        "train": full.select(train_idx.tolist()),
        "validation": full.select(valid_idx.tolist()),
        "test": full.select(test_idx.tolist()),
    })
    return train(splits, output_dir)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        metrics = synthetic_self_test(args.output_dir)
        metrics["dataset_kind"] = "SYNTHETIC_SMOKE_ONLY"
        (args.output_dir / "metrics.json").write_text(json.dumps(metrics, indent=2))
    else:
        dataset = load_dataset(DATASET_ID)
        metrics = train(dataset, args.output_dir)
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
