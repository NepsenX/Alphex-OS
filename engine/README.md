# Rust intelligence foundation

The active Rust intelligence primitive is in crates/alphex-ai. It provides a small bounded online estimator whose output authority is AdvisoryOnly. It converts only validated ADI observations; Unknown telemetry is not silently converted into zero. No trained production model weights are included.

UPUP and ADI are represented by typed Rust contracts in crates/alphex-upup. Live device telemetry providers are not present, and the model cannot inspect hidden hardware signals or make privileged decisions.

The earlier Python research trainers are retired from the active build. Historical metrics and dataset notes remain in research/. A rights-reviewed Rust-native large-scale training pipeline is still future work; no billion-row training run is claimed.
