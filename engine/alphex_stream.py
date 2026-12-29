#!/usr/bin/env python3
"""
Alphex out-of-core streaming demonstration.

Creates a synthetic matrix file and streams it in bounded tiles. This is an
I/O/memory-management demonstration, not a language-model implementation.
"""

from __future__ import annotations

import argparse
import os
import platform
import struct
import tempfile
import time

try:
    import resource
except ImportError:  # pragma: no cover - platform dependent
    resource = None


MAX_DIM = 2048
MAX_LAYERS = 256
MAX_TILE_ROWS = 128
MAX_MODEL_BYTES = 256 * 1024 * 1024


def validate_parameters(dim: int, num_layers: int, tile_rows: int) -> int:
    """Validate parameters and return the generated model size in bytes."""
    values = (("dim", dim), ("layers", num_layers), ("tile_rows", tile_rows))
    for name, value in values:
        if not isinstance(value, int) or isinstance(value, bool) or value <= 0:
            raise ValueError(f"{name} must be a positive integer")

    if dim > MAX_DIM:
        raise ValueError(f"dim must be <= {MAX_DIM}")
    if num_layers > MAX_LAYERS:
        raise ValueError(f"layers must be <= {MAX_LAYERS}")
    if tile_rows > MAX_TILE_ROWS or tile_rows > dim:
        raise ValueError(f"tile_rows must be <= {min(MAX_TILE_ROWS, dim)}")

    model_bytes = num_layers * dim * dim * 4
    if model_bytes > MAX_MODEL_BYTES:
        raise ValueError("generated model file must be <= 256 MiB")
    return model_bytes


def create_dummy_model(path: str, dim: int, num_layers: int) -> int:
    """Create a bounded binary file containing float32 matrices."""
    validate_parameters(dim, num_layers, 1)
    total_bytes = 0
    with open(path, "wb") as stream:
        for layer in range(num_layers):
            row = [
                ((layer + 1) * 0.001 + (column % 7) * 0.0001)
                for column in range(dim)
            ]
            packed_row = struct.pack(f"{dim}f", *row)
            for _ in range(dim):
                stream.write(packed_row)
                total_bytes += len(packed_row)
    return total_bytes


def streaming_forward(
    model_path: str,
    dim: int,
    num_layers: int,
    tile_rows: int,
) -> tuple[list[float], float, int]:
    """Stream at most tile_rows matrix rows per step."""
    validate_parameters(dim, num_layers, tile_rows)

    x = [1.0 / dim for _ in range(dim)]
    row_bytes = dim * 4
    peak_tile_bytes = tile_rows * row_bytes
    row_format = f"{dim}f"

    start = time.perf_counter()
    with open(model_path, "rb") as stream:
        for _layer in range(num_layers):
            y = [0.0] * dim
            for row_start in range(0, dim, tile_rows):
                rows_to_read = min(tile_rows, dim - row_start)
                expected_bytes = rows_to_read * row_bytes
                chunk = stream.read(expected_bytes)
                if len(chunk) != expected_bytes:
                    raise ValueError("truncated model file: not enough bytes for tile")

                for offset_row in range(rows_to_read):
                    byte_start = offset_row * row_bytes
                    weights = struct.unpack(
                        row_format, chunk[byte_start : byte_start + row_bytes]
                    )
                    accumulator = sum(weight * value for weight, value in zip(weights, x))
                    y[row_start + offset_row] = (
                        accumulator if accumulator > 0.0 else 0.0
                    )
            x = y

    elapsed = time.perf_counter() - start
    return x, elapsed, peak_tile_bytes


def peak_rss_mib() -> float | None:
    """Return peak RSS when the platform exposes resource.getrusage."""
    if resource is None:
        return None
    value = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    if platform.system() == "Darwin":  # macOS reports bytes
        return value / (1024 * 1024)
    return value / 1024  # Linux reports KiB


def main() -> None:
    parser = argparse.ArgumentParser(description="Alphex bounded streaming demo")
    parser.add_argument("--dim", type=int, default=256)
    parser.add_argument("--layers", type=int, default=8)
    parser.add_argument("--tile-rows", type=int, default=16)
    args = parser.parse_args()

    try:
        model_bytes = validate_parameters(args.dim, args.layers, args.tile_rows)
    except ValueError as exc:
        parser.error(str(exc))

    try:
        with tempfile.TemporaryDirectory(prefix="alphex-stream-") as temp_dir:
            model_path = os.path.join(temp_dir, "alphex_model.bin")
            created_bytes = create_dummy_model(model_path, args.dim, args.layers)
            output, elapsed, peak_tile_bytes = streaming_forward(
                model_path, args.dim, args.layers, args.tile_rows
            )
    except (OSError, ValueError, struct.error) as exc:
        parser.error(f"streaming demonstration failed: {exc}")

    print("=== Alphex Out-of-Core Streaming Demo ===")
    print("Status             : SYNTHETIC DEMONSTRATION")
    print(
        f"Model file size    : {created_bytes / (1024 * 1024):.2f} MiB "
        f"({args.layers} layers, {args.dim}x{args.dim} float32)"
    )
    print(f"Validated size     : {model_bytes} bytes")
    print(f"Streaming tile buf : {peak_tile_bytes / 1024:.2f} KiB")
    rss = peak_rss_mib()
    if rss is None:
        print("Process Peak RSS   : unavailable")
    else:
        print(f"Process Peak RSS   : {rss:.2f} MiB")
    print(f"Elapsed time       : {elapsed:.4f} s")
    print(f"Output[0..3]       : {[round(value, 6) for value in output[:4]]}")


if __name__ == "__main__":
    main()
