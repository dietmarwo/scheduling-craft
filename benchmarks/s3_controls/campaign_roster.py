"""Full-horizon CP-SAT row masters for generated staffing instances."""

from collections import Counter
from itertools import groupby, pairwise, product
from random import Random

from scheduling_craft import roster


def runs(row, match):
    begin = 0
    for selected, group in groupby(map(match, row)):
        size = len(list(group))
        if selected:
            yield size, begin == 0 or begin + size == len(row)
        begin += size


def coverage_terms(model, count, preferred, size, key, under, over=0):
    short = model.new_int_var(0, preferred, f"short_{key}")
    extra = model.new_int_var(0, size, f"extra_{key}")
    model.add_max_equality(short, [0, preferred - count])
    model.add_max_equality(extra, [0, count - preferred])
    return under * short + over * extra


def shift_case(seed):
    rng = Random(seed)
    nurses = [dict(max_shifts=[4, 4], min_minutes=720, max_minutes=rng.choice([1920, 2160, 2400]),
                  min_work_run=2, max_work_run=rng.choice([3, 4]), min_rest_run=rng.choice([1, 2]),
                  max_weekends=rng.choice([0, 1]), unavailable=[rng.randrange(7)]) for _ in range(rng.randint(4, 6))]
    staffing = [[dict(preferred=rng.randint(1, 2), under=rng.randint(4, 9), over=rng.randint(1, 3)),
                 dict(preferred=rng.randint(0, 1), under=rng.randint(3, 8), over=2)] for _ in range(7)]
    requests = [dict(nurse=i, day=rng.randrange(7), shift=rng.randrange(2),
                     want=bool(rng.randrange(2)), penalty=rng.randint(2, 8)) for i in range(len(nurses))]
    return roster.ShiftRoster([480, 360], nurses, staffing, [[1, 0]], requests)


def shift_row(p, i, row):
    n = p.nurses[i]
    if any(row[d] is not None for d in n["unavailable"]):
        return None
    counts = Counter(row)
    minutes = sum(counts[j] * m for j, m in enumerate(p.shift_minutes))
    if not n["min_minutes"] <= minutes <= n["max_minutes"]:
        return None
    if any(counts[j] > cap for j, cap in enumerate(n["max_shifts"])):
        return None
    if set(pairwise(row)) & set(map(tuple, p.forbidden_successions)):
        return None
    if sum(any(v is not None for v in row[d + 5:d + 7]) for d in range(0, len(row) - 6, 7)) > n["max_weekends"]:
        return None
    if any(k > n["max_work_run"] or (not edge and k < n["min_work_run"])
           for k, edge in runs(row, lambda v: v is not None)):
        return None
    if any(not edge and k < n["min_rest_run"] for k, edge in runs(row, lambda v: v is None)):
        return None
    return sum(r["penalty"] for r in p.requests if r["nurse"] == i and (row[r["day"]] == r["shift"]) != r["want"])


def shift_cost(p, solution):
    assignments = solution["assignments"]
    assert len(assignments) == len(p.nurses)
    score = sum(shift_row(p, i, row) for i, row in enumerate(assignments))
    for d, preferred in enumerate(p.coverage):
        counts = Counter(row[d] for row in assignments)
        for j, r in enumerate(preferred):
            delta = counts[j] - r["preferred"]
            score += max(0, delta) * r["over"] + max(0, -delta) * r["under"]
    return score


def shift_cp(p, cp):
    m = cp.CpModel()
    choices, terms = [], []
    for i in range(len(p.nurses)):
        options = []
        for row in product([None, *range(len(p.shift_minutes))], repeat=len(p.coverage)):
            price = shift_row(p, i, row)
            if price is not None:
                take = m.new_bool_var(f"staff_{i}_{len(options)}")
                options.append((take, list(row)))
                terms.append(take * price)
        m.add_exactly_one(var for var, _ in options)
        choices.append(options)
    for d, row in enumerate(p.coverage):
        for j, cap in enumerate(row):
            count = sum(var for choices_i in choices for var, option in choices_i if option[d] == j)
            terms.append(coverage_terms(m, count, cap["preferred"], len(p.nurses),
                                        f"{d}_{j}", cap["under"], cap["over"]))
    m.minimize(sum(terms))
    return m, lambda s: {"assignments": [next(row for v, row in options if s.value(v)) for options in choices]}, 1


