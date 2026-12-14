"""Plan cases in two operating rooms on one day."""
import scheduling_craft as sc


def example():
    return sc.scenario.Surgery(
        days=1,
        rooms=[
            {"hospital": 0, "day": 0, "regular_time": 120, "max_overtime": 30,
             "opening_cost": 100, "overtime_cost": 2},
            {"hospital": 0, "day": 0, "regular_time": 90, "max_overtime": 20,
             "opening_cost": 80, "overtime_cost": 2},
        ],
        availability=[[105], [80]],
        deployment_costs=[[35, 30]],
        patients=[
            {"mandatory": True, "due_day": 0, "preparation": 10, "cleaning": 10,
             "reward": 0, "durations": [55, None], "eligible_rooms": [0, 1]},
            {"mandatory": False, "due_day": 0, "preparation": 5, "cleaning": 10,
             "reward": 110, "durations": [35, 45], "eligible_rooms": [0]},
        ],
        alpha=0.7,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Surgery planning cost {audit.objective:g}")
    print(result.solution["cases"])
