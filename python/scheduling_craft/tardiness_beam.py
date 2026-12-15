"""Experimental native backward DP for compact single-machine tardiness."""
from dataclasses import dataclass
import json
from time import perf_counter
from typing import Literal

from . import Cancellation, Limits, Solution, _encode, _native
from .parallel import CompactTardiness


@dataclass(frozen=True)
class BeamStats:
    objective: int | None
    heuristic_objective: int | None
    optimal: bool
    expanded: int
    passes: int
    max_width: int
    time_guard: bool
    peak_bytes: int
    seconds_to_match_heuristic: float | None


@dataclass(frozen=True)
class BeamResult:
    solution: Solution | None
    stop_reason: str
    moves: int
    elapsed_seconds: float
    first_feasible_seconds: float | None
    improvements: int
    beam: BeamStats

    @property
    def status(self) -> str:
        return "feasible" if self.solution is not None else "no_incumbent"

    @property
    def objective(self) -> int | None:
        return self.beam.objective


def solve(
    problem: CompactTardiness,
    *,
    limits: Limits = Limits(),
    initial: Solution | None = None,
    cancel: Cancellation | None = None,
    bound: Literal["earliest", "zero"] = "earliest",
) -> BeamResult:
    """Search one compact machine with one worker and a shared work budget."""
    if not isinstance(problem, CompactTardiness):
        raise TypeError("supply a CompactTardiness problem")
    if limits.workers != 1:
        raise ValueError("tardiness beam requires one worker")
    start = perf_counter()
    request = _encode(problem, initial)
    token = cancel if cancel is not None else Cancellation()
    setup = perf_counter() - start
    item = json.loads(_native.run_tardiness_beam(
        request, bound, max(0.0, limits.seconds - setup), limits.seed, limits.max_moves, token,
    ))
    if item["first_feasible_seconds"] is not None:
        item["first_feasible_seconds"] += setup
    if item["beam"]["seconds_to_match_heuristic"] is not None:
        item["beam"]["seconds_to_match_heuristic"] += setup
    item["beam"] = BeamStats(**item["beam"])
    item["elapsed_seconds"] = perf_counter() - start
    return BeamResult(**item)
