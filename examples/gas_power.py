"""Serve three hours of electricity and gas demand on connected networks."""
import scheduling_craft as sc


def example():
    demand = [10.0, 12.0, 9.0]
    buses = [
        dict(id=0, voltage_angle_lb=-2, voltage_angle_ub=2, demand_profile=[0.0] * 3),
        dict(id=1, voltage_angle_lb=-2, voltage_angle_ub=2, demand_profile=demand),
    ]
    lines = [dict(id=0, from_bus=0, to_bus=1, thermal_limit=20, angle_diff_limit=2, susceptance=10)]
    generators = [
        dict(id=0, bus=0, initial_status=1, initial_gen=10, min_power=3, max_power=18,
             no_load_cost=2, min_down_time=1, min_up_time=1, ramp_up=6, ramp_down=6, gas_junction=1,
             heat_rate_coefficients={"H_u2": 0.02, "H_u1": 0.3, "H_u0": 0.1},
             startup_cost_params=[(1, 10)], bids=[dict(id=0, max_amount=18, price=6, gas_price_limit=10)])
    ]
    junctions = [
        dict(id=0, pressure_lb_squared=20, pressure_ub_squared=80, is_source=True,
             gas_demand_profile=[0.0] * 3, demand_shedding_cost=20,
             supply_intervals=[dict(id=0, interval_lb=0, interval_ub=30, slope=1)]),
        dict(id=1, pressure_lb_squared=15, pressure_ub_squared=80, is_source=False,
             gas_demand_profile=[1.0, 1.5, 1.0], demand_shedding_cost=20, supply_intervals=[]),
    ]
    connections = [dict(id=0, from_junction=0, to_junction=1, type="pipeline", weymouth_factor=0.2)]
    zones = [dict(id=0, junctions=[0, 1])]
    return sc.energy.GasPower(
        periods=3, power_weight=0.65, generators=generators, buses=buses, lines=lines,
        junctions=junctions, connections=connections, zones=zones, price_bounds=(1, 25),
    )


if __name__ == "__main__":
    problem = example()
    solution = problem.solve()
    if solution is None:
        raise RuntimeError("no feasible joint dispatch was found")
    print(problem.check(solution["decisions"]))
