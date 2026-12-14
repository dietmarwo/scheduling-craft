"""Clear a station queue through a double peak."""
import scheduling_craft as sc


def example():
    return sc.transit.RailTimetable(rates=[2, 8, 3, 6], period=4, capacity=15,
                                    services=5, min_gap=1, max_gap=6)


if __name__ == "__main__":
    p = example()
    s = sc.solve(p)
    assert s.solution and sc.check(p, s.solution).feasible
    print(s.objective, s.solution)
