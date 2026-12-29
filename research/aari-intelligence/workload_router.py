#!/usr/bin/env python3
"""Evidence-based workload routing for DSA-2; never guesses missing requirements."""
from __future__ import annotations

from typing import Any


def _fits(requirements: dict[str, Any], device: dict[str, Any]) -> tuple[bool, list[str]]:
    reasons: list[str] = []
    checks = (
        ("peak_ram_bytes", "ram_available_bytes", "ram"),
        ("storage_bytes", "storage_available_bytes", "storage"),
        ("required_cpu_cores", "cpu_cores_allowed", "cpu"),
    )
    for required_key, available_key, label in checks:
        required = requirements.get(required_key)
        available = device.get(available_key)
        if required is None or available is None:
            reasons.append(label + "_requirement_or_capacity_unknown")
            continue
        if float(required) > float(available):
            reasons.append(label + "_insufficient")
    if requirements.get("requires_gpu") is True:
        if device.get("gpu_available") is not True:
            reasons.append("required_gpu_unavailable")
        required_vram = requirements.get("peak_vram_bytes")
        available_vram = device.get("gpu_memory_bytes")
        if required_vram is None or available_vram is None:
            reasons.append("gpu_memory_requirement_or_capacity_unknown")
        elif float(required_vram) > float(available_vram):
            reasons.append("gpu_memory_insufficient")
    required_arches = requirements.get("supported_architectures")
    arch = device.get("architecture")
    workload_key = str(requirements.get("benchmark_key") or requirements.get("name") or "")
    minimum_fps = requirements.get("minimum_fps")
    if minimum_fps is not None:
        measured_fps = (device.get("measured_fps_by_workload") or {}).get(workload_key)
        if measured_fps is None:
            reasons.append("fps_benchmark_unknown")
        elif float(measured_fps) < float(minimum_fps):
            reasons.append("fps_target_not_met")
    minimum_tokens = requirements.get("minimum_tokens_per_second")
    if minimum_tokens is not None:
        measured_tokens = (device.get("measured_tokens_per_second_by_model") or {}).get(workload_key)
        if measured_tokens is None:
            reasons.append("tokens_per_second_benchmark_unknown")
        elif float(measured_tokens) < float(minimum_tokens):
            reasons.append("tokens_per_second_target_not_met")
    if required_arches:
        if not arch:
            reasons.append("device_architecture_unknown")
        elif arch not in required_arches:
            reasons.append("unsupported_device_architecture")
    hard_failure = any(
        reason.endswith("_insufficient")
        or reason in {
            "required_gpu_unavailable",
            "gpu_memory_insufficient",
            "unsupported_device_architecture",
            "fps_target_not_met",
            "tokens_per_second_target_not_met",
        }
        for reason in reasons
    )
    unknown = any(reason.endswith("_unknown") for reason in reasons)
    return not hard_failure and not unknown, reasons


def route_workload(workload: dict[str, Any], device: dict[str, Any]) -> dict[str, Any]:
    """Choose local, quantized, segmented, authorized remote, queue, or unsupported.

    A model cannot run on the device unless all mandatory requirements are known
    and fit. A segmentable data-processing job is not the same as a monolithic
    model whose weights exceed memory.
    """
    name = str(workload.get("name", "unnamed-workload"))
    kind = str(workload.get("kind", "unknown"))
    if device.get("busy") is True:
        return {
            "route": "QUEUE",
            "workload": name,
            "reason": "device_reports_busy",
            "requirements_verified": False,
            "aari_core_budget": {"ram_max_mb": 128, "local_state_max_mb": 200, "gpu": "none"},
        }

    fits, reasons = _fits(workload, device)
    if fits:
        return {
            "route": "LOCAL",
            "workload": name,
            "reason": "all_declared_requirements_fit_measured_device_capacity",
            "requirements_verified": True,
            "aari_core_budget": {"ram_max_mb": 128, "local_state_max_mb": 200, "gpu": "none"},
        }

    for alternative in workload.get("verified_quantized_alternatives", []):
        alt_fits, alt_reasons = _fits(alternative, device)
        if alt_fits:
            return {
                "route": "QUANTIZED_LOCAL",
                "workload": name,
                "selected_variant": alternative.get("variant", "verified-quantized-variant"),
                "reason": "original_does_not_fit_but_verified_alternative_fits",
                "original_fit_reasons": reasons,
                "requirements_verified": True,
                "aari_core_budget": {"ram_max_mb": 128, "local_state_max_mb": 200, "gpu": "none"},
            }

    # Segmentation applies only where the workload explicitly declares safe, resumable
    # segments. It does not make a single model's full weight set smaller.
    if workload.get("can_segment_safely") is True and workload.get("segment_manifest_verified") is True:
        segment = workload.get("segment_requirements") or {}
        segment_fits, segment_reasons = _fits(segment, device)
        if segment_fits:
            return {
                "route": "SEGMENTED_LOCAL",
                "workload": name,
                "reason": "verified_restart_safe_segments_fit_device",
                "original_fit_reasons": reasons,
                "requirements_verified": True,
                "aari_core_budget": {"ram_max_mb": 128, "local_state_max_mb": 200, "gpu": "none"},
            }
        reasons.extend(["segment:" + item for item in segment_reasons])

    remote = workload.get("authorized_remote")
    if (
        isinstance(remote, dict)
        and remote.get("user_authorized") is True
        and remote.get("provider_verified") is True
        and remote.get("network_available") is True
        and remote.get("data_policy_approved") is True
    ):
        return {
            "route": "AUTHORIZED_REMOTE",
            "workload": name,
            "reason": "local_capacity_insufficient_and_remote_route_explicitly_authorized",
            "local_fit_reasons": reasons,
            "requirements_verified": True,
            "aari_core_budget": {"ram_max_mb": 128, "local_state_max_mb": 200, "gpu": "none"},
        }

    if any(item.endswith("_unknown") for item in reasons):
        return {
            "route": "UNSUPPORTED_OR_UNKNOWN",
            "workload": name,
            "reason": "missing_measured_requirements_or_device_capabilities",
            "details": reasons,
            "requirements_verified": False,
        }
    return {
        "route": "UNSUPPORTED",
        "workload": name,
        "reason": "declared_workload_requirements_exceed_available_device_resources",
        "details": reasons,
        "requirements_verified": True,
    }


if __name__ == "__main__":
    import json
    import sys
    request = json.load(sys.stdin)
    print(json.dumps(route_workload(request["workload"], request["device"]), indent=2))
