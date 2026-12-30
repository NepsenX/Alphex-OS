# Alphex execution and intelligence engines

The `engine/` directory contains user-space research and runtime contracts, not the privileged kernel.

- `alphex_ml_governor.c` is a synthetic smoke-test demonstration, not a trained kernel controller.
- `alphex_stream.c` and `alphex_stream.py` are bounded streaming demonstrations.
- `co_model_scene.c` generates deterministic display geometry for the 2D preview; it is not UPUP or a hardware sensor.
- `upup/` defines the versioned Co-Model / UPUP observation and advisory-hint contract.

UPUP must run as a non-privileged observation/orchestration service. The kernel revalidates every hint. ML never grants permissions, writes processor control registers, changes firmware or bypasses quotas. See `docs/UPUP-CO-MODEL.md` and `research/upup-1b/`.
