"""Recover a railway crew duty after a timetable change."""
import scheduling_craft as sc


def example():
    return sc.roster.CrewRecovery(
        stations=2,
        tasks=[
            {"departure_station": 0, "arrival_station": 1, "departure": 420, "arrival": 445,
             "required_license": 0, "cancellation_cost": 300},
            {"departure_station": 1, "arrival_station": 0, "departure": 455, "arrival": 480,
             "required_license": 0, "cancellation_cost": 220},
        ],
        duties=[{"base": 0, "current_station": 0, "ready": 410, "latest_end": 495,
                 "known_stations": [0, 1], "licenses": [0], "original_tasks": []}],
        taxis=[{"from": 1, "to": 0, "minutes": 33}],
        minimum_connection=5,
        duty_change_cost=25,
        reassignment_cost=10,
        new_transfer_cost=3,
        taxi_cost=50,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    checked = sc.check(problem, result.solution)
    assert checked.feasible
    print(result.solution["completions"], checked.objective)
