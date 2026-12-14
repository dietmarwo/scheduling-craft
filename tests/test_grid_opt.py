"""Small investment oracles and invalid dispatch mutations."""

from copy import deepcopy
from dataclasses import replace

import pytest

pytest.importorskip("scipy")
pytest.importorskip("highspy")

from scheduling_craft import grid_opt as grid


def test_integer_expansion_and_exact_cost():
    problem = grid.GridInvestment(
        demand=[[3, 5]], period_hours=2, period_weights=[2],
        resources=[grid.Resource(0, grid.Capacity(2, 6, 2, 7, 2), [1, 1], 1)],
    )
    result = grid.solve(problem, seconds=3)
    assert result is not None
    assert result["solution"]["power_build"][0] == [2]
    assert result["objective"] == pytest.approx(48)
    assert grid.check(problem, result["solution"]) == pytest.approx(48)

    invalid = deepcopy(result["solution"])
    invalid["power_build"][0][0] = 1.25
    with pytest.raises(ValueError):
        grid.check(problem, invalid)


def test_storage_audit_checks_wraparound_and_headroom():
    problem = grid.ClusterInvestment(
        demand=[[1, 2, 1]], period_hours=3, period_weights=[3],
        resources=[
            grid.Resource(0, grid.Capacity(3, 0, 1, 0, can_retire=False), [1] * 3, 1),
            grid.Resource(
                0, grid.Capacity(1, 0, 1, 0, can_retire=False), [1] * 3, 0,
                storage=grid.Storage(grid.Capacity(2, 0, 1, 0, can_retire=False), 2, 2, 1, 1, 0),
            ),
        ],
    )
    result = grid.solve(problem, seconds=3)
    assert result is not None
    invalid = deepcopy(result["solution"])
    invalid["charge"][1][2] += 0.5
    with pytest.raises(ValueError):
        grid.check(problem, invalid)
    with pytest.raises(ValueError):
        grid.validate(replace(problem, period_hours=2))
