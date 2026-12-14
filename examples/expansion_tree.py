"""Plan capacity for two demand branches and dispatch one sample per day."""
import scheduling_craft as sc


def example():
    generator = dict(bus=0, minimum=0, ramp=20, min_on=1, min_off=1, marginal_cost=4,
                     fixed_cost=0, start_cost=0, derating=1, profile=None)
    generators = [
        dict(generator, id="thermal", existing=True, maximum=10, capital_cost=0),
        dict(generator, id="additional", existing=False, maximum=10, capital_cost=150),
    ]
    nodes = [
        dict(id="initial", parent=None, probability=1, demand_factor=1, capital_factor=1),
        dict(id="high", parent="initial", probability=0.4, demand_factor=1.5, capital_factor=0.9),
        dict(id="low", parent="initial", probability=0.6, demand_factor=0.9, capital_factor=1.1),
    ]
    days = [dict(id="weekday", scenarios=[dict(demand_profile=[0.8, 1.0, 0.7], availability={})])]
    return sc.energy.ExpansionTree(
        buses=[0, 1], generators=generators, peak_demand={0: 3, 1: 5},
        lines=[dict(id="intertie", existing=True, from_bus=0, to_bus=1, loss=0.02,
                    capacity=20, capital_cost=0)],
        storage=[], nodes=nodes, days=days, reserve_fraction=0, adequacy_margin=0.1,
    )


if __name__ == "__main__":
    problem = example()
    solution = problem.solve()
    if solution is None:
        raise RuntimeError("no feasible expansion and dispatch plan was found")
    print(problem.check(solution))
