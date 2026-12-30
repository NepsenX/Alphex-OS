# Linux kernel reference experiment

This directory preserves an earlier experiment that built an upstream Linux kernel using candidate configuration fragments.

It is retained for historical research and comparison only. It is **not** the Alphex product kernel, is not used by the Alphex boot architecture and must not be used as the production OS build path.

Alphex's product kernel is independently designed. Any source reuse from Linux must follow docs/CODE-REUSE-POLICY.md, preserve licensing and provenance, and be ported to Alphex interfaces where required.

The previous script is retained under scripts/build-linux-kernel-reference.sh. It builds only a caller-supplied Linux source tree.
