"""Assign weekly aircrew pairings around leave and qualifications."""
import scheduling_craft as sc


def example():
    return sc.roster.CrewRoster(
        horizon_days=7,
        rules={"monthly_extra_rest_minutes": 0},
        pairings=[
            {"departure": 540, "arrival": 780, "flight_minutes": 150, "uncovered_minutes": 240,
             "aircraft": 0, "demand": 1},
            {"departure": 3420, "arrival": 3600, "flight_minutes": 105, "uncovered_minutes": 180,
             "aircraft": 1, "demand": 1},
        ],
        crew=[
            {"qualifications": [0, 1], "prior_flight_minutes": 600,
             "fixed_activities": [{"start": 0, "end": 1440, "kind": "leave"}]},
            {"qualifications": [0], "prior_flight_minutes": 510},
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    checked = sc.check(problem, result.solution)
    assert checked.feasible
    print(result.solution["rosters"], checked.objective)
