"""Offline CP-SAT repair for a selected NurseScheduling block."""
from itertools import product
from random import Random
from time import perf_counter

import scheduling_craft as sc


def case(seed):
    rng = Random(seed)
    count, days = 8 + seed % 5, 9 + seed % 4

    def bounds(minimum, maximum):
        return dict(minimum=minimum, maximum=maximum)

    nurses = []
    demand = [
        [[dict(minimum=0, optimal=0) for _ in range(2)] for _ in range(2)]
        for _ in range(days)
    ]
    warm = []
    for i in range(count):
        skills = [i % 2] if i % 3 == 0 else [0, 1]
        cycle = [0, 1, None, 0, None]
        offset = rng.randrange(len(cycle))
        pattern = [cycle[(offset + k) % len(cycle)] for k in range(-3, days)]
        nurses.append(dict(
            skills=skills, history=pattern[:3], total_work=bounds(days // 2, days * 2 // 3),
            consecutive_work=bounds(2, 4), consecutive_rest=bounds(2, 3),
            max_worked_weekends=1,
            preferred_off=[[rng.randrange(days), rng.randrange(2)] for _ in range(4)],
        ))
        row = []
        for day, shift in enumerate(pattern[3:]):
            assignment = None
            if shift is not None:
                skill = rng.choice(skills)
                cell = demand[day][shift][skill]
                cell["optimal"] += 1
                cell["minimum"] += int(rng.random() < .73)
                assignment = dict(shift=shift, skill=skill)
            row.append(assignment)
        warm.append(row)
    problem = sc.roster.NurseScheduling(
        skill_count=2,
        shifts=[dict(consecutive=bounds(2, 3)), dict(consecutive=bounds(1, 2))],
        nurses=nurses, demand=demand, forbidden_successions=[[1, 0]],
        weights=dict(coverage=15, consecutive_work=10, consecutive_shift=5, consecutive_rest=5,
                     preference=4, incomplete_weekend=6, total_work=8, worked_weekends=10),
        first_weekday=seed % 7,
    )
    return problem, dict(assignments=warm)


def row_penalty(problem, nurse, row):
    shifts = [None if a is None else a["shift"] for a in row]
    history = list(nurse.get("history", ()))
    weight = problem.weights

    def sequence_cost(status, bounds):
        minimum, maximum = bounds["minimum"], bounds["maximum"]
        starts = [i for i, active in enumerate(status) if active and (i == 0 or not status[i - 1])]
        cost = 0
        for i in range(len(history), len(status)):
            if status[i]:
                cost += int(i >= maximum and all(status[i - maximum:i + 1]))
            else:
                cost += sum(start <= i < start + minimum for start in starts)
        return cost

    timeline = history + shifts
    cost = weight["consecutive_work"] * sequence_cost(
        [s is not None for s in timeline], nurse["consecutive_work"]
    )
    cost += weight["consecutive_rest"] * sequence_cost(
        [s is None for s in timeline], nurse["consecutive_rest"]
    )
    for i, shift in enumerate(problem.shifts):
        cost += weight["consecutive_shift"] * sequence_cost(
            [s == i for s in timeline], shift["consecutive"]
        )
    cost += weight["preference"] * sum(shifts[day] == s for day, s in nurse.get("preferred_off", ()))
    worked = sum(s is not None for s in shifts)
    bounds = nurse["total_work"]
    cost += weight["total_work"] * (max(0, bounds["minimum"] - worked) +
                                   max(0, worked - bounds["maximum"]))
    weekends = 0
    for sat in range(len(shifts) - 1):
        if (problem.first_weekday + sat) % 7 == 5:
            first, second = shifts[sat] is not None, shifts[sat + 1] is not None
            weekends += int(first or second)
            cost += weight["incomplete_weekend"] * int(first != second)
    return cost + weight["worked_weekends"] * max(0, weekends - nurse["max_worked_weekends"])


def row_patterns(problem, nurse, original, first, stop):
    history = list(nurse.get("history", ()))
    choices = [None] + [
        dict(shift=s, skill=k) for s in range(len(problem.shifts)) for k in nurse["skills"]
    ]
    forbidden = set(map(tuple, problem.forbidden_successions))
    for block in product(choices, repeat=stop - first):
        row = [*original[:first], *block, *original[stop:]]
        previous = history[-1] if history else None
        for assignment in row:
            current = assignment["shift"] if assignment is not None else None
            if (previous, current) in forbidden:
                break
            previous = current
        else:
            yield row, row_penalty(problem, nurse, row)


def repair(problem, initial, nurses, first, stop, end, *, seed=41):
    """Select one legal full-row pattern per nurse while freezing the complement."""
    from ortools.sat.python import cp_model

    initial_check = sc.check(problem, initial)
    if not initial_check.feasible:
        raise ValueError(initial_check.reason)
    if (not nurses or len(set(nurses)) != len(nurses)
            or any(not 0 <= i < len(problem.nurses) for i in nurses)
            or not 0 <= first < stop <= len(problem.demand)):
        raise ValueError("invalid nurse block")
    model = cp_model.CpModel()
    rows = initial["assignments"]
    selections = []
    costs = []
    coverage = {
        (d, s, k): [] for d in range(first, stop)
        for s in range(len(problem.shifts)) for k in range(problem.skill_count)
    }
    fixed_cost = sum(row_penalty(problem, problem.nurses[i], row)
                     for i, row in enumerate(rows) if i not in nurses)
    for i in nurses:
        options = []
        for pattern, cost in row_patterns(problem, problem.nurses[i], rows[i], first, stop):
            if perf_counter() >= end:
                return initial, dict(status="model_budget_exhausted")
            chosen = model.new_bool_var(f"n{i}_p{len(options)}")
            model.add_hint(chosen, int(pattern == rows[i]))
            options.append((chosen, pattern))
            costs.append(cost * chosen)
            for d, a in enumerate(pattern[first:stop], start=first):
                if a is not None:
                    coverage[d, a["shift"], a["skill"]].append(chosen)
        model.add_exactly_one([chosen for chosen, _ in options])
        selections.append(options)
    for d, shifts in enumerate(problem.demand):
        for s, skills in enumerate(shifts):
            for k, requirement in enumerate(skills):
                variable = coverage.get((d, s, k))
                fixed = sum(
                    a is not None and (a["shift"], a["skill"]) == (s, k)
                    for i, row in enumerate(rows) for a in [row[d]]
                    if variable is None or i not in nurses
                )
                if variable is None:
                    fixed_cost += problem.weights["coverage"] * max(0, requirement["optimal"] - fixed)
                    continue
                total = fixed + sum(variable)
                model.add(total >= requirement["minimum"])
                shortage = model.new_int_var(0, requirement["optimal"], f"short_{d}_{s}_{k}")
                model.add_max_equality(shortage, [0, requirement["optimal"] - total])
                costs.append(problem.weights["coverage"] * shortage)
    model.minimize(fixed_cost + sum(costs))
    remaining = end - perf_counter()
    if remaining <= 0:
        return initial, dict(status="model_budget_exhausted")
    solver = cp_model.CpSolver()
    solver.parameters.num_search_workers = 1
    solver.parameters.random_seed = seed
    solver.parameters.max_time_in_seconds = remaining
    status = solver.solve(model)
    info = dict(status=solver.status_name(status), patterns=sum(map(len, selections)))
    if status not in (cp_model.OPTIMAL, cp_model.FEASIBLE):
        return initial, info
    candidate_rows = rows.copy()
    for nurse, options in zip(nurses, selections):
        candidate_rows[nurse] = next(pattern for chosen, pattern in options if solver.value(chosen))
    candidate = dict(assignments=candidate_rows)
    checked = sc.check(problem, candidate)
    if not checked.feasible or checked.objective != solver.objective_value:
        raise AssertionError((checked, solver.objective_value))
    info["external_objective"] = solver.objective_value
    info["external_bound"] = solver.best_objective_bound
    return (candidate if checked.objective < initial_check.objective else initial), info
