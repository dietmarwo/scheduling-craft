"""Exact CP-SAT controls for generated shared decisions and recourse."""

from random import Random

from scheduling_craft import scenario


def assignment_case(seed):
    rng = Random(seed)
    n = rng.randint(5, 8)
    return scenario.ScenarioAssignment(
        [4, 5], [[rng.randint(1, 4) for _ in range(n)] for _ in range(2)],
        [rng.randint(0, 7) for _ in range(n)],
        [dict(probability=mass / 10, durations=[[rng.randint(1, 10) for _ in range(n)] for _ in range(2)])
         for mass in (3, 7)],
    )


def assignment_cost(p, solution):
    ids = solution["assignment"]
    score = 0
    for sc, starts in zip(p.scenarios, solution["starts"], strict=True):
        schedule = []
        for j, (f, start) in enumerate(zip(ids, starts, strict=True)):
            assert start >= p.release_times[j]
            assert 0 <= f < len(p.capacities) and p.demands[f][j] <= p.capacities[f]
            schedule.append((f, start, start + sc["durations"][f][j], p.demands[f][j]))
        finish = max(row[2] for row in schedule)
        for f, cap in enumerate(p.capacities):
            for t in range(finish):
                assert sum(q for k, a, b, q in schedule if k == f and a <= t < b) <= cap
        score += sc["probability"] * finish
    return score


def assignment_cp(p, cp):
    m = cp.CpModel()
    jobs, facilities = range(len(p.release_times)), range(len(p.capacities))
    assignment = [[m.new_bool_var(f"job_{j}_{f}") for f in facilities] for j in jobs]
    for row in assignment:
        m.add_exactly_one(row)
    all_starts, terms = [], []
    for k, sc in enumerate(p.scenarios):
        horizon = max(p.release_times) + sum(max(row) for row in zip(*sc["durations"]))
        arrivals = [m.new_int_var(p.release_times[j], horizon, f"start_{k}_{j}") for j in jobs]
        finishes = [m.new_int_var(0, horizon, f"finish_{k}_{j}") for j in jobs]
        for f in facilities:
            intervals = [m.new_optional_interval_var(arrivals[j], sc["durations"][f][j], finishes[j],
                                                     assignment[j][f], f"work_{k}_{j}_{f}") for j in jobs]
            m.add_cumulative(intervals, p.demands[f], p.capacities[f])
        makespan = m.new_int_var(0, horizon, f"span_{k}")
        m.add_max_equality(makespan, finishes)
        terms.append(round(sc["probability"] * 10) * makespan)
        all_starts.append(arrivals)
    m.minimize(sum(terms))

    def decode(solver):
        return dict(assignment=[next(f for f, v in enumerate(row) if solver.value(v)) for row in assignment],
                    starts=[[solver.value(x) for x in row] for row in all_starts])

    return m, decode, 10


def recourse_case(seed):
    rng = Random(seed)
    n = rng.randint(4, 7)
    return scenario.SurgeryRecourse(
        2, [dict(day=d, rooms=rng.randint(1, 2), capacity=rng.randint(90, 140),
                 opening_cost=rng.randint(15, 30), room_cost=rng.randint(20, 50)) for d in range(2)],
        [dict(mandatory=i < 2, scheduling_costs=[-rng.randint(50, 110) for _ in range(2)],
              postponement_cost=rng.randint(3, 14), cancellation_cost=rng.randint(30, 80))
         for i in range(n)],
        [[rng.randint(30, 100) for _ in range(n)] for _ in range(3)],
    )


def recourse_cost(p, solution):
    suites, rooms, assignment, performed = (solution[k] for k in
        ("open_suites", "open_rooms", "assignment", "performed"))
    in_suite = [i for i, s in enumerate(p.suites) for _ in range(s["rooms"])]
    objective = sum(p.suites[i]["opening_cost"] for i, yes in enumerate(suites) if yes)
    for j, open_ in enumerate(rooms):
        if open_:
            suite = in_suite[j]
            assert suites[suite]
            objective += p.suites[suite]["room_cost"]
    for patient, room in zip(p.patients, assignment, strict=True):
        if room is None:
            assert not patient["mandatory"]
            objective += patient["postponement_cost"]
        else:
            assert rooms[room]
            objective += patient["scheduling_costs"][p.suites[in_suite[room]]["day"]]
    cancellations = 0
    for durations, stays in zip(p.scenarios, performed, strict=True):
        load = [0] * len(rooms)
        for t, patient, room, yes in zip(durations, p.patients, assignment, stays, strict=True):
            if yes:
                assert room is not None
                load[room] += t
            elif room is not None:
                cancellations += patient["cancellation_cost"]
        assert all(work <= p.suites[s]["capacity"] for work, s in zip(load, in_suite, strict=True))
    return objective + cancellations / len(p.scenarios)


