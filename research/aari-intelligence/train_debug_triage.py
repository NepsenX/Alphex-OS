#!/usr/bin/env python3
"""AARI-DBG-01: CPU-only bug-report triage classifier; not a code-repair model."""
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
from sklearn.feature_extraction.text import HashingVectorizer
from sklearn.linear_model import SGDClassifier
from sklearn.metrics import accuracy_score, balanced_accuracy_score, f1_score
from sklearn.model_selection import train_test_split


DATASET_ID = "stindardlogic/code-debugging-sft-50k"
SEED = 41
N_FEATURES = 1 << 17
MAX_PROMPT_CHARS = 10000
BATCH_SIZE = 256
EPOCHS = 5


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


def extract_prompt(row: dict) -> tuple[str, str, str, str]:
    conversations = row.get("conversations") or []
    prompt = ""
    for message in conversations:
        speaker = str(message.get("from", message.get("role", ""))).lower()
        if speaker in ("human", "user"):
            prompt = str(message.get("value", message.get("content", "")))
            break
    metadata = row.get("metadata") or {}
    language = str(metadata.get("language", "unknown"))
    category = str(metadata.get("bug_category", "unknown"))
    difficulty = str(metadata.get("difficulty", "unknown"))
    if not prompt.strip():
        raise ValueError("Dataset row has no human/user bug report.")
    if category == "unknown":
        raise ValueError("Dataset row has no metadata bug_category.")
    text = (
        "[LANG=" + language.lower() + "] "
        "[DIFFICULTY=" + difficulty.lower() + "]\n"
        + prompt[:MAX_PROMPT_CHARS]
    )
    return text, category, language, str(row.get("id", ""))


def collect_examples(rows) -> tuple[list[str], list[str], dict]:
    texts = []
    labels = []
    seen = set()
    counters = {"rows_seen": 0, "empty_or_invalid": 0, "exact_duplicates_removed": 0}
    for row in rows:
        counters["rows_seen"] += 1
        try:
            text, label, language, _ = extract_prompt(row)
        except (ValueError, TypeError, AttributeError):
            counters["empty_or_invalid"] += 1
            continue
        digest = hashlib.sha256((language.lower() + "\0" + text).encode("utf-8", "replace")).digest()
        if digest in seen:
            counters["exact_duplicates_removed"] += 1
            continue
        seen.add(digest)
        texts.append(text)
        labels.append(label)
    counters["examples_kept"] = len(texts)
    return texts, labels, counters


def evaluate(model, vectorizer, texts: list[str], labels: np.ndarray) -> dict:
    probabilities = []
    predictions = []
    for start in range(0, len(texts), BATCH_SIZE):
        matrix = vectorizer.transform(texts[start:start + BATCH_SIZE])
        probabilities.append(model.predict_proba(matrix))
        predictions.extend(model.predict(matrix).tolist())
    probs = np.vstack(probabilities)
    predicted = np.asarray(predictions)
    classes = list(model.classes_)
    top_k = min(3, len(classes))
    top_indices = np.argsort(probs, axis=1)[:, -top_k:]
    top_labels = np.asarray(classes)[top_indices]
    top3 = float(np.mean([labels[i] in top_labels[i] for i in range(len(labels))]))
    return {
        "n": int(len(labels)),
        "accuracy": float(accuracy_score(labels, predicted)),
        "balanced_accuracy": float(balanced_accuracy_score(labels, predicted)),
        "macro_f1": float(f1_score(labels, predicted, average="macro", zero_division=0)),
        "weighted_f1": float(f1_score(labels, predicted, average="weighted", zero_division=0)),
        "top_3_accuracy": top3,
    }


