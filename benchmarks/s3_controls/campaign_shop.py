"""CP-SAT schedules for generated parallel-machine and shop models."""

from itertools import accumulate, combinations, pairwise
from random import Random

from scheduling_craft import parallel, shop


def completion_case(seed):
    rng = Random(seed)
    n = rng.randint(7, 11)
    weights = [rng.randint(1, 7) for _ in range(n)]
    return parallel.WeightedCompletion(3, [[rng.randint(1, 14) for _ in range(3)] for _ in range(n)], weights)


def late_case(seed):
    rng = Random(seed)
    n = rng.randint(8, 13)
    weights = [rng.randint(1, 9) for _ in range(n)]
    times = [[rng.randint(2, 12) for _ in range(3)] for _ in range(n)]
    return parallel.LateJobs(3, times, weights, [rng.randint(4, 18) for _ in range(n)])


def compact_case(seed):
    rng = Random(seed)
    jobs = [dict(processing_time=rng.randint(1, 9), weight=rng.randint(1, 7), due_date=rng.randint(4, 21))
            for _ in range(rng.randint(8, 12))]
    horizon = max(sum(job["processing_time"] for job in jobs[k::3]) for k in range(3))
    return parallel.CompactTardiness(jobs, 3, horizon)


def parallel_cost(p, solution):
    ids = set()
    cost = 0
    assert len(solution["schedule"]) == p.machines
    for machine, row in enumerate(solution["schedule"]):
        clock = 0
        for entry in row:
            if p.model in ("compact_tardiness", "weighted_tardiness"):
                j = entry["job"]
                job = p.jobs[j]
                assert entry["start_time"] == clock
                clock += job["processing_time"]
                assert clock <= p.horizon
                cost += job["weight"] * max(0, clock - job["due_date"])
            else:
                j = entry
                clock += p.processing_times[j][machine]
                if p.model == "weighted_completion":
                    cost += p.weights[j] * clock
                else:
                    assert clock <= p.due_dates[j]
            assert j not in ids
            ids.add(j)
    if p.model == "late_jobs":
        return sum(w for j, w in enumerate(p.weights) if j not in ids)
    assert len(ids) == (len(p.jobs) if p.model in ("compact_tardiness", "weighted_tardiness") else len(p.weights))
    return cost


def parallel_cp(p, cp):
    compact = p.model in ("compact_tardiness", "weighted_tardiness")
    late = p.model == "late_jobs"
    if compact:
        durations = [[j["processing_time"]] * p.machines for j in p.jobs]
        horizon = p.horizon
        weights = [j["weight"] for j in p.jobs]
    else:
        durations = p.processing_times
        horizon = sum(max(row) for row in durations)
        weights = p.weights
    m = cp.CpModel()
    starts, ends, choices = [], [], []
    intervals = [[] for _ in range(p.machines)]
    objective = []
    for j, row in enumerate(durations):
        start = m.new_int_var(0, horizon, f"start_{j}")
        end = m.new_int_var(0, horizon, f"end_{j}")
        starts.append(start)
        ends.append(end)
        take = [m.new_bool_var(f"job_{j}_{k}") for k in range(p.machines)]
        choices.append(take)
        for k, duration in enumerate(row):
            intervals[k].append(m.new_optional_interval_var(start, duration, end, take[k], f"run_{j}_{k}"))
        if compact:
            penalty = m.new_int_var(0, horizon, f"tardiness_{j}")
            m.add_max_equality(penalty, [0, end - p.jobs[j]["due_date"]])
            objective.append(weights[j] * penalty)
        elif late:
            missed = m.new_bool_var(f"missed_{j}")
            take = [*take, missed]
            m.add(end <= p.due_dates[j]).only_enforce_if(missed.Not())
            objective.append(weights[j] * missed)
        else:
            objective.append(weights[j] * end)
        m.add_exactly_one(take)
    for row in intervals:
        m.add_no_overlap(row)
    # Packing from zero without gaps weakly improves every objective here.
    # Decoding left shifts the schedule. Force compactness in the model so
    # a feasible (possibly nonoptimal) incumbent also has the claimed score.
    if not late:
        for k in range(p.machines):
            load = sum(row[k] * choices[j][k] for j, row in enumerate(durations))
            for j in range(len(durations)):
                m.add(ends[j] <= load).only_enforce_if(choices[j][k])
    m.minimize(sum(objective))

    def decode(solver):
        schedule = []
        for k in range(p.machines):
            row = sorted((j for j in range(len(durations)) if solver.value(choices[j][k])),
                         key=lambda j: solver.value(starts[j]))
            schedule.append([dict(job=j, start_time=solver.value(starts[j])) for j in row] if compact else row)
        return {"schedule": schedule}

    return m, decode, 1