def recourse_cp(p, cp):
    m = cp.CpModel()
    scale = len(p.scenarios)
    suites = [m.new_bool_var(f"suite_{i}") for i in range(len(p.suites))]
    in_suite = [i for i, s in enumerate(p.suites) for _ in range(s["rooms"])]
    rooms = [m.new_bool_var(f"room_{i}") for i in range(len(in_suite))]
    terms = [scale * s["opening_cost"] * v for s, v in zip(p.suites, suites)]
    for v, s in zip(rooms, in_suite):
        m.add_implication(v, suites[s])
        terms.append(scale * p.suites[s]["room_cost"] * v)
    assigned = []
    for j, patient in enumerate(p.patients):
        vars_ = [m.new_bool_var(f"assign_{j}_{k}") for k in range(len(rooms))]
        options = list(vars_)
        if not patient["mandatory"]:
            postponed = m.new_bool_var(f"postpone_{j}")
            options.append(postponed)
            terms.append(scale * patient["postponement_cost"] * postponed)
        m.add_exactly_one(options)
        for a, room, s in zip(vars_, rooms, in_suite):
            m.add_implication(a, room)
            terms.append(scale * patient["scheduling_costs"][p.suites[s]["day"]] * a)
        assigned.append(vars_)
    performed = []
    for k, durations in enumerate(p.scenarios):
        keep = [[m.new_bool_var(f"keep_{k}_{j}_{r}") for r in range(len(rooms))]
                for j in range(len(p.patients))]
        for j, (patient, row) in enumerate(zip(p.patients, keep)):
            for kept, a in zip(row, assigned[j]):
                m.add_implication(kept, a)
                terms.append(patient["cancellation_cost"] * (a - kept))
        for r, i in enumerate(in_suite):
            m.add(sum(t * row[r] for t, row in zip(durations, keep)) <= p.suites[i]["capacity"])
        performed.append(keep)
    m.minimize(sum(terms))

    def decode(solver):
        val = solver.value
        return dict(open_suites=[bool(val(v)) for v in suites], open_rooms=[bool(val(v)) for v in rooms],
                    assignment=[next((r for r, v in enumerate(row) if val(v)), None) for row in assigned],
                    performed=[[any(val(v) for v in row) for row in sc] for sc in performed])

    return m, decode, scale


MODELS = {
    "scenario_assignment": (assignment_case, assignment_cp, assignment_cost),
    "surgery_recourse": (recourse_case, recourse_cp, recourse_cost),
}


def surgery_case(seed):
    rng = Random(seed)
    n = rng.randint(5, 8)
    return scenario.Surgery(
        2,
        [dict(hospital=i % 2, day=i // 2, regular_time=rng.randint(50, 85), max_overtime=25,
              opening_cost=rng.randint(15, 40), overtime_cost=rng.randint(2, 4)) for i in range(4)],
        [[rng.randint(64, 95) for _ in range(2)] for _ in range(3)],
        [[rng.randint(10, 20) for _ in range(3)] for _ in range(2)],
        [dict(mandatory=i < 2, due_day=rng.randint(0, 1), preparation=2 * rng.randint(2, 5),
              cleaning=2 * rng.randint(2, 5), reward=rng.randint(40, 90),
              durations=[rng.randint(12, 31), rng.randint(18, 32), None if i % 2 else rng.randint(15, 34)],
              eligible_rooms=list(range(4))) for i in range(n)],
        .5,
    )


