"""Sequence ordered stations with transit and return setups."""
import scheduling_craft as sc


def example():
    return sc.project.ULine(
        processing_times=[3, 4, 5, 4], stations=2,
        precedence=[[0, 1], [1, 2]],
        forward_setup_times=[[0, 0, 2, 3], [1, 0, 1, 3], [1, 4, 0, 0], [2, 4, 1, 0]],
        backward_setup_times=[[0, 2, 9, 9], [3, 0, 9, 9], [9, 9, 0, 1], [9, 9, 1, 0]],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Cycle time {audit.objective:g}")
    print(result.solution["station_sequences"])
