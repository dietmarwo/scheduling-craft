"""Smoke-test an installed scheduling-craft outside the source tree.

Run it from a directory that does not contain the checkout, for example with
``python -I scripts/smoke_installed.py``. Set ``EXPECTED_VERSION`` to require a
specific package version. Exercises the README example, every native model's
capability entry, validation errors, cancellation and the two-worker path.
"""
from __future__ import annotations

import os
import threading
from importlib.metadata import version as dist_version
from pathlib import Path

import scheduling_craft as sc

installed = Path(sc.__file__).resolve()
here = Path(__file__).resolve().parents[1]
if here in installed.parents:
    raise SystemExit(f"imported the source tree ({installed}), not the installed package")

expected = os.environ.get("EXPECTED_VERSION")
assert sc.__version__ == dist_version("scheduling-craft"), (sc.__version__, dist_version("scheduling-craft"))
if expected:
    assert sc.__version__ == expected, (sc.__version__, expected)

assert len(sc.capabilities()) == 42, sc.capabilities()

# README example.
p = sc.parallel.LoadBalance([8, 7, 6, 5, 4], machines=2)
start = sc.construct(p, method="lpt")
assert start.solution is not None
result = sc.solve(p, initial=start.solution, method="subset_sum",
                  limits=sc.Limits(seconds=1, max_moves=20000, seed=41))
assert result.status == "feasible" and result.solution is not None
audit = sc.check(p, result.solution)
assert audit.feasible and audit.objective == 0, audit

# Two workers and an improvement from a checked start.
two = sc.solve(p, limits=sc.Limits(seconds=1, max_moves=20000, workers=2))
assert two.solution is not None and two.stats.workers == 2
again = sc.improve(p, start.solution, limits=sc.Limits(seconds=1, max_moves=2000))
assert sc.check(p, again.solution).objective <= sc.check(p, start.solution).objective

# Malformed models raise instead of crashing the interpreter.
try:
    sc.validate(sc.parallel.LoadBalance([1, 2], machines=0))
except ValueError:
    pass
else:
    raise AssertionError("machines=0 was accepted")

# A cancelled token stops a search started from another thread.
token = sc.Cancellation()
big = sc.parallel.LoadBalance(list(range(1, 4001)), machines=7)
box = {}
worker = threading.Thread(target=lambda: box.setdefault(
    "r", sc.solve(big, limits=sc.Limits(seconds=30, max_moves=10**12), cancel=token)))
worker.start()
token.cancel()
worker.join(timeout=20)
assert not worker.is_alive(), "cancellation did not stop the search"

print(f"scheduling-craft {sc.__version__} from {installed.parent}: ok")
