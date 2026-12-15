"""Offline PyJobShop control for the native multi-mode multi-project contract."""
from collections import deque
from itertools import chain
from math import isfinite
from random import Random
from time import perf_counter

import scheduling_craft as sc


def case(seed, *, tiny=False):
    rng = Random(seed)
    projects, jobs = [], []
    project_count = 2 if tiny else 2 + seed % 3
    material_floor = 0
    for project in range(project_count):
        start = len(jobs)
        activities = 1 if tiny else 5 + seed % 4
        sink = start + activities + 1
        release = rng.randrange(4 if tiny else 9)
        projects.append(dict(release=release, source=start, sink=sink))
        marker = dict(duration=0, renewable=[0, 0], nonrenewable=[0])
        downstream = [[] for _ in range(activities + 2)]
        if tiny:
            downstream[0] = [start + 1]
            downstream[1] = [sink]
        else:
            # Two parallel chains with an occasional cross-chain precedence.
            downstream[0] = [start + 1, start + 2]
            for i in range(1, activities + 1):
                downstream[i] = [min(start + i + 2, sink)]
                if i + 2 <= activities and rng.random() < .35:
                    downstream[i].append(start + i + 1)
        jobs.append(dict(project=project, successors=downstream[0], modes=[marker]))
        for i in range(1, activities + 1):
            slow_material = rng.randrange(1, 4)
            material_floor += slow_material
            fast_duration = rng.randrange(1, 4 if tiny else 13)
            slow_duration = fast_duration + rng.randrange(1, 3 if tiny else 9)
            modes = [
                dict(duration=fast_duration, renewable=[2, rng.randrange(3)],
                     nonrenewable=[slow_material + rng.randrange(1, 5)]),
                dict(duration=slow_duration, renewable=[1, rng.randrange(2)],
                     nonrenewable=[slow_material]),
            ]
            jobs.append(dict(project=project, successors=downstream[i], modes=modes))
        jobs.append(dict(project=project, successors=[], modes=[marker]))
    available_material = material_floor + (seed % 5 if tiny else project_count * 5)
    return sc.project.MultimodeRCPSP(projects, jobs, [2, 2], [available_material])


def tie_fixture():
    marker = dict(duration=0, renewable=[0], nonrenewable=[0])
    return sc.project.MultimodeRCPSP(
        [dict(release=0, source=0, sink=2), dict(release=1, source=3, sink=5)],
        [
            dict(project=0, successors=[1], modes=[marker]),
            dict(project=0, successors=[2], modes=[
                dict(duration=2, renewable=[1], nonrenewable=[3]),
                dict(duration=3, renewable=[0], nonrenewable=[1]),
            ]),
            dict(project=0, successors=[], modes=[marker]),
            dict(project=1, successors=[4], modes=[marker]),
            dict(project=1, successors=[5], modes=[
                dict(duration=3, renewable=[1], nonrenewable=[1]),
            ]),
            dict(project=1, successors=[], modes=[marker]),
        ],
        [1], [4],
    )


def horizon(problem):
    return max(p["release"] for p in problem.projects) + sum(
        max(mode["duration"] for mode in job["modes"]) for job in problem.jobs
    )


def precedences(problem):
    predecessors = [[] for _ in problem.jobs]
    for i, job in enumerate(problem.jobs):
        for j in job["successors"]:
            predecessors[j].append(i)
    degree = [len(row) for row in predecessors]
    ready = deque(i for i, count in enumerate(degree) if count == 0)
    order = []
    while ready:
        i = ready.popleft()
        order.append(i)
        for j in problem.jobs[i]["successors"]:
            degree[j] -= 1
            if not degree[j]:
                ready.append(j)
    assert len(order) == len(problem.jobs)
    return order, predecessors


def critical_paths(problem):
    order, predecessors = precedences(problem)
    finishes = [0] * len(order)
    for i in order:
        job = problem.jobs[i]
        release = problem.projects[job["project"]]["release"]
        earliest = max((finishes[j] for j in predecessors[i]), default=release)
        finishes[i] = earliest + min(mode["duration"] for mode in job["modes"])
    return [finishes[project["sink"]] for project in problem.projects]


