"""Schedule a transfer between rail-mounted cranes and a due outbound job."""
import scheduling_craft as sc


def example():
    return sc.terminal.Gantry(
        end_slot=8, service=2, initial=[0, 4], targets=[8, 3],
        landside=[dict(source=6, earliest_finish=12, deadline=40)],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Seaside completion {audit.objective:g}")
