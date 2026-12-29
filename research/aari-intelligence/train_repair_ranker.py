#!/usr/bin/env python3
"""AARI-DBG-02: train a CPU-only repair-candidate ranker from pinned repair pairs.

This does NOT generate patches. A separately budgeted code-reasoning worker proposes
patches; this model ranks candidates for review. Tests and policy remain authoritative.
"""
from __future__ import annotations

import argparse
import copy
import gzip
import hashlib
import json
import platform
import resource
import time
import urllib.request
from collections import Counter
from pathlib import Path

import joblib
import numpy as np
from sklearn.feature_extraction.text import HashingVectorizer
from sklearn.linear_model import SGDClassifier
from sklearn.metrics import (
    accuracy_score,
    average_precision_score,
    balanced_accuracy_score,
    confusion_matrix,
    f1_score,
    precision_score,
    recall_score,
    roc_auc_score,
)


DATASET_ID = "Emulated-Inc/python-program-repair-training-pool"
DATASET_REVISION = "7f243c01bf3f3b57a550396fb1a0fb3aead4d8fd"
DATASET_LICENSE = "CC-BY-4.0 (pool-level declaration; per-row repository licence governs code)"
FILES = {
    "part-00000-of-00002.jsonl.gz": 34839743,
    "part-00001-of-00002.jsonl.gz": 1294051,
}
BASE_URL = (
    "https://huggingface.co/datasets/" + DATASET_ID
    + "/resolve/" + DATASET_REVISION + "/pool/"
)
ALLOWED_ROW_LICENSES = {
    "mit", "apache-2.0", "bsd-2-clause", "bsd-3-clause", "isc",
    "mpl-2.0", "cc0-1.0", "cc-by-4.0", "unlicense", "0bsd",
}
SEED = 41
N_FEATURES = 1 << 17
MAX_INPUT_CHARS = 18000
BATCH_SIZE = 256
EPOCHS = 5


def approved_row_license(value: str | None) -> bool:
    if not value:
        return False
    text = str(value).strip().lower().replace(" ", "")
    choices = [part for part in text.split("or") if part]
    return bool(choices) and all(item in ALLOWED_ROW_LICENSES for item in choices)


def download_pool(cache_dir: Path) -> tuple[list[dict], dict]:
    cache_dir.mkdir(parents=True, exist_ok=True)
    records: list[dict] = []
    manifest = {}
    for filename, expected_size in FILES.items():
        path = cache_dir / filename
        if not path.exists() or path.stat().st_size != expected_size:
            tmp = path.with_suffix(path.suffix + ".part")
            request = urllib.request.Request(
                BASE_URL + filename,
                headers={"User-Agent": "Alphex-AARI-Research/1.0"},
            )
            with urllib.request.urlopen(request, timeout=120) as response, tmp.open("wb") as target:
                while True:
                    chunk = response.read(1024 * 1024)
                    if not chunk:
                        break
                    target.write(chunk)
            if tmp.stat().st_size != expected_size:
                actual = tmp.stat().st_size
                tmp.unlink(missing_ok=True)
                raise RuntimeError(
                    f"Repair dataset shard size mismatch: {filename}, expected {expected_size}, got {actual}"
                )
            tmp.replace(path)
        digest = hashlib.sha256()
        with path.open("rb") as handle:
            for chunk in iter(lambda: handle.read(1024 * 1024), b""):
                digest.update(chunk)
        manifest[filename] = {
            "bytes": path.stat().st_size,
            "sha256": digest.hexdigest(),
            "url": BASE_URL + filename,
        }
        with gzip.open(path, "rt", encoding="utf-8") as handle:
            for line in handle:
                if line.strip():
                    records.append(json.loads(line))
    return records, manifest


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


