import argparse
import os
import random


def create_binary_files(size: int, out1: str, out2: str, max_change_ratio: float = 0.01) -> None:
    if size < 0:
        raise ValueError("Size must be a non-negative integer.")

    # 1. Generate random bytes and write the original file
    data = bytearray(os.urandom(size))
    with open(out1, "wb") as f:
        f.write(data)

    # 2. Pick a small random number of bytes to modify
    num_changes = 0
    if size > 0:
        max_changes = max(1, int(size * max_change_ratio))
        num_changes = random.randint(1, min(size, max_changes))

        # Select unique byte positions and guarantee each byte changes value
        indices = random.sample(range(size), num_changes)
        for idx in indices:
            data[idx] = (data[idx] + random.randint(1, 255)) % 256

    # 3. Write the modified copy
    with open(out2, "wb") as f:
        f.write(data)

    print(f"Created '{out1}' ({size} bytes)")
    print(f"Created '{out2}' ({size} bytes, {num_changes} byte(s) changed)")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Generate a random binary file and a slightly modified copy.")
    parser.add_argument("size", type=int, help="Output file size in bytes")
    parser.add_argument("--out1", default="original.bin", help="Path for the original file (default: original.bin)")
    parser.add_argument("--out2", default="modified.bin", help="Path for the modified copy (default: modified.bin)")
    parser.add_argument(
        "--max-ratio",
        type=float,
        default=0.01,
        help="Max fraction of bytes to change, e.g., 0.01 for 1%% (default: 0.01)",
    )

    args = parser.parse_args()
    create_binary_files(args.size, args.out1, args.out2, args.max_ratio)