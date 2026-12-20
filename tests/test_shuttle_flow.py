"""Tests of the opt-in shuttle flow and its model reductions."""

import importlib

import pytest

from scheduling_craft import shuttle, shuttle_flow


def optional(name):
    """Skip, not error, when a backend is missing or cannot load in this process.

    Some highspy and OR-Tools wheels ship incompatible HiGHS libraries, so the
    second one imported raises ImportError (not ModuleNotFoundError), which
    pytest.importorskip no longer turns into a skip.
    """
    try:
        return importlib.import_module(name)
    except ImportError as error:
        pytest.skip(f"{name} cannot be imported in this process: {str(error)[:160]}")


@pytest.fixture(autouse=True)
def highs():
    return optional("highspy")


@pytest.fixture
def sample():
    return {
        "fleet_size": 1,
        "capacity": 3,
        "wait_weight": 2,
        "ride_weight": 1,
        "last_departure": 15,
        "arrivals": [{"time": 0, "counts": [1, 0]}, {"time": 2, "counts": [0, 2]}],
        "routes": [
            {"stops": [0], "ride_times": [2], "duration": 6},
            {"stops": [1], "ride_times": [3], "duration": 8},
            {"stops": [0, 1], "ride_times": [2, 4], "duration": 9},
            {"stops": [1, 0], "ride_times": [3, 5], "duration": 9},
        ],
    }


@pytest.mark.parametrize("reduction", ["safe", "none"])
def test_public_sample(sample, reduction):
    optional("lp_ip_craft")
    model = shuttle_flow.build(sample, seconds=5, reduction=reduction)
    result = shuttle_flow.solve(model, seconds=5)
    assert result.status == "optimal"
    assert 14 == shuttle.evaluate(sample, result.solution)
    assert 0 <= result.first_feasible_seconds <= result.last_improvement_seconds <= result.elapsed
    bound = shuttle_flow.relax(model, seconds=5)
    assert bound.status == "optimal"
    assert bound.certificate == "finite"
    assert bound.lower_bound == 8
    assert bound.values.shape == (model.columns,)
    assert len(model.departure_values(bound.values)) == len(model.departures)


def test_start_mapping_and_simultaneous_nonempty_trips():
    instance = {
        "fleet_size": 2,
        "capacity": 3,
        "wait_weight": 1,
        "ride_weight": 1,
        "last_departure": 4,
        "arrivals": [{"time": 1, "counts": [4]}],
        "routes": [
            {"stops": [0], "ride_times": [3], "duration": 5},
            {"stops": [0], "ride_times": [1], "duration": 3},
        ],
    }
    later = {
        "objective_value": 24,
        "trips": [
            {"vehicle": 0, "departure": 4, "route": 0, "board": [3]},
            {"vehicle": 1, "departure": 4, "route": 0, "board": [1]},
        ],
    }
    model = shuttle_flow.build(instance, seconds=5)
    assert model.departures == ((1, 1), (4, 1))
    observed = []
    result = shuttle_flow.solve(model, seconds=5, initial=later,
                                on_improvement=observed.append)
    assert result.start_used
    assert 4 == shuttle.evaluate(instance, result.solution)
    assert {(t["vehicle"], t["departure"], t["route"]) for t in result.solution["trips"]} == {
        (0, 1, 1), (1, 1, 1)}
    assert sorted(t["board"][0] for t in result.solution["trips"]) == [1, 3]
    assert [shuttle.evaluate(instance, plan) for plan in observed] == [4]


def test_coarse_and_restricted_bounds(sample):
    optional("lp_ip_craft")
    coarse = shuttle_flow.build(sample, seconds=5, time_step=8)
    result = shuttle_flow.relax(coarse, seconds=5, method="dual")
    assert result.lower_bound == 8
    assert result.raw_objective == pytest.approx(8.0)
    assert result.certificate == "finite"
    with pytest.raises(ValueError, match="coarse"):
        shuttle_flow.solve(coarse)

    restricted = shuttle_flow.build(sample, seconds=5, departures=[(2, 3)])
    result = shuttle_flow.relax(restricted, seconds=5)
    assert result.lower_bound is None
    assert result.certificate is None
    rounded = shuttle_flow.round_result(restricted, result.values, seconds=5)
    assert 15 == shuttle.evaluate(sample, rounded.solution)