def train_from_examples(texts: list[str], labels: list[str], output_dir: Path,
                        dataset_kind: str, counters: dict) -> dict:
    if len(texts) < 300:
        raise RuntimeError("Not enough examples to train a meaningful triage classifier.")
    label_array = np.asarray(labels, dtype=str)
    classes, counts = np.unique(label_array, return_counts=True)
    if len(classes) < 3 or np.min(counts) < 10:
        raise RuntimeError("Need at least three bug categories and ten examples per category.")
    all_indices = np.arange(len(texts))
    train_indices, holdout_indices = train_test_split(
        all_indices, test_size=0.30, random_state=SEED, stratify=label_array
    )
    validation_indices, test_indices = train_test_split(
        holdout_indices,
        test_size=0.50,
        random_state=SEED,
        stratify=label_array[holdout_indices],
    )
    train_texts = [texts[i] for i in train_indices]
    valid_texts = [texts[i] for i in validation_indices]
    test_texts = [texts[i] for i in test_indices]
    y_train = label_array[train_indices]
    y_valid = label_array[validation_indices]
    y_test = label_array[test_indices]

    train_classes, train_counts = np.unique(y_train, return_counts=True)
    total = float(len(y_train))
    class_weights = {
        label: total / (len(train_classes) * float(count))
        for label, count in zip(train_classes, train_counts)
    }
    sample_weights = np.asarray([class_weights[label] for label in y_train], dtype=np.float32)

    vectorizer = make_vectorizer()
    classifier = SGDClassifier(
        loss="log_loss",
        alpha=5e-5,
        average=True,
        random_state=SEED,
        max_iter=1,
        tol=None,
    )
    best_model = None
    best_macro_f1 = -1.0
    epoch_reports = []
    for epoch in range(EPOCHS):
        rng = np.random.default_rng(SEED + epoch)
        order = rng.permutation(len(train_texts))
        for start in range(0, len(order), BATCH_SIZE):
            positions = order[start:start + BATCH_SIZE]
            batch_text = [train_texts[int(i)] for i in positions]
            batch_labels = y_train[positions]
            matrix = vectorizer.transform(batch_text)
            classifier.partial_fit(
                matrix,
                batch_labels,
                classes=train_classes if epoch == 0 and start == 0 else None,
                sample_weight=sample_weights[positions],
            )
        validation_metrics = evaluate(classifier, vectorizer, valid_texts, y_valid)
        epoch_reports.append({"epoch": epoch + 1, "validation": validation_metrics})
        if validation_metrics["macro_f1"] > best_macro_f1:
            best_macro_f1 = validation_metrics["macro_f1"]
            best_model = copy.deepcopy(classifier)

    if best_model is None:
        raise RuntimeError("No validation-selected model was produced.")
    start_time = time.perf_counter()
    test_metrics = evaluate(best_model, vectorizer, test_texts, y_test)
    latency_ms = (time.perf_counter() - start_time) * 1000.0 / max(len(test_texts), 1)

    output_dir.mkdir(parents=True, exist_ok=True)
    model_path = output_dir / "aari_dbg01_triage.joblib"
    joblib.dump(best_model, model_path, compress=3)
    rss_raw = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    rss_mib = rss_raw / 1024.0 if platform.system() != "Darwin" else rss_raw / 1048576.0
    manifest = {
        "model_id": "AARI-DBG-01",
        "model_type": "CPU-only HashingVectorizer + SGD multinomial-style linear triage classifier",
        "dataset": DATASET_ID if dataset_kind == "SYNTHETIC_DATASET_CARD" else "original local synthetic smoke fixtures",
        "dataset_license": "Apache-2.0 declared by source card" if dataset_kind == "SYNTHETIC_DATASET_CARD" else "not applicable",
        "dataset_kind": dataset_kind,
        "task": "bug-category triage only; no patch generation",
        "input": "first human/user message, language and difficulty metadata; assistant answers are excluded",
        "classes": classes.tolist(),
        "vectorizer": {
            "analyzer": "char",
            "ngram_range": [3, 5],
            "n_features": N_FEATURES,
            "max_prompt_chars": MAX_PROMPT_CHARS,
            "normalize": "l2",
        },
        "training": {"seed": SEED, "epochs": EPOCHS, "batch_size": BATCH_SIZE},
        "runtime_budget": {
            "aari_core_ram_max_mb": 128,
            "aari_local_state_max_mb": 200,
            "cpu": "maximum permitted by host/device policy",
            "gpu": "none",
        },
        "deployment_status": "RESEARCH_ONLY",
    }
    metrics = {
        "model_id": "AARI-DBG-01",
        "status": "TRAINED_RESEARCH_TRIAGE_ONLY",
        "dataset_kind": dataset_kind,
        "source_dataset": DATASET_ID if dataset_kind == "SYNTHETIC_DATASET_CARD" else None,
        "source_card_license": "Apache-2.0" if dataset_kind == "SYNTHETIC_DATASET_CARD" else None,
        "data_counters": counters,
        "split": {
            "method": "deterministic stratified 70/15/15 split after exact prompt de-duplication",
            "train": int(len(train_indices)),
            "validation": int(len(validation_indices)),
            "test": int(len(test_indices)),
            "labels": {label: int(count) for label, count in zip(classes, counts)},
        },
        "epoch_validation": epoch_reports,
        "selected_epoch": int(np.argmax([r["validation"]["macro_f1"] for r in epoch_reports]) + 1),
        "held_out_test": test_metrics,
        "test_prediction_latency_ms_per_sample": latency_ms,
        "model_artifact_bytes": model_path.stat().st_size,
        "training_host_peak_rss_mib": rss_mib,
        "runtime_budget": manifest["runtime_budget"],
        "warning": (
            "The source card describes its 50K examples as synthetic. This measures only synthetic "
            "bug-category triage, not real-world defect diagnosis, patch quality, or test success. "
            "A separate code-reasoning worker and isolated test/rollback system are required for repair."
        ),
    }
    (output_dir / "model_manifest.json").write_text(json.dumps(manifest, indent=2))
    (output_dir / "metrics.json").write_text(json.dumps(metrics, indent=2))
    return metrics


def synthetic_self_test(output_dir: Path) -> dict:
    categories = ["type_mismatch", "logic_error", "off_by_one"]
    rows = []
    for i in range(450):
        category = categories[i % len(categories)]
        prompt = {
            "type_mismatch": "The function receives a string but tries to add an integer. Show the failing input and error.",
            "logic_error": "The result is wrong for a valid input because a condition selects the wrong branch.",
            "off_by_one": "The loop processes one item too few at the last index and the test fails.",
        }[category]
        rows.append({
            "conversations": [{"from": "human", "value": prompt + " Fixture " + str(i)}],
            "metadata": {"language": ["python", "javascript", "go"][i % 3], "bug_category": category, "difficulty": "medium"},
            "id": "synthetic-" + str(i),
        })
    texts, labels, counters = collect_examples(rows)
    return train_from_examples(texts, labels, output_dir, "SYNTHETIC_SMOKE_ONLY", counters)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        metrics = synthetic_self_test(args.output_dir)
    else:
        from datasets import load_dataset
        dataset = load_dataset(DATASET_ID, split="train")
        texts, labels, counters = collect_examples(dataset)
        metrics = train_from_examples(texts, labels, args.output_dir, "SYNTHETIC_DATASET_CARD", counters)
    print(json.dumps({
        "model_id": "AARI-DBG-01",
        "status": metrics["status"],
        "dataset_kind": metrics["dataset_kind"],
        "split": metrics["split"],
        "held_out_test": metrics["held_out_test"],
        "artifact_bytes": metrics["model_artifact_bytes"],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