def candidate_text(prompt: str, candidate: str) -> str:
    return (
        "[TASK]\n" + str(prompt or "")[:MAX_INPUT_CHARS // 2]
        + "\n[CANDIDATE_CODE]\n" + str(candidate or "")[:MAX_INPUT_CHARS // 2]
    )


def group_bucket(group: str) -> int:
    return int(hashlib.sha256(group.encode("utf-8", "replace")).hexdigest()[:8], 16) % 100


def build_examples(records: list[dict]) -> tuple[list[str], np.ndarray, np.ndarray, dict]:
    """Build candidate pairs and select a leakage-aware group key.

    Prefer source_repo (project grouping). If the dataset's source_repo field
    is only a small set of upstream dataset names, fall back to source_id and
    mark the weaker split explicitly; never silently claim project isolation.
    """
    accepted = []
    counters = Counter()
    skipped_license = Counter()
    seen_pairs = set()

    for row in records:
        counters["rows_seen"] += 1
        license_value = row.get("row_licence")
        if not approved_row_license(license_value):
            skipped_license[str(license_value or "UNKNOWN")] += 1
            counters["skipped_unapproved_row_license"] += 1
            continue
        prompt = row.get("prompt") or row.get("instruction") or ""
        buggy = row.get("buggy") or ""
        solution = row.get("solution") or ""
        source_repo = str(row.get("source_repo") or "").strip()
        source_id = str(row.get("source_id") or row.get("id") or "").strip()
        if not prompt.strip() or not buggy.strip() or not solution.strip():
            counters["skipped_missing_required_fields"] += 1
            continue
        if buggy == solution:
            counters["skipped_identical_pair"] += 1
            continue
        digest = hashlib.sha256(
            (source_repo + "\0" + source_id + "\0" + prompt + "\0" + buggy + "\0" + solution)
            .encode("utf-8", "replace")
        ).digest()
        if digest in seen_pairs:
            counters["exact_duplicate_pairs_removed"] += 1
            continue
        seen_pairs.add(digest)
        accepted.append((row, prompt, buggy, solution, source_repo, source_id))

    unique_repos = {item[4] for item in accepted if item[4]}
    unique_ids = {item[5] for item in accepted if item[5]}
    if not accepted:
        stats = dict(counters)
        stats["skipped_license_reasons"] = dict(skipped_license)
        stats["candidate_examples"] = 0
        stats["source_repair_pairs"] = 0
        stats["unique_source_repositories"] = 0
        stats["unique_source_ids"] = 0
        stats["group_split_field"] = "none"
        stats["group_split_note"] = "no rows passed licence and required-field filters"
        stats["unique_group_keys_used"] = 0
        return [], np.asarray([], dtype=np.int32), np.asarray([], dtype=str), stats
    if len(unique_repos) >= 20:
        group_field = "source_repo"
        leakage_note = "group split by source repository"
    elif len(unique_ids) >= 100:
        group_field = "source_id"
        leakage_note = (
            "item-level fallback: source_repo had too few unique values; "
            "same-project leakage may remain, so this run cannot qualify for deployment"
        )
    else:
        raise RuntimeError(
            "Insufficient independent groups for a valid split: "
            + f"accepted_pairs={len(accepted)}, unique_source_repos={len(unique_repos)}, "
            + f"unique_source_ids={len(unique_ids)}. Add a dataset with reliable project IDs."
        )

    texts: list[str] = []
    labels: list[int] = []
    groups: list[str] = []
    for row, prompt, buggy, solution, source_repo, source_id in accepted:
        group = source_repo if group_field == "source_repo" else source_id
        if not group:
            counters["skipped_missing_group_key"] += 1
            continue
        # The ranker learns to score repaired versions above faulty versions.
        # It does not generate source code and does not claim a test pass.
        texts.append(candidate_text(prompt, buggy))
        labels.append(0)
        groups.append(group)
        texts.append(candidate_text(prompt, solution))
        labels.append(1)
        groups.append(group)
        counters["source:" + str(row.get("source") or "UNKNOWN")] += 1
        counters["provenance:" + str(row.get("provenance_class") or "UNKNOWN")] += 1

    stats = dict(counters)
    stats["skipped_license_reasons"] = dict(skipped_license)
    stats["candidate_examples"] = len(texts)
    stats["source_repair_pairs"] = len(texts) // 2
    stats["unique_source_repositories"] = len(unique_repos)
    stats["unique_source_ids"] = len(unique_ids)
    stats["group_split_field"] = group_field
    stats["group_split_note"] = leakage_note
    stats["unique_group_keys_used"] = len(set(groups))
    return texts, np.asarray(labels, dtype=np.int32), np.asarray(groups, dtype=str), stats

def metrics_for(model, vectorizer, texts: list[str], labels: np.ndarray) -> dict:
    probabilities = []
    for start in range(0, len(texts), BATCH_SIZE):
        matrix = vectorizer.transform(texts[start:start + BATCH_SIZE])
        probabilities.append(model.predict_proba(matrix)[:, 1].astype(np.float32))
    scores = np.concatenate(probabilities)
    predictions = (scores >= 0.5).astype(np.int32)
    out = {
        "n": int(len(labels)),
        "threshold": 0.5,
        "accuracy": float(accuracy_score(labels, predictions)),
        "balanced_accuracy": float(balanced_accuracy_score(labels, predictions)),
        "precision": float(precision_score(labels, predictions, zero_division=0)),
        "recall": float(recall_score(labels, predictions, zero_division=0)),
        "f1": float(f1_score(labels, predictions, zero_division=0)),
        "confusion_matrix_tn_fp_fn_tp": confusion_matrix(labels, predictions, labels=[0, 1]).ravel().tolist(),
        "average_precision": float(average_precision_score(labels, scores)),
        "roc_auc": float(roc_auc_score(labels, scores)),
    }
    return out


def split_indices(groups: np.ndarray) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    buckets = np.asarray([group_bucket(str(group)) for group in groups], dtype=np.int32)
    train = np.flatnonzero(buckets < 70)
    validation = np.flatnonzero((buckets >= 70) & (buckets < 85))
    test = np.flatnonzero(buckets >= 85)
    return train, validation, test


def train(records: list[dict], output_dir: Path, file_manifest: dict) -> dict:
    output_dir.mkdir(parents=True, exist_ok=True)
    texts, labels, groups, data_stats = build_examples(records)
    if len(texts) < 2000:
        raise RuntimeError(
            "Too few licence-approved repair candidate examples after filtering; "
            "refusing to train on unverified source code."
        )
    train_idx, valid_idx, test_idx = split_indices(groups)
    for name, indices in (("train", train_idx), ("validation", valid_idx), ("test", test_idx)):
        if (
            len(indices) < 100
            or len(np.unique(labels[indices])) < 2
            or len(set(groups[indices].tolist())) < 5
        ):
            buckets = {
                "train": int(len(train_idx)),
                "validation": int(len(valid_idx)),
                "test": int(len(test_idx)),
            }
            group_counts = {
                "train": len(set(groups[train_idx].tolist())),
                "validation": len(set(groups[valid_idx].tolist())),
                "test": len(set(groups[test_idx].tolist())),
            }
            raise RuntimeError(
                "Group split too small/imbalanced at " + name
                + "; candidates=" + str(buckets)
                + "; unique_groups=" + str(group_counts)
                + "; data=" + json.dumps(data_stats, sort_keys=True)
            )

    x_train = [texts[i] for i in train_idx]
    y_train = labels[train_idx]
    x_valid = [texts[i] for i in valid_idx]
    y_valid = labels[valid_idx]
    x_test = [texts[i] for i in test_idx]
    y_test = labels[test_idx]
    classes, counts = np.unique(y_train, return_counts=True)
    class_weights = {
        int(label): float(len(y_train)) / (len(classes) * float(count))
        for label, count in zip(classes, counts)
    }
    vectorizer = make_vectorizer()
    classifier = SGDClassifier(
        loss="log_loss",
        alpha=2e-5,
        average=True,
        random_state=SEED,
        max_iter=1,
        tol=None,
    )

    best_model = None
    best_ap = -1.0
    epoch_reports = []
    first_batch = True
    for epoch in range(EPOCHS):
        order = np.random.default_rng(SEED + epoch).permutation(len(x_train))
        for start in range(0, len(order), BATCH_SIZE):
            positions = order[start:start + BATCH_SIZE]
            batch_text = [x_train[int(i)] for i in positions]
            batch_labels = y_train[positions]
            weights = np.asarray([class_weights[int(label)] for label in batch_labels], dtype=np.float32)
            matrix = vectorizer.transform(batch_text)
            if first_batch:
                classifier.partial_fit(matrix, batch_labels, classes=np.asarray([0, 1]), sample_weight=weights)
                first_batch = False
            else:
                classifier.partial_fit(matrix, batch_labels, sample_weight=weights)
        valid_metrics = metrics_for(classifier, vectorizer, x_valid, y_valid)
        epoch_reports.append({"epoch": epoch + 1, "validation": valid_metrics})
        if valid_metrics["average_precision"] > best_ap:
            best_ap = valid_metrics["average_precision"]
            best_model = copy.deepcopy(classifier)

    if best_model is None:
        raise RuntimeError("No validation-selected repair ranker was produced.")
    start_time = time.perf_counter()
    test_metrics = metrics_for(best_model, vectorizer, x_test, y_test)
    test_latency_ms = (time.perf_counter() - start_time) * 1000.0 / max(len(x_test), 1)

    artifact = {
        "model": best_model,
        "vectorizer": vectorizer,
        "model_id": "AARI-DBG-02",
        "task": "rank repair candidates only",
        "threshold": 0.5,
    }
    model_path = output_dir / "aari_dbg02_repair_ranker.joblib"
    joblib.dump(artifact, model_path, compress=3)
    rss_raw = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    rss_mib = rss_raw / 1024.0 if platform.system() != "Darwin" else rss_raw / 1048576.0

    manifest = {
        "model_id": "AARI-DBG-02",
        "model_type": "CPU-only character n-gram HashingVectorizer + SGD logistic pair ranker",
        "task": "score an externally proposed candidate against its bug report; not code generation",
        "dataset": DATASET_ID,
        "dataset_revision": DATASET_REVISION,
        "dataset_card_declared_license": DATASET_LICENSE,
        "row_licence_policy": "only exact allowlisted permissive row_licence values; unknown/other excluded",
        "group_split": data_stats["group_split_field"] + " SHA-256 bucket 70/15/15",
        "group_split_note": data_stats["group_split_note"],
        "runtime_budget": {
            "aari_core_ram_max_mb": 128,
            "aari_local_state_max_mb": 200,
            "cpu": "maximum permitted by host/device policy",
            "gpu": "none",
        },
        "deployment_status": "RESEARCH_ONLY",
        "source_files": file_manifest,
        "policy": "A high score is a ranking hint, never proof of correctness; tests and the repair gate remain mandatory.",
    }
    metrics = {
        "model_id": "AARI-DBG-02",
        "status": "TRAINED_RESEARCH_CANDIDATE_RANKER",
        "dataset": DATASET_ID,
        "dataset_revision": DATASET_REVISION,
        "dataset_card_declared_license": DATASET_LICENSE,
        "data_filtering": data_stats,
        "split": {
            "method": "project-group hash 70/15/15",
            "train_candidates": int(len(train_idx)),
            "validation_candidates": int(len(valid_idx)),
            "test_candidates": int(len(test_idx)),
            "train_projects": int(len(set(groups[train_idx].tolist()))),
            "validation_projects": int(len(set(groups[valid_idx].tolist()))),
            "test_projects": int(len(set(groups[test_idx].tolist()))),
        },
        "epoch_validation": epoch_reports,
        "selected_epoch": int(np.argmax([item["validation"]["average_precision"] for item in epoch_reports]) + 1),
        "held_out_test": test_metrics,
        "test_latency_ms_per_candidate": test_latency_ms,
        "model_artifact_bytes": model_path.stat().st_size,
        "training_host_peak_rss_mib": rss_mib,
        "runtime_budget": manifest["runtime_budget"],
        "warning": (
            "This model ranks candidate patches from its training distribution. It cannot write a patch, "
            "prove program correctness, or replace executing project tests. Several source classes are "
            "synthetically generated; product promotion requires a source-by-source licence audit and "
            "independent repository-level test benchmark."
        ),
    }
    (output_dir / "model_manifest.json").write_text(json.dumps(manifest, indent=2))
    (output_dir / "metrics.json").write_text(json.dumps(metrics, indent=2))
    return metrics


def self_test(output_dir: Path) -> dict:
    records = []
    for i in range(600):
        group = "project-" + str(i % 60)
        buggy = "def calculate(x): return x + 1 # wrong " + str(i)
        solution = "def calculate(x): return x * 2 # correct " + str(i)
        records.append({
            "row_licence": "MIT",
            "prompt": "Fix calculate so it doubles the input.",
            "buggy": buggy,
            "solution": solution,
            "source_repo": group,
            "source": "synthetic-fixture",
            "provenance_class": "synthetic-fixture",
        })
    # Explicit synthetic fixture is kept separate from all real-data reports.
    for i, row in enumerate(records):
        row["row_licence"] = "MIT"
    return _train_synthetic_records(records, output_dir)


def _train_synthetic_records(records: list[dict], output_dir: Path) -> dict:
    texts, labels, groups, stats = build_examples(records)
    train_idx, valid_idx, test_idx = split_indices(groups)
    x_train = [texts[i] for i in train_idx]
    y_train = labels[train_idx]
    x_valid = [texts[i] for i in valid_idx]
    y_valid = labels[valid_idx]
    x_test = [texts[i] for i in test_idx]
    y_test = labels[test_idx]
    vectorizer = make_vectorizer()
    classifier = SGDClassifier(loss="log_loss", alpha=2e-5, average=True, random_state=SEED)
    classifier.fit(vectorizer.transform(x_train), y_train)
    metrics = metrics_for(classifier, vectorizer, x_test, y_test)
    output_dir.mkdir(parents=True, exist_ok=True)
    model_path = output_dir / "aari_dbg02_repair_ranker.joblib"
    joblib.dump({"model": classifier, "vectorizer": vectorizer}, model_path, compress=3)
    result = {
        "model_id": "AARI-DBG-02",
        "status": "SYNTHETIC_SMOKE_ONLY",
        "data_filtering": stats,
        "split": {"train": len(train_idx), "validation": len(valid_idx), "test": len(test_idx)},
        "held_out_test": metrics,
        "model_artifact_bytes": model_path.stat().st_size,
        "warning": "Synthetic smoke test only; not a real code repair result.",
    }
    (output_dir / "metrics.json").write_text(json.dumps(result, indent=2))
    return result


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--cache-dir", type=Path, default=Path("/tmp/aari-dbg-pool"))
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        metrics = self_test(args.output_dir)
    else:
        records, file_manifest = download_pool(args.cache_dir)
        metrics = train(records, args.output_dir, file_manifest)
    print(json.dumps({
        "model_id": "AARI-DBG-02",
        "status": metrics["status"],
        "split": metrics.get("split"),
        "held_out_test": metrics.get("held_out_test"),
        "artifact_bytes": metrics.get("model_artifact_bytes"),
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