def flow_case(seed):
    rng = Random(seed)
    return shop.FlowShop([[rng.randint(1, 12) for _ in range(4)] for _ in range(rng.randint(6, 9))],
                         [False, True, bool(seed % 2), False])


def no_wait_case(seed):
    rng = Random(seed)
    times = [[rng.randint(2, 8) for _ in range(3)] for _ in range(rng.randint(5, 8))]
    previous = None
    start = 0
    deadlines = []
    for row in times:
        if previous is not None:
            start += max(a - b for a, b in zip(accumulate(previous), [0, *accumulate(row)]))
        deadlines.append(start + sum(row) + rng.randint(2, 10))
        previous = row
    indices = list(range(len(times)))
    rng.shuffle(indices)
    return shop.NoWait([times[i] for i in indices], [deadlines[i] for i in indices])


def shop_cost(p, solution):
    no_wait = p.model == "no_wait"
    matrix = p.processing_times
    order = solution["sequence" if no_wait else "permutation"]
    assert sorted(order) == list(range(len(matrix)))
    previous = [0] * len(matrix[0])
    for k, j in enumerate(order):
        if no_wait:
            start = solution["start_times"][j]
            finishes = [start + total for total in accumulate(matrix[j])]
            assert finishes[-1] <= p.due_dates[j]
        else:
            finishes = [row[k] for row in solution["completion_times"]]
        for i, (finish, duration) in enumerate(zip(finishes, matrix[j], strict=True)):
            start = finish - duration
            assert start >= previous[i]
            if i:
                assert start >= finishes[i - 1]
            if not no_wait and p.no_idle[i] and k:
                assert start == previous[i]
        previous = finishes
    return previous[-1]


def shop_cp(p, cp):
    no_wait = p.model == "no_wait"
    durations = p.processing_times
    machines = range(len(durations[0]))
    n = len(durations)
    horizon = max(p.due_dates) if no_wait else n * sum(map(max, zip(*durations)))
    m = cp.CpModel()
    starts = [[m.new_int_var(0, horizon, f"start_{j}_{i}") for i in machines] for j in range(n)]
    ends = [[starts[j][i] + durations[j][i] for i in machines] for j in range(n)]
    for j in range(n):
        m.add(ends[j][-1] <= (p.due_dates[j] if no_wait else horizon))
        for a, b in pairwise(machines):
            if no_wait:
                m.add(starts[j][b] == ends[j][a])
            else:
                m.add(starts[j][b] >= ends[j][a])
    for a, b in combinations(range(n), 2):
        earlier = m.new_bool_var(f"earlier_{a}_{b}")
        for i in machines:
            m.add(starts[b][i] >= ends[a][i]).only_enforce_if(earlier)
            m.add(starts[a][i] >= ends[b][i]).only_enforce_if(earlier.Not())
    if not no_wait:
        for i in machines:
            if p.no_idle[i]:
                first = m.new_int_var(0, horizon, f"first_{i}")
                last = m.new_int_var(0, horizon, f"last_{i}")
                m.add_min_equality(first, [row[i] for row in starts])
                m.add_max_equality(last, [row[i] for row in ends])
                m.add(last - first == sum(row[i] for row in durations))
    makespan = m.new_int_var(0, horizon, "makespan")
    m.add_max_equality(makespan, [row[-1] for row in ends])
    m.minimize(makespan)

    def decode(solver):
        order = sorted(range(n), key=lambda j: solver.value(starts[j][0]))
        if no_wait:
            return dict(sequence=order, start_times=[solver.value(row[0]) for row in starts])
        return dict(permutation=order, completion_times=[[solver.value(ends[j][i]) for j in order] for i in machines])

    return m, decode, 1


def batch_case(seed):
    rng = Random(seed)
    return parallel.Batch([
        dict(release=rng.randint(0, 8), duration=rng.randint(1, 9), size=rng.randint(1, 5))
        for _ in range(rng.randint(6, 9))
    ], 2, rng.randint(6, 9))


def batch_cost(p, solution):
    seen = set()
    cost = 0
    assert len(solution["machines"]) == p.machines
    for row in solution["machines"]:
        end = 0
        for batch in row:
            jobs, start = batch["jobs"], batch["start"]
            assert len(jobs) == len(set(jobs)) and seen.isdisjoint(jobs)
            seen.update(jobs)
            inputs = [p.jobs[j] for j in jobs]
            assert start >= max(end, max(j["release"] for j in inputs))
            assert sum(j["size"] for j in inputs) <= p.capacity
            end = start + max(j["duration"] for j in inputs)
            cost += len(jobs) * end
    assert len(seen) == len(p.jobs)
    return cost


