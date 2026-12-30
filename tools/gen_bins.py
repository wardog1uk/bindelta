import argparse
import os
import random


def create_binary_files(
    size: int,
    out1: str,
    out2: str,
    max_change_ratio: float = 0.01,
    inserts: int = 0,
    deletes: int = 0,
) -> None:
    if size < 0:
        raise ValueError("Size must be a non-negative integer.")
    if inserts < 0 or deletes < 0:
        raise ValueError("Inserts and deletes must be non-negative integers.")

    # 1. Generate random bytes and write the original file
    data = bytearray(os.urandom(size))
    with open(out1, "wb") as f:
        f.write(data)

    # 2. Pick a small random number of bytes to modify
    num_changes = 0
    if size > 0 and max_change_ratio > 0:
        max_changes = max(1, int(size * max_change_ratio))
        num_changes = random.randint(1, min(size, max_changes))

        # Select unique byte positions and guarantee each byte changes value
        indices = random.sample(range(size), num_changes)
        for idx in indices:
            data[idx] = (data[idx] + random.randint(1, 255)) % 256

    # 3. Apply optional random block insertions and deletions to test byte alignment
    inserted_bytes = 0
    deleted_bytes = 0
    for _ in range(inserts):
        pos = random.randint(0, len(data))
        chunk_len = random.randint(1, 24)
        data[pos:pos] = os.urandom(chunk_len)
        inserted_bytes += chunk_len

    for _ in range(deletes):
        if not data:
            break
        chunk_len = min(len(data), random.randint(1, 24))
        pos = random.randint(0, len(data) - chunk_len)
        del data[pos : pos + chunk_len]
        deleted_bytes += chunk_len

    # 4. Write the modified copy
    with open(out2, "wb") as f:
        f.write(data)

    print(f"Created '{out1}' ({size} bytes)")
    print(
        f"Created '{out2}' ({len(data)} bytes, {num_changes} byte(s) changed, "
        f"+{inserted_bytes}B inserted across {inserts} block(s), "
        f"-{deleted_bytes}B deleted across {deletes} block(s))"
    )

# python3 tools/gen_bins.py 65536 --inserts 3 --deletes 2 --out1 tmp/original.bin --out2 tmp/modified.bin

if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Generate a random binary file and a slightly modified copy."
    )
    parser.add_argument("size", type=int, help="Output file size in bytes")
    parser.add_argument(
        "--out1",
        default="original.bin",
        help="Path for the original file (default: original.bin)",
    )
    parser.add_argument(
        "--out2",
        default="modified.bin",
        help="Path for the modified copy (default: modified.bin)",
    )
    parser.add_argument(
        "--max-ratio",
        type=float,
        default=0.01,
        help="Max fraction of bytes to change, e.g., 0.01 for 1%% (default: 0.01)",
    )
    parser.add_argument(
        "--inserts",
        type=int,
        default=0,
        help="Number of random byte-block insertions to inject (default: 0)",
    )
    parser.add_argument(
        "--deletes",
        type=int,
        default=0,
        help="Number of random byte-block deletions to apply (default: 0)",
    )

    args = parser.parse_args()
    create_binary_files(
        args.size,
        args.out1,
        args.out2,
        args.max_ratio,
        args.inserts,
        args.deletes,
    )