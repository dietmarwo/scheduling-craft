"""Read the explicit Python build policy on all supported Python versions."""
from __future__ import annotations

import ast
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def selected() -> tuple[str, ...]:
    # The manifest uses a single-line string array, also readable on 3.10.
    text = (ROOT / "pyproject.toml").read_text(encoding="utf-8")
    table = text.split("[tool.maturin]\n", 1)[1].split("\n[", 1)[0]
    line, = (s for s in table.splitlines() if s.startswith("features = "))
    values = ast.literal_eval(line.split("=", 1)[1].strip())
    if not isinstance(values, list) or not all(isinstance(x, str) and x.endswith("-search") for x in values):
        raise ValueError("expected an explicit list of scheduling searches")
    if sorted(set(values)) != values:
        raise ValueError("keep the wheel feature list sorted and unique")
    return tuple(values)


if __name__ == "__main__":
    print(",".join(selected()))