def test_duration_projection(sample):
    optional("lp_ip_craft")
    model = shuttle_flow.build(sample, seconds=5, group_routes=True)
    exact = shuttle_flow.build(sample, seconds=5)
    assert model.columns < exact.columns
    result = shuttle_flow.relax(model, seconds=5)
    assert result.certificate == "finite"
    assert result.lower_bound == 8
    with pytest.raises(ValueError, match="grouped"):
        shuttle_flow.solve(model)


def test_infeasibility_and_zero_time(sample):
    sample["fleet_size"] = 0
    assert shuttle_flow.build(sample, seconds=0) is None
    model = shuttle_flow.build(sample, seconds=5)
    assert shuttle_flow.solve(model, seconds=5).status == "infeasible"
    assert shuttle_flow.relax(model, seconds=5).status == "infeasible"


def test_certificate_repairs_wrong_sign_on_one_sided_rows(sample, monkeypatch):
    lp = optional("lp_ip_craft")
    import numpy as np

    model = shuttle_flow.build(sample, seconds=5)
    original = lp.safe_dual_bound
    observed = []

    def inspect(model, duals):
        observed.append(True)
        assert np.all(duals[np.isneginf(model.row_lower)] <= 0)
        assert np.all(duals[np.isposinf(model.row_upper)] >= 0)
        return original(model, duals)

    monkeypatch.setattr(lp, "safe_dual_bound", inspect)
    answer = shuttle_flow.relax(model, seconds=5, method="dual")
    assert observed and answer.certificate == "finite"
    assert answer.lower_bound <= 14


# Tiny cases whose optima come from an independent exhaustive search over all
# integer departure minutes. They cover a binding capacity, the last departure,
# route dominance with a reordered stop list and the trip-count pruning.
EXHAUSTIVE = [
    (17, dict(fleet_size=2, capacity=1, last_departure=6, wait_weight=1, ride_weight=2,
              arrivals=[dict(time=1, counts=[1, 2])],
              routes=[dict(stops=[1, 0], ride_times=[1, 4], duration=5)])),
    (3, dict(fleet_size=2, capacity=1, last_departure=4, wait_weight=0, ride_weight=1,
             arrivals=[dict(time=3, counts=[1, 3])],
             routes=[dict(stops=[0, 1], ride_times=[6, 6], duration=6),
                     dict(stops=[0, 1], ride_times=[0, 1], duration=1),
                     dict(stops=[1, 0], ride_times=[5, 0], duration=5)])),
    (12006, dict(fleet_size=1, capacity=3, last_departure=8, wait_weight=1, ride_weight=1000,
                 arrivals=[dict(time=4, counts=[3, 3])],
                 routes=[dict(stops=[0], ride_times=[3], duration=5),
                         dict(stops=[1], ride_times=[1], duration=2),
                         dict(stops=[0, 1], ride_times=[4, 1], duration=5)])),
    (18, dict(fleet_size=1, capacity=4, last_departure=2, wait_weight=0, ride_weight=2,
              arrivals=[dict(time=1, counts=[3])],
              routes=[dict(stops=[0], ride_times=[3], duration=3)])),
]


@pytest.mark.parametrize("optimum,instance", EXHAUSTIVE)
def test_exhaustive_optima_and_bounds(optimum, instance):
    for reduction in ("safe", "none"):
        result = shuttle_flow.solve(shuttle_flow.build(instance, 5, reduction=reduction), 5)
        assert result.status == "optimal"
        assert shuttle.evaluate(instance, result.solution) == optimum
    for time_step in (1, 2, 3):
        for group_routes in (False, True):
            model = shuttle_flow.build(instance, 5, time_step=time_step, group_routes=group_routes)
            assert shuttle_flow.relax(model, 5).lower_bound <= optimum
