#!/usr/bin/env python3
"""Deterministic defensive policy gate. Does not scan, delete, or execute source code."""
from __future__ import annotations

from typing import Any

PRIVILEGED_SCOPES = {
    "kernel", "bootloader", "identity", "permissions", "firewall",
    "filesystem", "network", "security-policy", "system-service",
}
SEVERE = {"critical", "high"}


def decide(
    findings: list[dict[str, Any]],
    *,
    provenance_verified: bool,
    signature_valid: bool,
    requested_scope: str = "application",
) -> dict[str, Any]:
    """Return a non-destructive action based on trusted scanner outputs.

    This function never removes source lines or grants permission to execute code.
    Even an empty finding list only allows the artifact into an isolated test
    stage, not into the live OS.
    """
    reasons: list[str] = []
    severe_confirmed = []
    uncertain = []

    for finding in findings:
        severity = str(finding.get("severity", "unknown")).lower()
        confidence = str(finding.get("confidence", "unknown")).lower()
        confirmed = finding.get("confirmed") is True
        if severity in SEVERE and confidence in {"high", "confirmed"} and confirmed:
            severe_confirmed.append(str(finding.get("rule_id", "unspecified-rule")))
        elif finding.get("status") == "unknown" or confidence not in {"high", "confirmed"} or not confirmed:
            uncertain.append(str(finding.get("rule_id", "unspecified-rule")))

    if not provenance_verified:
        reasons.append("package_or_source_provenance_not_verified")
    if not signature_valid:
        reasons.append("signature_missing_or_invalid")
    if requested_scope.lower() in PRIVILEGED_SCOPES:
        reasons.append("privileged_scope_requires_administrator_approval")
    if severe_confirmed:
        reasons.append("confirmed_high_or_critical_findings:" + ",".join(severe_confirmed))
    if uncertain:
        reasons.append("uncertain_findings_require_review:" + ",".join(uncertain))

    if not provenance_verified or not signature_valid or severe_confirmed:
        action = "QUARANTINE_FOR_REVIEW"
    elif requested_scope.lower() in PRIVILEGED_SCOPES or uncertain:
        action = "REVIEW_REQUIRED"
    else:
        action = "ALLOW_TO_ISOLATED_TESTS_ONLY"

    return {
        "action": action,
        "live_install_authorized": False,
        "source_modification_performed": False,
        "reasons": reasons or ["no_policy_findings_from_supplied_scanners"],
        "next_step": (
            "preserve_original_and_review_a_reversible_diff"
            if action != "ALLOW_TO_ISOLATED_TESTS_ONLY"
            else "run_isolated_tests_then_request_normal_release_approval"
        ),
    }
