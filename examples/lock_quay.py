"""Send two ships through the lock and one ship to the quay."""
import scheduling_craft as sc


def example():
    return sc.terminal.LockQuay(
        chamber_width=10.0, chamber_length=13.0, lock_open=0.0,
        lock_duration=6.0, lock_spacing=6.0, horizon=35.0, berth_objective="flow_time",
        ships=[
            dict(width=5.0, length=9.0, arrival=0.0, penalty=4.0, lock_allowed=True,
                 moor_to=[], berth_times=[None]),
            dict(width=5.0, length=11.0, arrival=1.0, penalty=3.0, lock_allowed=True,
                 moor_to=[], berth_times=[None]),
            dict(width=7.0, length=9.0, arrival=2.0, penalty=1.0, lock_allowed=False,
                 moor_to=[], berth_times=[2.0]),
        ],
        berths=[dict(open=0.0, close=35.0)],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Delay and transshipment cost {audit.objective:g}")