def surgery_cost(p, solution):
    from collections import defaultdict
    from itertools import pairwise

    occupancy, surgeon, load = defaultdict(list), defaultdict(list), defaultdict(float)
    hospitals = {}
    score = 0
    for patient, case in zip(p.patients, solution["cases"], strict=True):
        if case is None:
            assert not patient["mandatory"]
            continue
        r, s, incision = (case[k] for k in ("room", "surgeon", "incision"))
        room = p.rooms[r]
        assert r in patient["eligible_rooms"] and room["day"] <= patient["due_day"]
        end = incision + patient["durations"][s]
        entry, exit_ = incision - patient["preparation"], end + patient["cleaning"]
        assert entry >= -1e-7 and exit_ <= room["regular_time"] + room["max_overtime"] + 1e-7
        occupancy[r].append((entry, exit_))
        key = (s, room["day"])
        assert hospitals.setdefault(key, room["hospital"]) == room["hospital"]
        surgeon[key].append((incision, end))
        load[key] += end - incision + (1 - p.alpha) * (patient["preparation"] + patient["cleaning"])
        score -= patient["reward"] if not patient["mandatory"] else 0
    for r, intervals in occupancy.items():
        room = p.rooms[r]
        ordered = sorted(intervals)
        assert all(a[1] <= b[0] + 1e-7 for a, b in pairwise(ordered))
        score += room["opening_cost"] + room["overtime_cost"] * max(0, ordered[-1][1] - room["regular_time"])
    for key, intervals in surgeon.items():
        s, day = key
        ordered = sorted(intervals)
        assert all(a[1] <= b[0] + 1e-7 for a, b in pairwise(ordered))
        assert max(load[key], ordered[-1][1] - ordered[0][0]) <= p.availability[s][day] + 1e-7
        score += p.deployment_costs[hospitals[key]][s]
    return score


def surgery_cp(p, cp):
    from collections import defaultdict

    m = cp.CpModel()
    horizon = max(r["regular_time"] + r["max_overtime"] for r in p.rooms)
    occupancy, by_room, by_surgeon, load = (defaultdict(list) for _ in range(4))
    deployment, terms, alternatives = {}, [], []
    for i, patient in enumerate(p.patients):
        choices = []
        for r in patient["eligible_rooms"]:
            room = p.rooms[r]
            if room["day"] > patient["due_day"]:
                continue
            for s, duration in enumerate(patient["durations"]):
                if duration is None:
                    continue
                key = (s, room["day"], room["hospital"])
                if key not in deployment:
                    deploy = m.new_bool_var(f"deploy_{key}")
                    deployment[key] = deploy
                    terms.append(p.deployment_costs[room["hospital"]][s] * deploy)
                take = m.new_bool_var(f"take_{i}_{r}_{s}")
                m.add_implication(take, deployment[key])
                incision = m.new_int_var(patient["preparation"], horizon, f"incision_{i}_{r}_{s}")
                end = incision + duration
                exit_ = end + patient["cleaning"]
                m.add(exit_ <= room["regular_time"] + room["max_overtime"]).only_enforce_if(take)
                occupancy[r].append(m.new_optional_fixed_size_interval_var(
                    incision - patient["preparation"], patient["preparation"] + duration + patient["cleaning"],
                    take, f"room_{i}_{r}_{s}"))
                by_room[r].append((take, exit_))
                by_surgeon[key[:2]].append((take, incision, end, m.new_optional_fixed_size_interval_var(
                    incision, duration, take, f"surgeon_{i}_{r}_{s}")))
                workload = duration + int((1 - p.alpha) * (patient["preparation"] + patient["cleaning"]))
                load[key[:2]].append(workload * take)
                choices.append((r, s, take, incision))
                if not patient["mandatory"]:
                    terms.append(-patient["reward"] * take)
        if patient["mandatory"]:
            m.add_exactly_one(take for _, _, take, _ in choices)
        else:
            m.add_at_most_one(take for _, _, take, _ in choices)
        alternatives.append(choices)
    for r, room in enumerate(p.rooms):
        m.add_no_overlap(occupancy[r])
        opened = m.new_bool_var(f"room_open_{r}")
        overtime = m.new_int_var(0, room["max_overtime"], f"overtime_{r}")
        for take, exit_ in by_room[r]:
            m.add_implication(take, opened)
            m.add(overtime >= exit_ - room["regular_time"]).only_enforce_if(take)
        terms.extend([opened * room["opening_cost"], overtime * room["overtime_cost"]])
    for (s, d), row in by_surgeon.items():
        availability = p.availability[s][d]
        m.add_at_most_one(v for (i, j, _), v in deployment.items() if (i, j) == (s, d))
        m.add_no_overlap([interval for _, _, _, interval in row])
        m.add(sum(load[s, d]) <= availability)
        first = m.new_int_var(0, horizon, f"first_{s}_{d}")
        for take, incision, end, _ in row:
            m.add(first <= incision).only_enforce_if(take)
            m.add(end <= first + availability).only_enforce_if(take)
    m.minimize(sum(terms))

    def decode(solver):
        return dict(cases=[next((dict(room=r, surgeon=s, incision=solver.value(at))
                                for r, s, v, at in row if solver.value(v)), None) for row in alternatives])

    return m, decode, 1


MODELS["surgery"] = (surgery_case, surgery_cp, surgery_cost)
