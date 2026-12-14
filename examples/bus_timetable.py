"""Select departures and rotate buses across opposite lines."""
import scheduling_craft as sc


def example():
    trips = [
        dict(line=k, origin=k, destination=1-k, depart=t, arrive=t+9,
             stop=t+4, initial=t<5, terminal=t>=44, ideal=10, min_gap=8, max_gap=15,
             min_dwell=2, max_dwell=4, depot_dwell=1, pull_in=4, pull_out=4)
        for k in range(2) for t in range(0, 49, 2)
    ]
    return sc.transit.BusTimetable(trips=trips, lines=2, vehicle_cost=150, weight=1)


if __name__ == "__main__":
    p = example()
    s = sc.solve(p)
    assert s.solution and sc.check(p, s.solution).feasible
    print(s.objective, s.solution)
