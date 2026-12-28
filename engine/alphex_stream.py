#!/usr/bin/env python3
"""
Alphex Out-of-Core Streaming Inference Engine (Minimal Proof-of-Concept)

Demonstrates how a multi-layer matrix-vector workload can execute inside a
strict RAM budget by streaming one layer tile at a time from disk instead of
loading the entire model into memory at once.
"""

from __future__ import annotations

import argparse
import os
import resource
import struct
import tempfile
import time


def create_dummy_model(path: str, dim: int, num_layers: int) -> int:
    """Create a binary file storing `num_layers` float32 matrices (dim x dim)."""
    total_bytes = 0
    with open(path, "wb") as f:
        for layer in range(num_layers):
            # Deterministic lightweight weights without requiring numpy
            row = [((layer + 1) * 0.001 + (j % 7) * 0.0001) for j in range(dim)]
            packed_row = struct.pack(f"{dim}f", *row)
            for _ in range(dim):
                f.write(packed_row)
                total_bytes += len(packed_row)
    return total_bytes


def streaming_forward(
    model_path: str,
    dim: int,
    num_layers: int,
    tile_rows: int,
) -> tuple[list[float], float, int]:
    """
    Execute a forward pass by reading at most `tile_rows` rows from disk per step.
    Returns (output_vector, elapsed_seconds, peak_tile_bytes).
    """
    x = [1.0 / dim for _ in range(dim)]
    row_bytes = dim * 4  # float32
    peak_tile_bytes = tile_rows * row_bytes
    row_fmt = f"{dim}f"

    start = time.perf_counter()
    with open(model_path, "rb") as f:
        for _layer in range(num_layers):
            y = [0.0] * dim
            for r0 in range(0, dim, tile_rows):
                rows_to_read = min(tile_rows, dim - r0)
                chunk = f.read(rows_to_read * row_bytes)
                for offset_row in range(rows_to_read):
                    s = offset_row * row_bytes
                    weights = struct.unpack(row_fmt, chunk[s : s + row_bytes])
                    acc = 0.0
                    for w, xv in zip(weights, x):
                        acc += w * xv
                    # Simple ReLU-like clamp to keep values bounded
                    y[r0 + offset_row] = acc if acc > 0.0 else 0.0
            x = y
    elapsed = time.perf_counter() - start
    return x, elapsed, peak_tile_bytes


def main() -> None:
    parser = argparse.ArgumentParser(description="Alphex Out-of-Core Streaming Demo")
    parser.add_argument("--dim", type=int, default=256, help="Matrix dimension (default: 256)")
    parser.add_argument("--layers", type=int, default=8, help="Number of layers (default: 8)")
    parser.add_argument("--tile-rows", type=int, default=16, help="Rows streamed per read (default: 16)")
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as tmp:
        model_path = os.path.join(tmp, "alphex_model.bin")
        model_bytes = create_dummy_model(model_path, args.dim, args.layers)
        out, elapsed, peak_tile_bytes = streaming_forward(
            model_path, args.dim, args.layers, args.tile_rows
        )
        # Linux ru_maxrss is in kilobytes
        max_rss_kb = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss

    print("=== Alphex Out-of-Core Streaming Engine ===")
    print(f"Model size on disk : {model_bytes / (1024 * 1024):.2f} MiB ({args.layers} layers, {args.dim}x{args.dim} float32)")
    print(f"Streaming tile buf : {peak_tile_bytes / 1024:.2f} KiB ({args.tile_rows} rows/read)")
    print(f"Process Peak RSS   : {max_rss_kb / 1024:.2f} MiB")
    print(f"Elapsed time       : {elapsed:.4f} s")
    print(f"Output[0..3]       : {[round(v, 6) for v in out[:4]]}")


if __name__ == "__main__":
    main()
