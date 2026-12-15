"""Offline fixed-station, maximum-idle line balancing control."""
from itertools import product
from random import Random
from time import perf_counter

import scheduling_craft as sc


def case(seed, *, tiny=False):
    rng = Random(seed)
    stations = 3 if tiny else 3 + seed % 2
    count = 5 + seed % 3 if tiny else 12 + seed % 5
    loads = [0] * stations
    witness = sorted(i % stations for i in range(count))
    times = []
    windows = []
    for i, station in enumerate(witness):
        time = rng.randrange(1, 7)
        times.append(time)
        loads[station] += time
        windows.append([max(0, station - rng.randrange(3)),
                        min(stations - 1, station + rng.randrange(3))])
    arcs = [[i, j] for j in range(count) for i in range(j) if rng.random() < .1]
    return sc.project.LineBalance(times, stations, max(loads) + 2, arcs, windows)


def didp(problem, end):
    import didppy as dp

    model = dp.Model()
    count = len(problem.processing_times)
    if count == 0:
        return dict(assignment=[]), dict(status="optimal", external_objective=problem.cycle_time)
    object_type = model.add_object_type(number=count)
    unassigned = model.add_set_var(object_type=object_type, target=range(count))
    station = model.add_int_var(target=0)
    load = model.add_int_var(target=0)
    capacity = problem.cycle_time
    windows = problem.station_windows
    if windows is None:
        windows = [(0, problem.stations - 1)] * count
    predecessors = [[] for _ in range(count)]
    for i, j in problem.precedence:
        predecessors[j].append(i)
    for i, time in enumerate(problem.processing_times):
        earliest, latest = windows[i]
        model.add_transition(dp.Transition(
            name=str(i),
            cost=dp.max(0, dp.IntExpr.state_cost()),
            preconditions=[unassigned.contains(i), station >= earliest, station <= latest,
                           load + time <= capacity, *[~unassigned.contains(j) for j in predecessors[i]]],
            effects=[(unassigned, unassigned.remove(i)), (load, load + time)],
        ))
    model.add_transition(dp.Transition(
        name="close",
        cost=dp.max(capacity - load, dp.IntExpr.state_cost()),
        preconditions=[station < problem.stations],
        effects=[(station, station + 1), (load, 0)],
    ))
    model.add_base_case([unassigned.is_empty(), station == problem.stations])
    model.add_dual_bound(0)
    remaining = end - perf_counter()
    if remaining <= 0:
        return None, dict(status="model_budget_exhausted")
    result = dp.CABS(model, f_operator=dp.FOperator.Max,
                     threads=1, quiet=True, time_limit=remaining).search()
    status = ("optimal" if result.is_optimal else "infeasible" if result.is_infeasible
              else "timeout" if result.time_out else "unfinished")
    info = dict(status=status, expanded=result.expanded, generated=result.generated)
    if result.cost is None:
        return None, info
    assignment = [-1] * count
    index = 0
    for transition in result.transitions:
        if transition.name == "close":
            index += 1
        else:
            assignment[int(transition.name)] = index
    return dict(assignment=assignment), dict(
        **info, external_objective=result.cost, external_bound=result.best_bound
    )


def exhaustive(problem):
    windows = problem.station_windows
    if windows is None:
        windows = [(0, problem.stations - 1)] * len(problem.processing_times)
    best = None
    for assignment in product(*(range(first, last + 1) for first, last in windows)):
        if any(assignment[i] > assignment[j] for i, j in problem.precedence):
            continue
        loads = [0] * problem.stations
        for station, time in zip(assignment, problem.processing_times):
            loads[station] += time
        if max(loads) > problem.cycle_time:
            continue
        score = problem.cycle_time - min(loads)
        if best is None or score < best[0]:
            best = score, dict(assignment=list(assignment))
    return best
