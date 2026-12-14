"""Schedule buses and connect depot-to-depot crew work."""
import scheduling_craft as sc


def example():
    return sc.transit.VehicleCrew(
        trips=[
            {"start": 60, "end": 75, "origin": 1, "destination": 2},
            {"start": 78, "end": 90, "origin": 2, "destination": 1},
            {"start": 130, "end": 148, "origin": 1, "destination": 1},
        ],
        depots=[0],
        travel_times=[[0, 6, 8], [6, 0, 4], [8, 4, 0]],
        duty_types=[
            {"piece_count": 1, "piece_min": 15, "piece_max": 55},
            {"piece_count": 2, "piece_min": 15, "piece_max": 55, "break_min": 20, "duty_max": 120},
        ],
        sign_on=5,
        sign_off=4,
        changeovers=True,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(result.solution["routes"], result.solution["duties"], checked.objective)
