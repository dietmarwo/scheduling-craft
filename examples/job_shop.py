"""Schedule three fixed routes through a small workshop."""

import scheduling_craft as sc


def example() -> sc.shop.JobShop:
    return sc.shop.JobShop(
        machine_count=2,
        jobs=[
            {
                "release_date": 0,
                "due_date": 9,
                "weight": 1,
                "operations": [
                    {"machine": 0, "duration": 4},
                    {"machine": 1, "duration": 3},
                ],
            },
            {
                "release_date": 1,
                "due_date": 7,
                "weight": 5,
                "operations": [
                    {"machine": 1, "duration": 2},
                    {"machine": 0, "duration": 4},
                ],
            },
            {
                "release_date": 0,
                "due_date": 6,
                "weight": 2,
                "operations": [{"machine": 0, "duration": 3}],
            },
        ],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is None:
        raise SystemExit("No schedule found.")
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    assert audit.objective == result.objective
    print(f"Total weighted tardiness = {audit.objective}")
    print(f"Start times by job = {result.solution['starts']}")
