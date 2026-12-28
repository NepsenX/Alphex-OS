# ⚡ Alphex Engine & Tiny ML Governor

Lightweight, zero-dependency proof-of-concept components built for **Alphex-OS** to demonstrate **low-RAM, CPU-only** data streaming and adaptive resource management.

## Components

| File | Purpose | Dependencies |
| :--- | :--- | :--- |
| `alphex_stream.c` | Zero-dependency **C** out-of-core tiled matrix streaming engine (`64 MiB` disk model processed with a `32 KiB` RAM tile buffer) | Pure C + POSIX |
| `alphex_stream.py` | Readable **Python** reference version of the streaming engine | Python 3 stdlib |
| `alphex_ml_governor.c` | Ultra-tiny **online logistic-regression ML governor** (`48 bytes` model state) that predicts memory/CPU pressure risk and recommends OS throttling/reclaim actions | Pure C (`-lm`) |

## Build & Run

```bash
# Out-of-core streaming engine (C)
gcc -O3 -Wall -Wextra engine/alphex_stream.c -o /tmp/alphex_stream
/tmp/alphex_stream 512 64 16

# Tiny ML Resource Governor (C)
gcc -O3 -Wall -Wextra engine/alphex_ml_governor.c -lm -o /tmp/alphex_ml_governor
/tmp/alphex_ml_governor

# Python reference demo
python3 engine/alphex_stream.py --dim 512 --layers 32 --tile-rows 16
```
