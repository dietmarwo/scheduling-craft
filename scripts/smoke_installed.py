"""Smoke-test an installed scheduling-craft outside the source tree.

Run it from a directory that does not contain the checkout, for example with
``python -I scripts/smoke_installed.py``. Set ``EXPECTED_VERSION`` to require a
specific package version. Exercises the README example, every native model's
capability entry, validation errors, cancellation and the two-worker path.
"""
from __future__ import annotations

import os
import threading
import runpy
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

# Run under -I, so importing a sibling script by module name is unreliable.
policy = runpy.run_path(str(here / "scripts" / "wheel_features.py"))
expected_searches = policy["selected"]()
from scheduling_craft import _native
actual_searches = tuple(_native.NATIVE_SEARCHES)
if actual_searches != expected_searches:
    raise SystemExit(f"installed searches {actual_searches} differ from {expected_searches}")
print(f"Verified native searches: {actual_searches}")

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

# Since 0.5.0: shuttle.prepare exists, and the optional flow modules import
# without loading HiGHS.
import sys
from scheduling_craft import shuttle
assert callable(shuttle.prepare)
had_highspy = "highspy" in sys.modules
import scheduling_craft.shuttle_flow  # noqa: F401
import scheduling_craft.shuttle_hybrid  # noqa: F401
assert had_highspy or "highspy" not in sys.modules, "importing shuttle_flow loaded highspy"

print(f"scheduling-craft {sc.__version__} from {installed.parent}: ok")
