"""Optional full-pool comparison solvers for finite duty partitioning."""
from __future__ import annotations

from math import fsum, isfinite
from time import perf_counter


def _deadline(seconds: float) -> float:
    if not isfinite(seconds) or seconds < 0:
        raise ValueError("seconds must be finite and nonnegative")
    return perf_counter() + seconds


def _columns(problem: dict, deadline: float) -> tuple[list, list, list] | None:
    trip_count = problem["trip_count"]
    duties = problem["duties"]
    if type(trip_count) is not int or not 0 <= trip_count <= 1_000_000:
        raise ValueError("trip_count must be an integer from 0 to 1,000,000")
    if len(duties) > 1_000_000:
        raise ValueError("at most 1,000,000 duties are supported")
    starts, rows, costs = [0], [], []
    for index, duty in enumerate(duties):
        if index % 512 == 0 and perf_counter() >= deadline:
            return None
        trips, cost = duty["trips"], duty["cost"]
        if not trips or any(type(t) is not int or not 0 <= t < trip_count for t in trips):
            raise ValueError(f"duty {index} requires nonempty in-range trip indices")
        if len(set(trips)) != len(trips):
            raise ValueError(f"duty {index} repeats a trip")
        if type(cost) not in (int, float) or not isfinite(cost) or cost < 0:
            raise ValueError(f"duty {index} requires a finite nonnegative cost")
        if len(rows) + len(trips) > 8_000_000:
            raise ValueError("at most 8,000,000 trip memberships are supported")
        rows.extend(trips)
        starts.append(len(rows))
        costs.append(cost)
    return starts, rows, costs


def _objective(problem: dict, selected: list[int]) -> float:
    trip_count, duties = problem["trip_count"], problem["duties"]
    if type(trip_count) is not int or not 0 <= trip_count <= 1_000_000:
        raise ValueError("trip_count must be an integer from 0 to 1,000,000")
    counts = bytearray(trip_count)
    costs: list[float] = []
    for index in selected:
        if type(index) is not int or not 0 <= index < len(duties):
            raise ValueError("duty index is out of range")
        trips = duties[index]["trips"]
        cost = duties[index]["cost"]
        if type(cost) not in (int, float) or not isfinite(cost) or cost < 0:
            raise ValueError("selected duty has an invalid cost")
        if not trips:
            raise ValueError("selected duty is empty")
        for trip in trips:
            if type(trip) is not int or not 0 <= trip < trip_count or counts[trip]:
                raise ValueError("selected duties overlap or contain invalid trip indices")
            counts[trip] = 1
        costs.append(cost)
    if not all(counts):
        raise ValueError("the selection leaves trips uncovered")
    objective = fsum(costs)
    if not isfinite(objective):
        raise ValueError("selected cost exceeds the finite objective range")
    return objective


def _choose(problem: dict, candidate: list[int], initial: dict | None) -> dict | None:
    try:
        objective = _objective(problem, candidate)
    except (ValueError, OverflowError):
        return initial
    if initial is not None and _objective(problem, initial["selected_duties"]) <= objective:
        return initial
    return {"selected_duties": candidate}


def solve(
    problem: dict, seconds: float, *, initial: dict | None = None, seed: int = 41
) -> dict | None:
    """Run the optional HiGHS binary master on the full duty pool."""
    deadline = _deadline(seconds)
    if initial is not None:
        _objective(problem, initial["selected_duties"])
    columns = _columns(problem, deadline)
    if columns is None:
        return initial
    starts, rows, costs = columns
    trip_count = problem["trip_count"]
    if trip_count == 0:
        return {"selected_duties": []}
    if not costs or perf_counter() >= deadline:
        return initial

    import highspy as highs
    import numpy as np

    size = len(costs)
    model = highs.HighsLp()
    model.num_col_ = size
    model.num_row_ = trip_count
    model.col_cost_ = np.asarray(costs, dtype=np.float64)
    model.col_lower_ = np.zeros(size)
    model.col_upper_ = np.ones(size)
    model.row_lower_ = np.ones(trip_count)
    model.row_upper_ = np.ones(trip_count)
    model.integrality_ = [highs.HighsVarType.kInteger] * size
    model.a_matrix_.format_ = highs.MatrixFormat.kColwise
    model.a_matrix_.num_col_ = size
    model.a_matrix_.num_row_ = trip_count
    model.a_matrix_.start_ = np.asarray(starts, dtype=np.int32)
    model.a_matrix_.index_ = np.asarray(rows, dtype=np.int32)
    model.a_matrix_.value_ = np.ones(len(rows))

    runner = highs.Highs()
    runner.setOptionValue("output_flag", False)
    runner.setOptionValue("threads", 1)
    # Presolve can finish after the time limit on very wide duty pools.
    runner.setOptionValue("presolve", "off")
    runner.setOptionValue("random_seed", seed % (2**31))
    if runner.passModel(model) == highs.HighsStatus.kError:
        raise RuntimeError("HiGHS rejected the duty master")
    if initial is not None:
        selected = np.asarray(initial["selected_duties"], dtype=np.int32)
        vector = np.zeros(size)
        vector[selected] = 1.0
        start = highs.HighsSolution()
        start.col_value = vector
        if runner.setSolution(start) == highs.HighsStatus.kError:
            raise RuntimeError("HiGHS rejected the duty start")
    remaining = deadline - perf_counter()
    if remaining <= 0:
        return initial
    runner.setOptionValue("time_limit", remaining)
    if runner.run() == highs.HighsStatus.kError:
        return initial
    solution = runner.getSolution()
    if not solution.value_valid:
        return initial
    values = np.asarray(solution.col_value)
    if not np.all(np.minimum(np.abs(values), np.abs(values - 1.0)) <= 1e-6):
        return initial
    return _choose(problem, np.flatnonzero(values > 0.5).tolist(), initial)


def solve_lp_ip(
    problem: dict,
    seconds: float,
    *,
    initial: dict | None = None,
    seed: int = 41,
    policy: dict | str | None = None,
) -> dict | None:
    """Run the optional LP-IP-Craft exact-cover heuristic on the full duty pool."""
    deadline = _deadline(seconds)
    if initial is not None:
        _objective(problem, initial["selected_duties"])
    columns = _columns(problem, deadline)
    if columns is None:
        return initial
    starts, rows, costs = columns
    trip_count = problem["trip_count"]
    if trip_count == 0:
        return {"selected_duties": []}
    if not costs or perf_counter() >= deadline:
        return initial

    import lp_ip_craft as lp
    required = ("PartitionSnapshot", "PartitionLimits", "solve_partition")
    if policy is not None:
        required += ("compile_heuristic",)
    missing = [name for name in required if not hasattr(lp, name)]
    if missing:
        raise ImportError("lp-ip-craft lacks the required API: " + ", ".join(missing))

    snapshot = lp.PartitionSnapshot(
        "duty_partition", 0, range(trip_count), range(len(costs)), starts, rows, costs
    )
    heuristic = None if policy is None else lp.compile_heuristic(policy)
    remaining = deadline - perf_counter()
    if remaining <= 0:
        return initial
    result = lp.solve_partition(
        snapshot,
        start=None if initial is None else initial["selected_duties"],
        seed=seed,
        heuristic=heuristic,
        limits=lp.PartitionLimits(time_limit_seconds=remaining),
    )
    if result.selected_ids is None:
        return initial
    return _choose(problem, list(result.selected_ids), initial)
