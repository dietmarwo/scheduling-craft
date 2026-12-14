"""Schedule two projects that share a crew and a supply of material."""
import scheduling_craft as sc


def example():
    marker = {"duration": 0, "renewable": [0], "nonrenewable": [0]}
    return sc.project.MultimodeRCPSP(
        projects=[
            {"release": 0, "source": 0, "sink": 2},
            {"release": 1, "source": 3, "sink": 5},
        ],
        jobs=[
            {"project": 0, "successors": [1], "modes": [marker]},
            {
                "project": 0,
                "successors": [2],
                "modes": [
                    {"duration": 2, "renewable": [1], "nonrenewable": [3]},
                    {"duration": 3, "renewable": [0], "nonrenewable": [1]},
                ],
            },
            {"project": 0, "successors": [], "modes": [marker]},
            {"project": 1, "successors": [4], "modes": [marker]},
            {
                "project": 1,
                "successors": [5],
                "modes": [{"duration": 3, "renewable": [1], "nonrenewable": [1]}],
            },
            {"project": 1, "successors": [], "modes": [marker]},
        ],
        renewable_capacities=[1],
        nonrenewable_capacities=[4],
    )


if __name__ == "__main__":
    problem = example()
    result = sc.solve(problem, limits=sc.Limits(seconds=1.0, seed=41))
    if result.solution is not None:
        checked = sc.check(problem, result.solution)
        assert checked.feasible
        print(result.solution["assignments"])
        print(f"Total delay {checked.objective}, makespan {result.solution['makespan']}")
