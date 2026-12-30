# UPUP 1B+ telemetry research target

The goal remains at least 1,000,000,000 unique, valid, deduplicated telemetry observations with usable labels for one declared prediction target. This is not a parameter or token count. Synthetic rows never count.

Dataset availability does not establish training permission. Each source requires version-specific licence, privacy, provenance, deduplication, grouping, split, and checksum review.

The previous Python manifest validator and streaming trainer have been retired from the active tree. The Rust estimator in crates/alphex-ai is not a replacement for that trainer. A complete Rust ingestion, manifest-audit, bounded streaming trainer, and distributed training pipeline is still required. No billion-row corpus has been approved, staged, or trained.
