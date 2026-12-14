"""Schedule a week of clinic work subject to shift and hour limits."""

import scheduling_craft as sc


def example():
    def nurse(day_off):
        return {
            "max_shifts": [5, 4],
            "min_minutes": 960,
            "max_minutes": 2400,
            "min_work_run": 2,
            "max_work_run": 4,
            "min_rest_run": 1,
            "max_weekends": 1,
            "unavailable": [day_off],
        }

    return sc.roster.ShiftRoster(
        shift_minutes=[480, 360],
        nurses=[nurse(1), nurse(4), nurse(5)],
        coverage=[
            [
                {"preferred": 1, "under": 9, "over": 3},
                {"preferred": int(day < 5), "under": 5, "over": 2},
            ]
            for day in range(7)
        ],
        forbidden_successions=[[1, 0]],
        requests=[{"nurse": 1, "day": 2, "shift": 0, "want": True, "penalty": 6}],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    if result.solution is None:
        raise SystemExit("No roster found within the search limits")
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(f"Penalty {audit.objective:g}")
    for nurse, shifts in enumerate(result.solution["assignments"]):
        print(f"Nurse {nurse}", shifts)
