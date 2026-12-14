"""Small, deterministic controls. Every fixture is generated without input files."""
from random import Random
import scheduling_craft as sc


def cases(seed=41, scale=1):
    if not 1 <= scale <= 25:
        raise ValueError("scale should be between 1 and 25")
    r = Random(seed)
    yield sc.parallel.LoadBalance([r.randint(1, 999) for _ in range(45 * scale)], 5)
    jobs = [dict(processing_time=r.randint(1, 9), weight=r.randint(1, 6),
                 due_date=r.randint(2, 17 * scale)) for _ in range(10 * scale)]
    yield sc.parallel.WeightedTardiness(jobs, 3, sum(j["processing_time"] for j in jobs))

    jobs = []
    for j in range(6 * scale):
        operations = [dict(machine=k, duration=r.randint(1, 8)) for k in r.sample(range(4), 4)]
        jobs.append(dict(release_date=j % 4, due_date=18 + j, weight=r.randint(1, 5),
                         operations=operations))
    yield sc.shop.JobShop(4, jobs)

    projects, jobs = [], []
    for k in range(2 * scale):
        i = len(jobs)
        projects.append(dict(release=k, source=i, sink=i + 3))
        for offset, succ in enumerate(([i + 1, i + 2], [i + 3], [i + 3], [])):
            if offset in (0, 3):
                modes = [dict(duration=0, renewable=[0], nonrenewable=[0])]
            else:
                modes = [dict(duration=r.randint(2, 3), renewable=[2], nonrenewable=[1]),
                         dict(duration=4, renewable=[1], nonrenewable=[0])]
            jobs.append(dict(project=k, successors=succ, modes=modes))
    yield sc.project.MultimodeRCPSP(projects, jobs, [3], [2 * scale])

    n = 12 * scale
    duties = [dict(trips=[i], cost=7) for i in range(n)]
    for size in (2, 3, 4):
        for i in range(n - size + 1):
            duties.append(dict(trips=list(range(i, i + size)), cost=r.randint(6, 15)))
    yield sc.roster.DutyPartition(n, duties)

    shift = dict(consecutive=dict(minimum=1, maximum=4))
    nurses = [dict(skills=[0, 1], total_work=dict(minimum=2, maximum=5),
                   consecutive_work=dict(minimum=1, maximum=4),
                   consecutive_rest=dict(minimum=1, maximum=3), max_worked_weekends=1,
                   preferred_off=[[r.randrange(7), r.randrange(2)]]) for _ in range(5 * scale)]
    demand = [[[dict(minimum=scale if skill == shift_id else 0, optimal=scale)
                for skill in range(2)] for shift_id in range(2)] for _ in range(7)]
    weights = dict(coverage=10, consecutive_work=3, consecutive_shift=5,
                   consecutive_rest=4, preference=2, incomplete_weekend=3,
                   total_work=6, worked_weekends=5)
    yield sc.roster.NurseScheduling(2, [shift, shift], nurses, demand, weights, [[1, 0]])

    generators = [dict(minimum_output=5., maximum_output=60., ramp_up=60., ramp_down=60.,
                       startup_limit=60., shutdown_limit=60., minimum_up=2, minimum_down=1,
                       initial_duration=-4, initial_output=0., no_load_cost=8.,
                       production_cost=[dict(width=55., marginal_cost=4. + i)],
                       startup_cost=[dict(maximum_downtime=None, cost=15.)])
                  for i in range(3 * scale)]
    yield sc.energy.UnitCommitment(generators, [r.randint(70, 105) * scale for _ in range(12)],
                                   [5. * scale] * 12)

    # Distinct models reuse the same effective duration matrix for comparison.
    durations = [[r.randint(1, 12) for _ in range(3)] for _ in range(12 * scale)]
    weights = [r.randint(1, 7) for _ in durations]
    yield sc.parallel.WeightedCompletion(3, durations, weights)
    yield sc.parallel.LateJobs(3, durations, weights, [r.randint(3, 14 * scale) for _ in durations])
    yield sc.parallel.Batch([dict(size=r.randint(1, 4), duration=r.randint(1, 9),
                                  release=r.randint(0, 8)) for _ in range(14 * scale)], 2, 7)
    compact = [dict(processing_time=r.randint(2, 8), weight=r.randint(1, 5),
                    due_date=r.randint(6, 18 * scale)) for _ in range(16 * scale)]
    yield sc.parallel.CompactTardiness(compact, 3, sum(j["processing_time"] for j in compact))
    durations = [[r.randint(1, 7) for _ in range(4)] for _ in range(7 * scale)]
    yield sc.shop.FlowShop(durations, [False, True, False, True])
    yield sc.shop.NoWait(durations, [sum(map(sum, durations))] * len(durations))
    jobs = [[dict(alternatives=[dict(machine=m, duration=r.randint(1, 6))
                                for m in r.sample(range(3), 2)]) for _ in range(4)]
            for _ in range(4 * scale)]
    yield sc.shop.Flexible(3, jobs, preemption_allowed=True)

    # Each added model supplies a self-contained deterministic regression.
    # The scale and seed arguments only vary the generated families above.
    from pathlib import Path
    import runpy
    examples = Path(__file__).resolve().parents[1] / "examples"
    for name in (
        "peak_cost", "calendar_project", "lag_packing", "line_balance", "u_line",
        "order_windows", "lot_sizing", "crew_recovery", "crew_roster", "personal_roster",
        "shift_roster", "depot_routes", "rail_timetable", "bus_timetable", "vehicle_crew",
    ):
        yield runpy.run_path(str(examples / (name + ".py")))["example"]()
