#!/usr/bin/env python3
"""Score one proposed repair candidate. This tool never edits or applies source."""
from __future__ import annotations

import argparse
import json
from pathlib import Path

import joblib

from train_repair_ranker import candidate_text


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--input", type=Path, required=True)
    args = parser.parse_args()

    payload = json.loads(args.input.read_text(encoding="utf-8"))
    prompt = payload.get("prompt", "")
    candidate = payload.get("candidate", "")
    if not isinstance(prompt, str) or not isinstance(candidate, str):
        raise ValueError("prompt and candidate must be strings")

    artifact = joblib.load(args.model)
    model = artifact["model"]
    vectorizer = artifact["vectorizer"]
    text = candidate_text(prompt, candidate)
    score = float(model.predict_proba(vectorizer.transform([text]))[0, 1])
    print(json.dumps({
        "model_id": "AARI-DBG-02",
        "score": score,
        "meaning": "similarity to repaired candidates in the research training distribution; not proof of correctness",
        "action": "REVIEW_ONLY",
        "patch_applied": False,
        "required_next_steps": [
            "run the project's failing tests",
            "run all relevant regression tests",
            "run static and security checks",
            "pass the AARI repair gate",
            "obtain required reviewer approval",
        ],
    }, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
