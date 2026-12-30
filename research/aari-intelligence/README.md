# AARI intelligence research archive

This directory retains research notes and evaluation evidence from earlier AARI tracks. The previous Python training, ranking, and scoring executables have been retired during the Rust migration.

The current Rust runtime primitive is crates/alphex-ai. It is an advisory online estimator, not a trained production AARI/DSA model. It cannot generate or apply patches and cannot authorize privileged work.

Future Rust research must retain the previous controls: source and licence provenance, privacy review, grouped and temporal splits, baseline comparison, test-set isolation, deterministic validation, and review gates. No research score is automatically promoted into a runtime.
