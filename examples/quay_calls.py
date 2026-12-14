"""Schedule linked visits around fixed ships on continuous quays."""
import scheduling_craft as sc


def example():
    return sc.terminal.QuayCalls(
        ports=[
            dict(length=850, fixed=[dict(position=100, length=200, start=6, duration=8)]),
            dict(length=700, fixed=[]),
        ],
        ships=[
            dict(length=180,
                 calls=[
                     dict(port=0, ideal_position=190, minimum_handling=9, earliest=7,
                          expected_finish=16, latest_finish=20),
                     dict(port=1, ideal_position=300, minimum_handling=8, earliest=25,
                          expected_finish=33, latest_finish=39),
                 ],
                 sailing=[[dict(duration=8, cost=270), dict(duration=10, cost=160)]])
        ],
        position_factor=0.002,
        waiting_weight=8,
        handling_weight=20,
        delay_weight=45,
        late_weight=120,
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1, seed=41))
    assert result.solution is not None
    audit = sc.check(problem, result.solution)
    assert audit.feasible
    print(f"Total operating cost {audit.objective:g}")
    print(result.solution["routes"])
