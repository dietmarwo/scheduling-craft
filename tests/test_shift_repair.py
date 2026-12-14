"""Cross-check the optional repair against exhaustive assignments on small windows."""

from itertools import product

import pytest
import scheduling_craft as sc

pytest.importorskip("scipy.optimize")

from benchmarks.shift_repair import repair


@pytest.mark.parametrize("start,stop", [(3, 6), (5, 8), (6, 9)])
def test_window_optimum_matches_native_exhaustive_check(start, stop):
    contract = {
        "max_shifts": [5, 4], "min_minutes": 30, "max_minutes": 60,
        "min_work_run": 2, "max_work_run": 4, "min_rest_run": 2,
        "max_weekends": 1, "unavailable": [8],
    }
    problem = sc.roster.ShiftRoster(
        shift_minutes=[10, 15],
        nurses=[contract, contract],
        coverage=[
            [{"preferred": 1, "under": 5, "over": 3},
             {"preferred": 1, "under": 6, "over": 7}]
            for _ in range(14)
        ],
        forbidden_successions=[[1, 0]],
        requests=[
            {"nurse": 0, "day": 5, "shift": 1, "want": True, "penalty": 25},
            {"nurse": 0, "day": 6, "shift": 0, "want": False, "penalty": 8},
        ],
    )
    incumbent = {"assignments": [
        [None, 0, 0, None, None, 0, 0, None, None, None, None, None, None, None],
        [None, None, None, None, 1, 1, None, None, None, None, None, None, None, None],
    ]}
    initial = sc.check(problem, incumbent)
    assert initial.feasible
    objectives = []
    for window in product([None, 0, 1], repeat=stop - start):
        proposal = {"assignments": [
            incumbent["assignments"][0][:start] + list(window) + incumbent["assignments"][0][stop:],
            incumbent["assignments"][1],
        ]}
        audit = sc.check(problem, proposal)
        if audit.feasible:
            objectives.append(audit.objective)
    result = repair(problem, incumbent, [0], start, stop, seconds=4)
    assert result.solver_status == 0
    assert result.original_objective == initial.objective
    assert result.objective == min(objectives)
    assert result.improved == (start != 3)
    assert sc.check(problem, result.solution).feasible
    assert result.solution["assignments"][0][:start] == incumbent["assignments"][0][:start]
    assert result.solution["assignments"][0][stop:] == incumbent["assignments"][0][stop:]
    assert result.solution["assignments"][1] == incumbent["assignments"][1]
