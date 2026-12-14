"""Choose room openings and assignments before surgery durations are known."""
import scheduling_craft as sc


def example():
    return sc.scenario.SurgeryRecourse(
        days=2,
        suites=[
            {"day": 0, "rooms": 1, "capacity": 125, "opening_cost": 25, "room_cost": 40},
            {"day": 1, "rooms": 1, "capacity": 150, "opening_cost": 30, "room_cost": 45},
        ],
        patients=[
            {"mandatory": True, "scheduling_costs": [-100, -95],
             "postponement_cost": 0, "cancellation_cost": 65},
            {"mandatory": False, "scheduling_costs": [-90, -80],
             "postponement_cost": 10, "cancellation_cost": 40},
        ],
        scenarios=[[80, 40], [100, 65], [75, 55]],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Expected surgery cost {audit.objective:g}")
    print(result.solution["performed"])