def batch_cp(p, cp):
    m = cp.CpModel()
    n = len(p.jobs)
    horizon = max(job["release"] for job in p.jobs) + sum(job["duration"] for job in p.jobs)
    choices = [[] for _ in p.jobs]
    options, intervals = [], []
    for k in range(1, n + 1):
        for ids in combinations(range(n), k):
            jobs = [p.jobs[j] for j in ids]
            if sum(job["size"] for job in jobs) > p.capacity:
                continue
            release = max(job["release"] for job in jobs)
            time = max(job["duration"] for job in jobs)
            take = m.new_bool_var(f"batch_{ids}")
            start = m.new_int_var(release, horizon - time, f"start_{ids}")
            end = m.new_int_var(0, horizon, f"finish_{ids}")
            m.add(end == start + time).only_enforce_if(take)
            m.add(end == 0).only_enforce_if(take.Not())
            intervals.append(m.new_optional_interval_var(start, time, end, take, f"work_{ids}"))
            for j in ids:
                choices[j].append(take)
            options.append((ids, take, start, end))
    for row in choices:
        m.add_exactly_one(row)
    m.add_cumulative(intervals, [1] * len(intervals), p.machines)
    m.minimize(sum(len(ids) * end for ids, _, _, end in options))

    def decode(solver):
        batches = sorted((solver.value(start), solver.value(end), ids) for ids, take, start, end in options
                         if solver.value(take))
        machines = [[] for _ in range(p.machines)]
        ends = [0] * p.machines
        for start, end, ids in batches:
            k = next(i for i, t in enumerate(ends) if t <= start)
            machines[k].append(dict(jobs=list(ids), start=start))
            ends[k] = end
        return {"machines": machines}

    return m, decode, 1


MODELS = {
    "weighted_completion": (completion_case, parallel_cp, parallel_cost),
    "late_jobs": (late_case, parallel_cp, parallel_cost),
    "compact_tardiness": (compact_case, parallel_cp, parallel_cost),
    "flow_shop": (flow_case, shop_cp, shop_cost),
    "no_wait": (no_wait_case, shop_cp, shop_cost),
    "batch": (batch_case, batch_cp, batch_cost),
}


def balance_case(seed):
    rng = Random(seed)
    return parallel.LoadBalance([rng.randint(2, 32) for _ in range(rng.randint(12, 19))], 3)


def balance_cost(p, solution):
    from math import sqrt

    rows = solution["assignment"]
    assert len(rows) == p.machines
    assert sorted(i for row in rows for i in row) == list(range(len(p.processing_times)))
    average = sum(p.processing_times) / p.machines
    return sqrt(sum((sum(p.processing_times[i] for i in row) / average - 1) ** 2 for row in rows))


def balance_arm(p, start, seconds):
    from math import sqrt
    from .campaign import cp_sat

    def form(p, cp):
        m = cp.CpModel()
        durations = p.processing_times
        total = sum(durations)
        assignment = [[m.new_bool_var(f"item_{j}_{k}") for k in range(p.machines)] for j in range(len(durations))]
        for row in assignment:
            m.add_exactly_one(row)
        loads, squares = [], []
        for k in range(p.machines):
            load = m.new_int_var(0, total, f"load_{k}")
            m.add(load == sum(time * row[k] for time, row in zip(durations, assignment)))
            square = m.new_int_var(0, total ** 2, f"square_{k}")
            m.add_multiplication_equality(square, [load, load])
            if loads:
                m.add(load >= loads[-1])
            loads.append(load)
            squares.append(square)
        m.minimize(sum(squares))
        return m, lambda s: dict(assignment=[[j for j, row in enumerate(assignment) if s.value(row[k])]
                                            for k in range(p.machines)]), 1

    result = cp_sat(form, p, start, seconds)
    average = sum(p.processing_times) / p.machines
    for key in ("objective", "best_bound"):
        if result[key] is not None:
            result[key] = sqrt(max(0, result[key] / average ** 2 - p.machines))
    return result


def tardiness_case(seed):
    p = compact_case(seed)
    return parallel.WeightedTardiness(p.jobs, p.machines, p.horizon)


MODELS["load_balance"] = (balance_case, balance_arm, balance_cost, "cp_sat_balance")
MODELS["weighted_tardiness"] = (tardiness_case, parallel_cp, parallel_cost)
