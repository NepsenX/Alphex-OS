# AARI Intelligence Research Tracks

This folder holds CPU-only research pipelines. Nothing in this folder grants production execution authority. `workload_router.py` provides the deterministic DSA routing prototype, and `WORKLOAD-MANIFEST-SCHEMA.json` defines the evidence required before it can route a workload.

## Track SEC-01 — code-security risk ranking

Dataset: ayshajavd/code-security-vulnerability-dataset

- Dataset card declares Apache-2.0.
- Dataset Viewer reports 175,419 rows: 140,335 train, 17,542 validation, 17,542 test.
- Eight columns include source code, fixed code when available, primary CWE, language, source, vulnerability boolean, and 31-dimensional labels.
- The card says it aggregates BigVul, a CWE-enriched BigVul/PrimeVul set, another multi-language set, and CyberNative DPO data.
- **Provenance caveat:** the card does not provide a per-record source-project licence manifest. A repository-level Apache-2.0 declaration cannot automatically relicense third-party source snippets. Train only as an explicitly labelled research experiment; do not redistribute the source data or promote the model to product use until source rights are audited.
- The model is a compact text/code-feature classifier. It ranks risk; it does not prove safety and cannot authorize or modify privileged code.
- The model's output action is always REVIEW_ONLY. Deterministic checks and a human/policy gate decide whether a change is blocked or quarantined.

Source: https://huggingface.co/datasets/ayshajavd/code-security-vulnerability-dataset

## Track DBG-01 — diagnostic triage

Dataset: stindardlogic/code-debugging-sft-50k

- Dataset card declares Apache-2.0.
- Dataset Viewer reports 50,000 training examples.
- The card describes five programming languages and 14 bug categories.
- The card tags and describes the examples as synthetic; the pipeline uses only the first user/human message plus the metadata bug category. It does not train on assistant answers or assistant reasoning.
- This is a triage classifier, not a code-generation model. A separate code-reasoning worker must propose patches, which are validated in an isolated workspace.
- A synthetic test result cannot be advertised as real-world debugger accuracy.

Source: https://huggingface.co/datasets/stindardlogic/code-debugging-sft-50k

## Track RDP-02 — resource-demand estimation

The previous AARI-RDP-01 experiment uses one Google Borg ClusterData 2011-2 task_usage shard:

- Google publishes the trace and documentation under CC-BY.
- One downloaded shard contained 323,179 valid rows and produced 50,000 contiguous samples.
- The earlier 29-node tree improved CPU RMSE but lost to persistence on CPU MAE and both memory metrics. Do not deploy that tree.
- The 2019 Borg trace is newer and covers eight cells, but the official documentation says it is about 2.4 TiB compressed and available through BigQuery. It is a future research candidate, not a file already downloaded here.

Sources:
- https://github.com/google/cluster-data/blob/master/ClusterData2011_2.md
- https://github.com/google/cluster-data/blob/master/ClusterData2019.md
- https://creativecommons.org/licenses/by/4.0/

## Repair-worker evaluation candidates

SWE-bench Verified contains 500 human-validated issue/patch tasks; the official SWE-bench repository declares MIT for the benchmark project. Use it as an evaluation benchmark only, and preserve the separate licences of the underlying repositories. A model should be judged by executing the benchmark's tests, not by text similarity to a patch.

Sources:
- https://huggingface.co/datasets/princeton-nlp/SWE-bench_Verified
- https://github.com/SWE-bench/SWE-bench

MouseWurX/bug-fix-lessons-machine-gradable reports 966 real-bug lessons and 48 planted mistakes; it lists multiple licences and a per-project licence field. It may be evaluated only after filtering every record by the exact project's licence and checking benchmark overlap. It is not included in the current training pipeline.

BugsInPy has no project-wide licence statement in its upstream repository issue tracker; it is not approved as training data until permission is clarified.

Sources:
- https://huggingface.co/datasets/MouseWurX/bug-fix-lessons-machine-gradable
- https://github.com/soarsmu/BugsInPy/issues/94

## Execution notes

- Use CPU only; AARI core has no GPU.
- Offline training hosts are separate from AARI's 128 MB runtime and 200 MB local-state limits.
- Keep training data, model artifacts, and logs out of the runtime package unless their exact size and licence have been approved.
- Each run writes JSON metrics, a model manifest, and a compressed research artifact.
- Test splits are not used to tune thresholds or model hyperparameters.
- Do not publish a single aggregate 99.99% accuracy figure.
