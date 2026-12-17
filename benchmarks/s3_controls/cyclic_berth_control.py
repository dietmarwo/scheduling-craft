"""Independent sparse continuous-cost cyclic berth reference."""
from collections import defaultdict
from time import perf_counter

def solve(problem, seconds, fixed=None, families=(), free=None):
    start = perf_counter()
    import warnings

    import numpy as np
    from scipy.optimize import Bounds, LinearConstraint, milp
    from scipy.sparse import coo_matrix
    p = problem
    horizon = len(p.crane_capacity)
    costs, labels, row_ids, col_ids, entries, lower, upper = ([] for _ in range(7))
    occupied, cranes, blocks = (defaultdict(list) for _ in range(3))

    def variable(label, cost=0):
        labels.append(label)
        costs.append(cost)
        return len(costs) - 1

    def constraint(terms, lo=-np.inf, hi=0):
        for column, value in terms:
            row_ids.append(len(lower))
            col_ids.append(column)
            entries.append(value)
        lower.append(lo)
        upper.append(hi)

    for i, vessel in enumerate(p.vessels):
        quantity = vessel["yard_blocks"]
        locked = free is not None and i not in free
        activation = []
        for b, distance in enumerate(p.unloading_distances):
            if (locked or "berth" in families) and b != fixed["placements"][i]["berth"]:
                continue
            selected = variable(("berth", i, b), p.transport_weight * distance * vessel["unloading"])
            activation.append((selected, 1))
            choices = [(selected, -1)]
            for k, profile in enumerate(vessel["profiles"]):
                if (locked or "profile" in families) and k != fixed["placements"][i]["profile"]:
                    continue
                lo, hi = vessel["feasible_window"]
                for t in range(lo, min(horizon, hi - len(profile) + 1)):
                    if (locked or "start" in families) and t != fixed["placements"][i]["start"]:
                        continue
                    end = t + len(profile)
                    timing = max(0, vessel["expected_window"][0] - t) + max(0, end - vessel["expected_window"][1])
                    x = variable(("place", i, b, t, k), timing * vessel["time_weight"])
                    choices.append((x, 1))
                    for offset, crane in enumerate(profile):
                        slot = (t + offset) % horizon
                        occupied[b, slot].append((x, 1))
                        if crane:
                            cranes[slot].append((x, crane))
            constraint(choices, 0)
            if quantity:
                reservations = [(selected, -quantity)]
                for j, distances in enumerate(p.loading_distances):
                    if "yard" in families and j not in fixed["yard"][i]:
                        continue
                    y = variable(("yard", i, j), p.transport_weight * distances[b] * vessel["loading"] / quantity)
                    reservations.append((y, 1))
                    blocks[j].append((y, 1))
                    constraint([(y, 1), (selected, -1)])
                constraint(reservations, 0)
        constraint(activation, 1, 1)
    for row in (*occupied.values(), *blocks.values()):
        constraint(row, hi=1)
    for t, cap in enumerate(p.crane_capacity):
        constraint(cranes[t], hi=cap)
    matrix = coo_matrix((entries, (row_ids, col_ids)), shape=(len(lower), len(costs))).tocsc()
    translated = perf_counter()
    with warnings.catch_warnings():
        warnings.filterwarnings("ignore", message="Unrecognized options detected")
        result = milp(costs, integrality=np.ones(len(costs)), bounds=Bounds(0, 1),
                      constraints=LinearConstraint(matrix, lower, upper),
                      options={"time_limit": max(0., seconds - (translated-start)), "mip_rel_gap": 0.,
                               "mip_feasibility_tolerance": 1e-8, "threads": 1, "random_seed": 41})
    solution = None
    if result.x is not None:
        n = len(p.vessels)
        solution = dict(placements=[None] * n, yard=[[] for _ in range(n)])
        for chosen, (kind, i, *data) in zip(result.x, labels):
            if chosen < .5:
                continue
            if kind == "place":
                solution["placements"][i] = dict(zip(("berth", "start", "profile"), data))
            if kind == "yard":
                solution["yard"][i].append(data[0])
    return dict(solution=solution, objective=result.fun, best_bound=getattr(result, "mip_dual_bound", None),
                status=result.status, message=result.message, nodes=getattr(result, "mip_node_count", None),
                translation=translated-start, elapsed=perf_counter()-start, feasibility_tolerance=1e-8)


def checked_reference(problem, seconds):
    """Use exact scaling if safe, otherwise report the continuous-cost bound."""
    from math import isclose

    import scheduling_craft as sc

    from .campaign import cp_sat
    from .campaign_terminal import UnsafeCyclicCostScale, cyclic_cost, cyclic_cp

    start = perf_counter()
    try:
        result = cp_sat(cyclic_cp, problem, start, seconds)
        result["reference"] = "exact-decimal-cp-sat"
    except UnsafeCyclicCostScale:
        result = solve(problem, max(0., seconds - (perf_counter() - start)))
        result["reference"] = "continuous-cost-highs"
    solution = result["solution"]
    if solution is not None:
        checked = cyclic_cost(problem, solution)
        audit = sc.check(problem, solution)
        if not audit.feasible or not isclose(checked, audit.objective, abs_tol=1e-8):
            raise ValueError("cyclic berth witness failed the native audit")
        if not isclose(checked, result["objective"], abs_tol=1e-8):
            raise ValueError("cyclic berth objective failed independent recomputation")
        result["objective"] = checked
    return result