def personal_case(seed):
    rng = Random(seed)
    nurses = [
        dict(skills=[0, 1] if i % 2 else [0],
             preferences=[dict(day=rng.randrange(6), shifts=[rng.choice([None, 0, 1])],
                               want=bool(rng.randrange(2)), penalty=rng.randint(1, 5))])
        for i in range(rng.randint(3, 5))
    ]
    demand = [[[rng.randint(0, 2), 0], [rng.randint(0, 1), rng.randint(0, 1)]] for _ in range(6)]
    rules = [dict(kind="shift_run", shifts=[0, 1], minimum=dict(value=2, penalty=2),
                  maximum=dict(value=rng.choice([3, 4]), penalty=3)),
             dict(kind="forbidden_pattern", shifts=[1, 0], penalty=None)]
    return roster.PersonalRoster(2, 2, nurses, demand, rng.randint(8, 18), "penalized",
                                 rules=rules, skill_mismatch_penalty=None)


def personal_row(p, i, shift, skill):
    n = p.nurses[i]
    assert p.coverage == "penalized" and p.skill_mismatch_penalty is None
    assert all((j is None and k is None) or (j is not None and k in n["skills"])
               for j, k in zip(shift, skill, strict=True))
    request = sum(r["penalty"] for r in n["preferences"] if (shift[r["day"]] in r["shifts"]) != r["want"])
    for rule in p.rules:
        if rule["kind"] == "forbidden_pattern":
            if tuple(rule["shifts"]) in pairwise(shift):
                return None
        else:
            assert rule["kind"] == "shift_run"
            low, high = rule["minimum"], rule["maximum"]
            for length, edge in runs(shift, lambda j: j in rule["shifts"]):
                if not edge and length < low["value"]:
                    request += low["penalty"]
                request += high["penalty"] * max(0, length - high["value"])
    return request


def personal_cost(p, solution):
    shifts, skills = solution["shifts"], solution["skills"]
    score = sum(personal_row(p, i, s, k) for i, (s, k) in enumerate(zip(shifts, skills, strict=True)))
    for d, row in enumerate(p.demand):
        counts = Counter((s[d], k[d]) for s, k in zip(shifts, skills, strict=True))
        score += p.demand_penalty * sum(max(0, required - counts[j, k])
                                       for j, r in enumerate(row) for k, required in enumerate(r))
    return score


def personal_cp(p, cp):
    m = cp.CpModel()
    choices, terms = [], []
    for i, nurse in enumerate(p.nurses):
        options = []
        values = [(None, None), *product(range(p.shift_count), nurse["skills"])]
        for row in product(values, repeat=len(p.demand)):
            shifts, skills = zip(*row)
            cost = personal_row(p, i, shifts, skills)
            if cost is None:
                continue
            take = m.new_bool_var(f"nurse_{i}_{len(options)}")
            options.append((take, row))
            terms.append(cost * take)
        m.add_exactly_one(var for var, _ in options)
        choices.append(options)
    for d, demand in enumerate(p.demand):
        for j, row in enumerate(demand):
            for k, preferred in enumerate(row):
                if preferred:
                    count = sum(var for options in choices for var, option in options if option[d] == (j, k))
                    terms.append(coverage_terms(m, count, preferred, len(p.nurses), f"{d}_{j}_{k}",
                                                p.demand_penalty))
    m.minimize(sum(terms))

    def decode(solver):
        rows = [next(row for v, row in options if solver.value(v)) for options in choices]
        return dict(shifts=[[j for j, _ in row] for row in rows], skills=[[k for _, k in row] for row in rows])

    return m, decode, 1


MODELS = {
    "shift_roster": (shift_case, shift_cp, shift_cost),
    "personal_roster": (personal_case, personal_cp, personal_cost),
}


