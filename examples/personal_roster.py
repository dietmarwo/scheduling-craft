"""Schedule two clinic staff members with different skill qualifications."""

import scheduling_craft as sc


def example():
    return sc.roster.PersonalRoster(
        shift_count=2,
        skill_count=2,
        nurses=[
            {"skills": [0], "preferences": [{"day": 5, "shifts": [None], "want": True, "penalty": 4}]},
            {"skills": [0, 1]},
        ],
        demand=[[[1, 0], [0, int(day in (1, 2, 5))]] for day in range(7)],
        weekends=[[5, 6]],
        rules=[
            {
                "kind": "shift_run",
                "shifts": [0, 1],
                "minimum": {"value": 2, "penalty": 2},
                "maximum": {"value": 5, "penalty": 3},
            },
            {"kind": "forbidden_pattern", "shifts": [1, 0], "penalty": None},
        ],
        skill_mismatch_penalty=None,
        demand_penalty=20,
        coverage="penalized",
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    if result.solution is None:
        raise SystemExit("No roster found within the search limits")
    audit = sc.check(problem, result.solution)
    assert audit.feasible and audit.objective == result.objective
    print(f"Penalty {audit.objective:g}")
    for nurse, (shifts, skills) in enumerate(zip(result.solution["shifts"], result.solution["skills"])):
        print(f"Nurse {nurse}", list(zip(shifts, skills)))
