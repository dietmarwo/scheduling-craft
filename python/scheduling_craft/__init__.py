"""Public scheduling API. All default model validation and search runs in Rust."""
from __future__ import annotations

from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, fields
import json
from math import isfinite
from time import perf_counter
from typing import Any

from . import _native, energy, parallel, project, roster, shop, transit, scenario, terminal
from . import shuttle as shuttle
from ._native import Cancellation as Cancellation

__version__ = "0.4.0"
_NATIVE_VERSION = "0.4.0"
if _native.__version__ != _NATIVE_VERSION:
    raise ImportError(f"Stale scheduling-craft extension {_native.__version__}. "
                      "Reinstall the matching wheel.")
Problem = (parallel.LoadBalance | parallel.WeightedTardiness | shop.JobShop |
           project.MultimodeRCPSP | roster.DutyPartition | roster.NurseScheduling |
           energy.UnitCommitment | parallel.WeightedCompletion |
           parallel.LateJobs | parallel.Batch | parallel.CompactTardiness |
           shop.FlowShop | shop.NoWait | shop.Flexible |
           project.PeakCost |
           project.CalendarProject |
           project.LagPacking |
           project.LineBalance |
           project.ULine |
           project.OrderWindows |
           project.LotSizing |
           roster.CrewRecovery |
           roster.CrewRoster |
           roster.PersonalRoster |
           roster.ShiftRoster |
           transit.DepotRoutes |
           transit.RailTimetable |
           transit.BusTimetable |
           transit.VehicleCrew |
           scenario.ScenarioAssignment |
           scenario.Surgery |
           scenario.SurgeryRecourse |
           scenario.RobustAppointments |
           terminal.Baggage |
           terminal.CraneProfile |
           terminal.CyclicBerth |
           terminal.QuayCalls |
           terminal.Gantry |
           terminal.LockQuay |
           terminal.AirTraffic |
           energy.CommonCommitment |
           energy.TreeProfit)
Solution = dict[str, Any]


@dataclass(frozen=True)
class Limits:
    """One cooperative deadline. Pass max_moves=None for a time-only budget."""
    seconds: float = 1.0
    max_moves: int | None = 1_000_000
    seed: int = 41
    workers: int = 1

    def __post_init__(self) -> None:
        if type(self.seconds) not in (int, float) or not isfinite(self.seconds) or self.seconds < 0:
            raise ValueError("seconds must be finite and nonnegative")
        if self.max_moves is not None and (
            type(self.max_moves) is not int or not 0 <= self.max_moves < 2**64
        ):
            raise ValueError("max_moves must be None or a nonnegative 64-bit integer")
        if type(self.seed) is not int or not 0 <= self.seed < 2**64:
            raise ValueError("seed must be a nonnegative 64-bit integer")
        if type(self.workers) is not int or self.workers not in (1, 2):
            raise ValueError("choose one or two workers")


@dataclass(frozen=True)
class Stats:
    moves: int
    elapsed_seconds: float
    first_feasible_seconds: float | None
    improvements: int
    seed: int
    workers: int = 1
    trace_hash: str = ""
    trace_count: int = 0
    trace_preview: tuple[tuple[int, ...], ...] = ()


@dataclass(frozen=True)
class Result:
    status: str
    objective: float | None
    solution: Solution | None
    stop_reason: str
    stats: Stats


@dataclass(frozen=True)
class Audit:
    feasible: bool
    objective: float | None
    reason: str | None = None


def native_searches() -> tuple[str, ...]:
    """Optional searches compiled into this extension. Eligibility depends on the input and limits."""
    return tuple(_native.NATIVE_SEARCHES)


def capabilities() -> tuple[str, ...]:
    return tuple(_native.MODELS)


def _encode(problem: Problem, solution: Solution | None) -> str:
    if not isinstance(problem, Problem):
        raise TypeError("supply a scheduling_craft problem")
    data = {f.name: getattr(problem, f.name) for f in fields(problem)}
    return json.dumps({"problem": data, "solution": solution}, separators=(",", ":"), allow_nan=False)


