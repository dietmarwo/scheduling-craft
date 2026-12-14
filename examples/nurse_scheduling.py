"""Cover a small clinic for one week with two shifts and two skills."""

import scheduling_craft as sc


def example():
    def bounds(minimum, maximum):
        return {"minimum": minimum, "maximum": maximum}

    def nurse(skills, preferred_off):
        return {
            "skills": skills,
            "total_work": bounds(2, 4),
            "consecutive_work": bounds(1, 4),
            "consecutive_rest": bounds(1, 4),
            "max_worked_weekends": 1,
            "preferred_off": preferred_off,
        }

    demand = [
        [
            [{"minimum": 1, "optimal": 1}, {"minimum": 0, "optimal": 0}],
            [{"minimum": 0, "optimal": 0}, {"minimum": 0, "optimal": int(day in [1, 2, 3])}],
        ]
        for day in range(7)
    ]
    return sc.roster.NurseScheduling(
        skill_count=2,
        shifts=[{"consecutive": bounds(1, 4)}, {"consecutive": bounds(2, 3)}],
        nurses=[nurse([0], [[0, 0]]), nurse([1], [[2, 1]]), nurse([0, 1], [[5, 0]])],
        demand=demand,
        forbidden_successions=[[1, 0]],
        weights={
            "coverage": 15,
            "consecutive_work": 10,
            "consecutive_shift": 5,
            "consecutive_rest": 5,
            "preference": 4,
            "incomplete_weekend": 6,
            "total_work": 8,
            "worked_weekends": 10,
        },
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is None:
        raise SystemExit("No roster found within the search limits")
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(f"Penalty {audit.objective:g}")
    for nurse, row in enumerate(result.solution["assignments"]):
        print(f"Nurse {nurse}", row)