def pyjobshop(problem, end, *, seed=41):
    """Return a native witness and the external scalar objective and status."""
    import pyjobshop as js
    from pyjobshop.constants import MAX_VALUE
    from pyjobshop.solvers.ortools import CPModel

    limit = horizon(problem)
    # The benchmark supports this bounded PyJobShop/CP-SAT objective domain.
    maximum_objective = (limit + 1) * len(problem.projects) * limit + limit
    if limit > MAX_VALUE or maximum_objective >= 2**53:
        raise ValueError("project exceeds the exact PyJobShop benchmark objective range")
    model = js.Model()
    jobs = [model.add_job(release_date=p["release"], deadline=limit) for p in problem.projects]
    renewable = [model.add_renewable(c) for c in problem.renewable_capacities]
    material = [model.add_consumable(c) for c in problem.nonrenewable_capacities]
    tasks = [model.add_task(job=jobs[job["project"]], latest_end=limit) for job in problem.jobs]
    mode_ids = []
    for task, job in zip(tasks, problem.jobs):
        for index, mode in enumerate(job["modes"]):
            labor = zip(renewable, mode["renewable"]) if mode["duration"] else ()
            need = [(resource, qty) for resource, qty in
                    chain(labor, zip(material, mode["nonrenewable"])) if qty]
            model.add_mode(task, [resource for resource, _ in need], mode["duration"],
                           demands=[qty for _, qty in need])
            mode_ids.append(index)
    for i, job in enumerate(problem.jobs):
        for j in job["successors"]:
            model.add_end_before_start(tasks[i], tasks[j])
    model.set_objective(weight_total_flow_time=limit + 1, weight_makespan=1)
    # Build the same backend as Model.solve before granting its search allowance.
    backend = CPModel(model.data())
    remaining = end - perf_counter()
    if remaining <= 0:
        return None, dict(status="model_budget_exhausted")
    result = backend.solve(time_limit=remaining, num_workers=1, display=False, random_seed=seed)
    info = dict(status=result.status.value, external_elapsed_s=result.runtime)
    if not isfinite(result.objective):
        return None, info
    if len(result.best.tasks) != len(problem.jobs):
        raise AssertionError("PyJobShop did not return every mandatory task")
    assignments = [dict(mode=mode_ids[task.mode], start=task.start) for task in result.best.tasks]
    for task, job, assignment in zip(result.best.tasks, problem.jobs, assignments):
        if not task.present or task.end - task.start != job["modes"][assignment["mode"]]["duration"]:
            raise AssertionError("PyJobShop task does not match its selected mode")
    completion = [assignments[p["sink"]]["start"] for p in problem.projects]
    makespan = max(completion)
    flow = sum(completed - p["release"] for completed, p in zip(completion, problem.projects))
    scalar = (limit + 1) * flow + makespan
    if result.best.objective != scalar:
        raise AssertionError((result.best.objective, scalar))
    return dict(assignments=assignments, makespan=makespan), dict(
        **info, external_objective=scalar, solver_reported_objective=result.objective,
        reported_objective_agrees=abs(result.objective - scalar) <= 1e-6,
        external_bound=result.lower_bound,
    )


def exhaustive(problem):
    """Enumerate modes and integer starts on tiny valid inputs."""
    order, predecessors = precedences(problem)
    bound = horizon(problem)
    baseline = critical_paths(problem)
    starts = [0] * len(order)
    finishes = starts.copy()
    selected = starts.copy()
    best = None

    def search(position, materials, uses):
        nonlocal best
        if position == len(order):
            completions = [starts[project["sink"]] for project in problem.projects]
            score = (sum(c - b for c, b in zip(completions, baseline)), max(completions))
            if best is None or score < best[0]:
                best = score, dict(
                    assignments=[dict(mode=mode, start=start) for mode, start in zip(selected, starts)],
                    makespan=score[1],
                )
            return
        i = order[position]
        job = problem.jobs[i]
        project = problem.projects[job["project"]]
        earliest = max((finishes[j] for j in predecessors[i]), default=project["release"])
        for index, mode in enumerate(job["modes"]):
            used = [a + b for a, b in zip(materials, mode["nonrenewable"])]
            if any(q > cap for q, cap in zip(used, problem.nonrenewable_capacities)):
                continue
            duration = mode["duration"]
            # Starting a dummy endpoint earlier never hurts precedence or either objective.
            last = earliest if i in (project["source"], project["sink"]) else bound - duration
            for start in range(earliest, last + 1):
                end = start + duration
                if any(uses[r][t] + q > cap
                       for r, (q, cap) in enumerate(zip(mode["renewable"], problem.renewable_capacities))
                       for t in range(start, end)):
                    continue
                for row, q in zip(uses, mode["renewable"]):
                    for t in range(start, end):
                        row[t] += q
                starts[i], finishes[i], selected[i] = start, end, index
                search(position + 1, used, uses)
                for row, q in zip(uses, mode["renewable"]):
                    for t in range(start, end):
                        row[t] -= q

    search(0, [0] * len(problem.nonrenewable_capacities),
           [[0] * bound for _ in problem.renewable_capacities])
    return best
