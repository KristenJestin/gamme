"""Makes ci.yml the one job of the red proofs. Throwaway: never merged."""

import pathlib

path = pathlib.Path(".github/workflows/ci.yml")
text = path.read_text()
head = text[: text.index("  commit-messages:\n")]
start = text.index("  verify:\n")
job = text[start : text.index("      - run: cargo fmt --check\n")]
job = job.replace(
    "  verify:\n",
    "  verify:\n    strategy:\n      fail-fast: false\n      matrix:\n        shard: [0, 1, 2, 3]\n",
    1,
)
job = job.replace("          prefix-key: v1-rust\n", "          prefix-key: v1-rust\n          save-if: false\n", 1)
job += "      - run: bash tools/red.sh ${{ matrix.shard }}\n"
path.write_text(head + job)
