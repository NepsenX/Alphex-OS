#!/usr/bin/env python3
from __future__ import annotations

import importlib.util
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent


def load(name: str, filename: str):
    spec = importlib.util.spec_from_file_location(name, HERE / filename)
    if spec is None or spec.loader is None:
        raise RuntimeError("Could not import " + filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


resource_model = load("aari_train_resource", "train_resource.py")
security_model = load("aari_train_security", "train_security.py")
debug_model = load("aari_train_debug", "train_debug_triage.py")
security_policy = load("aari_security_policy", "security_policy.py")
repair_gate = load("aari_repair_gate", "repair_gate.py")
workload_router = load("aari_workload_router", "workload_router.py")
repair_ranker = load("aari_repair_ranker", "train_repair_ranker.py")


class ResourcePredictorTests(unittest.TestCase):
    def test_persistence_uses_latest_cpu_and_memory(self):
        import numpy as np
        x = np.asarray([[0.1, 0.2, 100, 120, 0.1, 20, 5, 5, 1]], dtype=float)
        result = resource_model.baseline_predictions(x, "persistence")
        self.assertEqual(result.tolist(), [[0.2, 120.0]])

    def test_candidate_must_improve_every_metric(self):
        targets = ["cpu", "memory"]
        baseline = {
            "cpu": {"mae": 1.0, "rmse": 2.0},
            "memory": {"mae": 3.0, "rmse": 4.0},
        }
        passing = {
            "cpu": {"mae": 0.9, "rmse": 1.9},
            "memory": {"mae": 2.9, "rmse": 3.9},
        }
        failing = {
            "cpu": {"mae": 0.8, "rmse": 1.8},
            "memory": {"mae": 2.8, "rmse": 4.1},
        }
        self.assertTrue(resource_model.all_metrics_better(passing, baseline, targets))
        self.assertFalse(resource_model.all_metrics_better(failing, baseline, targets))


class SecurityClassifierTests(unittest.TestCase):
    def test_input_is_bounded_and_language_tagged(self):
        value = security_model.input_text("Python", "x" * (security_model.MAX_CODE_CHARS + 100))
        self.assertTrue(value.startswith("[LANG=python]"))
        self.assertLessEqual(len(value), len("[LANG=python]\n") + security_model.MAX_CODE_CHARS)

    def test_security_smoke_training_is_explicitly_research_only(self):
        with tempfile.TemporaryDirectory() as folder:
            metrics = security_model.synthetic_self_test(Path(folder))
            self.assertEqual(metrics["status"], "TRAINED_RESEARCH_ONLY")
            self.assertEqual(metrics["provenance_gate"], "REVIEW_REQUIRED")
            self.assertIn("held_out_test", metrics)


class DebugTriageTests(unittest.TestCase):
    def test_only_user_prompt_and_metadata_label_are_used(self):
        row = {
            "id": "example",
            "conversations": [
                {"from": "system", "value": "do not use"},
                {"from": "human", "value": "My function fails with TypeError."},
                {"from": "gpt", "value": "SECRET_ASSISTANT_ANSWER_MUST_NOT_BE_USED"},
            ],
            "metadata": {"language": "Python", "bug_category": "type_mismatch", "difficulty": "easy"},
        }
        text, label, language, _ = debug_model.extract_prompt(row)
        self.assertIn("My function fails", text)
        self.assertNotIn("SECRET_ASSISTANT_ANSWER_MUST_NOT_BE_USED", text)
        self.assertEqual(label, "type_mismatch")
        self.assertEqual(language, "Python")

    def test_debug_smoke_training_is_triage_only(self):
        with tempfile.TemporaryDirectory() as folder:
            metrics = debug_model.synthetic_self_test(Path(folder))
            self.assertEqual(metrics["status"], "TRAINED_RESEARCH_TRIAGE_ONLY")
            self.assertEqual(metrics["dataset_kind"], "SYNTHETIC_SMOKE_ONLY")
            self.assertIn("held_out_test", metrics)


class DefensivePolicyTests(unittest.TestCase):
    def test_confirmed_critical_finding_is_quarantined_not_deleted(self):
        result = security_policy.decide(
            [{"rule_id": "TEST-RULE", "severity": "critical", "confidence": "high", "confirmed": True}],
            provenance_verified=True,
            signature_valid=True,
        )
        self.assertEqual(result["action"], "QUARANTINE_FOR_REVIEW")
        self.assertFalse(result["source_modification_performed"])
        self.assertFalse(result["live_install_authorized"])

    def test_untrusted_provenance_does_not_pass(self):
        result = security_policy.decide(
            [], provenance_verified=False, signature_valid=True
        )
        self.assertEqual(result["action"], "QUARANTINE_FOR_REVIEW")

    def test_privileged_changes_require_review(self):
        result = security_policy.decide(
            [], provenance_verified=True, signature_valid=True, requested_scope="kernel"
        )
        self.assertEqual(result["action"], "REVIEW_REQUIRED")


class RepairGateTests(unittest.TestCase):
    def test_patch_requires_every_check_and_never_applies_automatically(self):
        result = repair_gate.evaluate_patch(
            changed_paths=["src/example.py"],
            expected_paths=["src/example.py"],
            test_results={"unit": True, "regression": True},
            required_tests=["unit", "regression"],
            original_preserved=True,
            reversible=True,
            static_checks_passed=True,
            security_policy_clear=True,
        )
        self.assertEqual(result["action"], "READY_FOR_REVIEW")
        self.assertFalse(result["patch_applied"])
        self.assertFalse(result["live_system_modified"])

    def test_missing_test_rejects_patch(self):
        result = repair_gate.evaluate_patch(
            changed_paths=["src/example.py"],
            expected_paths=["src/example.py"],
            test_results={"unit": True},
            required_tests=["unit", "regression"],
            original_preserved=True,
            reversible=True,
            static_checks_passed=True,
            security_policy_clear=True,
        )
        self.assertEqual(result["action"], "REJECT_PATCH")

    def test_kernel_path_requires_admin_review(self):
        result = repair_gate.evaluate_patch(
            changed_paths=["kernel/scheduler.c"],
            expected_paths=["kernel/scheduler.c"],
            test_results={"unit": True},
            required_tests=["unit"],
            original_preserved=True,
            reversible=True,
            static_checks_passed=True,
            security_policy_clear=True,
        )
        self.assertEqual(result["action"], "ADMIN_REVIEW_REQUIRED")


class WorkloadRoutingTests(unittest.TestCase):
    def base_device(self):
        return {
            "ram_available_bytes": 16 * 1024**3,
            "storage_available_bytes": 100 * 1024**3,
            "cpu_cores_allowed": 8,
            "gpu_available": False,
            "gpu_memory_bytes": 0,
            "architecture": "x86_64",
        }

    def test_runs_locally_only_when_measured_capacity_fits(self):
        workload = {
            "name": "small-model",
            "kind": "llm",
            "peak_ram_bytes": 2 * 1024**3,
            "storage_bytes": 1 * 1024**3,
            "required_cpu_cores": 4,
            "requires_gpu": False,
            "supported_architectures": ["x86_64"],
        }
        self.assertEqual(workload_router.route_workload(workload, self.base_device())["route"], "LOCAL")

    def test_selects_verified_quantized_variant_when_original_does_not_fit(self):
        workload = {
            "name": "large-model",
            "kind": "llm",
            "peak_ram_bytes": 64 * 1024**3,
            "storage_bytes": 80 * 1024**3,
            "required_cpu_cores": 16,
            "requires_gpu": False,
            "supported_architectures": ["x86_64"],
            "verified_quantized_alternatives": [{
                "variant": "quantized-small",
                "peak_ram_bytes": 8 * 1024**3,
                "storage_bytes": 12 * 1024**3,
                "required_cpu_cores": 4,
                "requires_gpu": False,
                "supported_architectures": ["x86_64"],
            }],
        }
        result = workload_router.route_workload(workload, self.base_device())
        self.assertEqual(result["route"], "QUANTIZED_LOCAL")
        self.assertEqual(result["selected_variant"], "quantized-small")

    def test_missing_requirements_are_unknown_not_guessed(self):
        workload = {
            "name": "unmeasured-game",
            "kind": "game",
            "peak_ram_bytes": None,
            "storage_bytes": None,
            "required_cpu_cores": None,
            "requires_gpu": False,
        }
        self.assertEqual(
            workload_router.route_workload(workload, self.base_device())["route"],
            "UNSUPPORTED_OR_UNKNOWN",
        )

    def test_monolithic_workload_is_not_falsely_segmented(self):
        workload = {
            "name": "one-piece-large-model",
            "kind": "llm",
            "peak_ram_bytes": 64 * 1024**3,
            "storage_bytes": 80 * 1024**3,
            "required_cpu_cores": 20,
            "requires_gpu": False,
            "can_segment_safely": False,
            "segment_manifest_verified": False,
        }
        self.assertEqual(workload_router.route_workload(workload, self.base_device())["route"], "UNSUPPORTED")

    def test_remote_compute_requires_explicit_authorization(self):
        workload = {
            "name": "remote-model",
            "kind": "llm",
            "peak_ram_bytes": 64 * 1024**3,
            "storage_bytes": 80 * 1024**3,
            "required_cpu_cores": 20,
            "requires_gpu": False,
            "authorized_remote": {
                "user_authorized": True,
                "provider_verified": True,
                "network_available": True,
                "data_policy_approved": True,
            },
        }
        self.assertEqual(workload_router.route_workload(workload, self.base_device())["route"], "AUTHORIZED_REMOTE")

    def test_game_requires_measured_minimum_fps(self):
        workload = {
            "name": "game-target",
            "kind": "game",
            "benchmark_key": "gta-vi-target-build",
            "peak_ram_bytes": 8 * 1024**3,
            "storage_bytes": 120 * 1024**3,
            "required_cpu_cores": 4,
            "requires_gpu": True,
            "peak_vram_bytes": 4 * 1024**3,
            "minimum_fps": 1.0,
        }
        device = self.base_device()
        device["gpu_available"] = True
        device["gpu_memory_bytes"] = 8 * 1024**3
        self.assertEqual(
            workload_router.route_workload(workload, device)["route"],
            "UNSUPPORTED_OR_UNKNOWN",
        )
        device["measured_fps_by_workload"] = {"gta-vi-target-build": 0.8}
        self.assertEqual(
            workload_router.route_workload(workload, device)["route"],
            "UNSUPPORTED",
        )
        device["measured_fps_by_workload"]["gta-vi-target-build"] = 1.0
        self.assertEqual(
            workload_router.route_workload(workload, device)["route"],
            "LOCAL",
        )

    def test_large_model_requires_measured_throughput(self):
        workload = {
            "name": "large-model",
            "kind": "llm",
            "peak_ram_bytes": 8 * 1024**3,
            "storage_bytes": 10 * 1024**3,
            "required_cpu_cores": 4,
            "requires_gpu": False,
            "minimum_tokens_per_second": 1.0,
        }
        device = self.base_device()
        self.assertEqual(
            workload_router.route_workload(workload, device)["route"],
            "UNSUPPORTED_OR_UNKNOWN",
        )
        device["measured_tokens_per_second_by_model"] = {"large-model": 1.2}
        self.assertEqual(
            workload_router.route_workload(workload, device)["route"],
            "LOCAL",
        )



class RepairRankerTests(unittest.TestCase):
    def test_license_filter_requires_explicit_permissive_row_license(self):
        self.assertTrue(repair_ranker.approved_row_license("MIT"))
        self.assertTrue(repair_ranker.approved_row_license("Apache-2.0 OR MIT"))
        self.assertFalse(repair_ranker.approved_row_license(None))
        self.assertFalse(repair_ranker.approved_row_license("other"))
        self.assertFalse(repair_ranker.approved_row_license("GPL-3.0-only"))

    def test_pair_builder_never_uses_unapproved_source_code(self):
        rows = [{
            "row_licence": "other",
            "prompt": "fix bug",
            "buggy": "bad code",
            "solution": "good code",
            "source_repo": "example/project",
        }]
        texts, labels, groups, stats = repair_ranker.build_examples(rows)
        self.assertEqual(texts, [])
        self.assertEqual(labels.tolist(), [])
        self.assertEqual(groups.tolist(), [])
        self.assertEqual(stats["skipped_unapproved_row_license"], 1)

    def test_repair_ranker_smoke_is_explicitly_synthetic(self):
        with tempfile.TemporaryDirectory() as folder:
            metrics = repair_ranker.self_test(Path(folder))
            self.assertEqual(metrics["status"], "SYNTHETIC_SMOKE_ONLY")
            self.assertIn("held_out_test", metrics)


if __name__ == "__main__":
    unittest.main(verbosity=2)