def crew_case(seed):
    rng = Random(seed)
    n = rng.randint(7, 10)
    pairings = []
    for _ in range(n):
        day = rng.randrange(7)
        depart = day * 1440 + rng.randint(350, 820)
        duration = rng.randint(140, 350)
        pairings.append(dict(departure=depart, arrival=depart + duration, flight_minutes=duration - 70,
                             uncovered_minutes=duration, aircraft=rng.randrange(2),
                             required_visa=0 if rng.randrange(3) == 0 else None,
                             cross_base=rng.randrange(4) == 0, demand=1 + (rng.randrange(4) == 0)))
    members = [dict(qualifications=[0, 1] if i % 2 == 0 else [i % 2], visas=[0] if i != 1 else [],
                    prior_flight_minutes=rng.randint(90, 250),
                    fixed_activities=[dict(start=0, end=1440, kind="leave")] if i == 0 else [])
               for i in range(4)]
    rules = dict(weekly_rest_minutes=1440, monthly_extra_rest_minutes=720, weekly_latest_start=8640,
                 maximum_break_gap_minutes=7 * 1440, monthly_flight_limit=740,
                 rolling_flight_limit=850, rolling_days=5, max_early_departure_days=2,
                 early_departure_before=480, max_cross_base=1)
    return roster.CrewRoster(7, rules, pairings, members, rest_tail_minutes=480)


def crew_legal(p, member, route):
    r = p.rules
    scheduled = [p.pairings[i] for i in route]
    assert all(x["kind"] == "leave" for x in member["fixed_activities"])
    if any(item["aircraft"] not in member["qualifications"]
           or (item["required_visa"] is not None and item["required_visa"] not in member["visas"])
           for item in scheduled):
        return False
    if any(a["arrival"] > b["departure"] for a, b in pairwise(scheduled)):
        return False
    monthly = sum(item["flight_minutes"] for item in scheduled)
    rolling = member["prior_flight_minutes"] + sum(item["flight_minutes"] for item in scheduled
                                                   if item["departure"] // 1440 < r["rolling_days"])
    if monthly > r["monthly_flight_limit"] or rolling > r["rolling_flight_limit"]:
        return False
    if sum(item["cross_base"] for item in scheduled) > r["max_cross_base"]:
        return False
    early_days = {item["departure"] // 1440 for item in scheduled
                  if item["departure"] % 1440 < r["early_departure_before"]}
    if any(all(day + d in early_days for d in range(r["max_early_departure_days"] + 1))
           for day in early_days):
        return False
    intervals = sorted([*((item["departure"], item["arrival"]) for item in scheduled),
                         *((x["start"], x["end"]) for x in member["fixed_activities"])])
    if any(a[1] > b[0] for a, b in pairwise(intervals)):
        return False
    # One complete week, less than seven fixed nonflight days, no reserve.
    # The work spread bound is at least the complete planning horizon.
    return any(a[1] <= r["weekly_latest_start"] and
               b[0] - a[1] >= r["weekly_rest_minutes"] + r["monthly_extra_rest_minutes"]
               for a, b in pairwise([(0, 0), *intervals, (p.horizon_days * 1440 + p.rest_tail_minutes, 0)]))


def crew_cost(p, solution):
    counts = Counter()
    for member, route in zip(p.crew, solution["rosters"], strict=True):
        assert crew_legal(p, member, route)
        counts.update(route)
    assert all(counts[j] <= item["demand"] for j, item in enumerate(p.pairings))
    return sum((item["demand"] - counts[j]) * item["uncovered_minutes"] for j, item in enumerate(p.pairings))


def crew_cp(p, cp):
    from itertools import combinations

    m = cp.CpModel()
    chronological = sorted(range(len(p.pairings)), key=lambda j: p.pairings[j]["departure"])
    covered = [[] for _ in p.pairings]
    options, terms = [], []
    for member in p.crew:
        row = []
        for size in range(len(chronological) + 1):
            for route in combinations(chronological, size):
                if crew_legal(p, member, route):
                    take = m.new_bool_var(f"crew_{len(options)}_{len(row)}")
                    row.append((take, list(route)))
                    for j in route:
                        covered[j].append(take)
        m.add_exactly_one(v for v, _ in row)
        options.append(row)
    for j, (item, pair) in enumerate(zip(p.pairings, covered)):
        short = m.new_int_var(0, item["demand"], f"short_{j}")
        m.add(short + sum(pair) == item["demand"])
        terms.append(item["uncovered_minutes"] * short)
    m.minimize(sum(terms))
    return m, lambda s: dict(rosters=[next(route for v, route in row if s.value(v)) for row in options]), 1


MODELS["crew_roster"] = (crew_case, crew_cp, crew_cost)