def validate(problem: Problem) -> None:
    """Raise ValueError on invalid model content."""
    _native.run(problem.model, "validate", _encode(problem, None), 0., 0, 0, Cancellation())


def check(problem: Problem, solution: Solution) -> Audit:
    """Recompute feasibility and objective. Malformed models or wire types raise ValueError."""
    return Audit(**json.loads(_native.run(
        problem.model, "check", _encode(problem, solution), 0., 0, 0, Cancellation()
    )))


def _search(problem: Problem, action: str, initial: Solution | None, limits: Limits,
            cancel: Cancellation | None) -> Result:
    start = perf_counter()
    request = _encode(problem, initial)
    token = cancel if cancel is not None else Cancellation()
    search_seconds = limits.seconds
    if limits.max_moves is None:
        # Leave time for the mandatory result audit and Python result handling.
        # Keep most of a short allowance available for construction.
        search_seconds -= min(0.030, 0.1 * search_seconds)

    def worker(index: int) -> dict:
        seed = (limits.seed + index * 0x9E3779B97F4A7C15) % 2**64
        setup = perf_counter() - start
        item = json.loads(_native.run(problem.model, action, request, max(0., search_seconds - setup),
                                      seed, limits.max_moves, token))
        t = item["stats"]["first_feasible_seconds"]
        if t is not None:
            item["stats"]["first_feasible_seconds"] = t + setup
        return item

    if limits.workers == 1:
        best = worker(0)
        extra_moves, extra_first = 0, None
    elif (problem.model == "peak_cost" and action != "construct") or not hasattr(_native, "run_pair"):
        # Two independent searches are faster for peak cost than sharing the
        # same decoded problem. A development build of the extension without
        # the pair call also takes this path. Keep the stable worker order.
        with ThreadPoolExecutor(max_workers=2) as pool:
            items = list(pool.map(worker, (0, 1)))

        def key(item: dict) -> tuple:
            sol = item["solution"]
            direction = -1 if problem.model == "tree_profit" else 1
            return (direction * item["objective"] if sol is not None else float("inf"),
                    sol.get("makespan", 0) if sol else 0)

        best, other = sorted(items, key=key)
        extra_moves = other["stats"]["moves"]
        extra_first = other["stats"]["first_feasible_seconds"]
    else:
        encoded, extra_moves, extra_first = _native.run_pair(
            problem.model, action, request, search_seconds, perf_counter() - start,
            limits.seed, limits.max_moves, token)
        best = json.loads(encoded)

    first = (best["stats"]["first_feasible_seconds"], extra_first)
    stats = Stats(moves=best["stats"]["moves"] + extra_moves,
                  elapsed_seconds=perf_counter() - start,
                  first_feasible_seconds=min((x for x in first if x is not None), default=None),
                  improvements=best["stats"]["improvements"], seed=best["stats"]["seed"],
                  workers=limits.workers, trace_hash=best["stats"]["trace_hash"],
                  trace_count=best["stats"]["trace_count"],
                  trace_preview=tuple(map(tuple, best["stats"]["trace_preview"])))
    return Result(best["status"], best["objective"], best["solution"], best["stop_reason"], stats)


def solve(problem: Problem, *, limits: Limits = Limits(), initial: Solution | None = None,
          cancel: Cancellation | None = None, method: str = "auto") -> Result:
    """Run the model's native policy and retain a checked starting solution."""
    if method != "auto" and not (method == "subset_sum" and isinstance(problem, parallel.LoadBalance)):
        raise ValueError("unsupported method for this model")
    return _search(problem, "solve", initial, limits, cancel)


def construct(problem: Problem, *, limits: Limits = Limits(), cancel: Cancellation | None = None,
              method: str = "auto") -> Result:
    """Stop after construction, before optional improvement."""
    if method != "auto" and not (method == "lpt" and isinstance(problem, parallel.LoadBalance)):
        raise ValueError("unsupported construction method")
    return _search(problem, "construct", None, limits, cancel)


def improve(problem: Problem, initial: Solution, *, limits: Limits = Limits(),
            cancel: Cancellation | None = None) -> Result:
    """Improve an independently checked start without accepting a worse result."""
    return _search(problem, "improve", initial, limits, cancel)
