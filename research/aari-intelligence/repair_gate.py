#!/usr/bin/env python3
"""Non-destructive gate for proposed repairs; never applies a patch."""
from __future__ import annotations

from pathlib import PurePosixPath
from typing import Any

SENSITIVE_PATH_PARTS = {
    "kernel", "boot", "bootloader", "init", "security", "auth",
    "identity", "permissions", "firewall", "network", "systemd",
}


def evaluate_patch(
    *,
    changed_paths: list[str],
    expected_paths: list[str],
    test_results: dict[str, bool],
    required_tests: list[str],
    original_preserved: bool,
    reversible: bool,
    static_checks_passed: bool,
    security_policy_clear: bool,
) -> dict[str, Any]:
    """Classify a patch candidate. READY_FOR_REVIEW is not permission to apply."""
    raw_paths = [str(p) for p in changed_paths]
    normalized = [str(PurePosixPath(p)) for p in raw_paths]
    expected = {str(PurePosixPath(p)) for p in expected_paths}
    unexpected = sorted(set(normalized) - expected)
    invalid_paths = sorted(
        raw for raw in raw_paths
        if not raw or raw.startswith("/") or ".." in PurePosixPath(raw).parts
    )
    sensitive = sorted(
        p for p in normalized
        if set(PurePosixPath(p).parts) & SENSITIVE_PATH_PARTS
    )
    missing_tests = sorted(t for t in required_tests if t not in test_results)
    failed_tests = sorted(t for t in required_tests if test_results.get(t) is not True)

    reasons = []
    if invalid_paths:
        reasons.append("invalid_or_traversal_paths")
    if unexpected:
        reasons.append("patch_touched_unexpected_paths")
    if not original_preserved:
        reasons.append("original_source_not_preserved")
    if not reversible:
        reasons.append("rollback_path_not_verified")
    if not static_checks_passed:
        reasons.append("static_checks_failed_or_missing")
    if not security_policy_clear:
        reasons.append("security_policy_not_clear")
    if missing_tests:
        reasons.append("required_tests_missing")
    if failed_tests:
        reasons.append("required_tests_failed")
    if not raw_paths:
        reasons.append("patch_has_no_changed_paths")

    if reasons:
        action = "REJECT_PATCH"
    elif sensitive:
        action = "ADMIN_REVIEW_REQUIRED"
        reasons.append("sensitive_system_path_touched")
    else:
        action = "READY_FOR_REVIEW"
        reasons.append("checks_passed_but_human_release_approval_is_still_required")

    return {
        "action": action,
        "patch_applied": False,
        "live_system_modified": False,
        "changed_paths": normalized,
        "unexpected_paths": unexpected,
        "sensitive_paths": sensitive,
        "missing_tests": missing_tests,
        "failed_tests": failed_tests,
        "reasons": reasons,
    }
