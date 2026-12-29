# Alphex Engine & Tiny Resource Governor

Small C/Python demonstrations for Alphex resource-management research. These are prototypes, not production AARI or a general-purpose AI runtime.

## Components

| File | Purpose | Status |
|---|---|---|
| engine/alphex_stream.c | Bounded synthetic matrix-file generation and tiled disk streaming | Demonstration with validated arguments and file-size limits |
| engine/alphex_stream.py | Python reference implementation of the streaming idea | Demonstration with parameter and short-read validation |
| engine/alphex_ml_governor.c | Tiny logistic-style resource-risk experiment | Synthetic smoke test only; not trained on real device telemetry |

## Build and run

    gcc -O2 -Wall -Wextra -Werror engine/alphex_stream.c -o /tmp/alphex_stream
    /tmp/alphex_stream 256 16 16

    gcc -O2 -Wall -Wextra -Werror engine/alphex_ml_governor.c -lm -o /tmp/alphex_ml_governor
    /tmp/alphex_ml_governor

    python3 engine/alphex_stream.py --dim 128 --layers 8 --tile-rows 16

Invalid zero, malformed or over-limit dimensions should exit with an error instead of entering an unbounded loop or allocation.

## Important limits

- The generated matrix is synthetic. It is not a useful language model.
- The governor's small synthetic sample set only smoke-tests the update and inference path. It is not a valid real-world training/evaluation dataset.
- The governor prints recommendations only. It does not suspend tasks, reclaim memory or modify the OS.
- A production AARI model must be trained offline on suitable, licensed and labelled data, validated on held-out devices/time periods, exported as a versioned inference artifact and measured on target hardware.
- A small AARI process can orchestrate compilers and test tools, but those helper processes have separate budgets.
- Demonstration RSS output is an observation, not proof that an arbitrary workload meets the 20 MiB AARI target.
