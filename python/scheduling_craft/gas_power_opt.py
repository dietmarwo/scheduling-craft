"""Optional integrated power and gas scheduling with a checked primal witness."""
from dataclasses import dataclass
from math import isclose, isfinite, sqrt
from time import perf_counter

from ._energy_linear import LinearModel


@dataclass
class GasPower:
    periods: int
    power_weight: float
    generators: list
    buses: list
    lines: list
    junctions: list
    connections: list
    zones: list
    price_bounds: tuple

    def _model(self, segments, fixed_prices=True):
        if type(self.periods) is not int or self.periods < 1:
            raise ValueError("periods must be a positive integer")
        if not 0 <= self.power_weight <= 1:
            raise ValueError("power weight must be in [0, 1]")
        price_min, price_max = self.price_bounds
        if not 0 <= price_min <= price_max < float("inf"):
            raise ValueError("invalid gas price bounds")
        junctions = {j["id"]: j for j in self.junctions}
        zone_by_junction = {
            junction: zone["id"] for zone in self.zones for junction in zone["junctions"]
        }
        grid = LinearModel()
        keys = {}
        quadratic = []
        heat = {}
        generation = {}
        power_weight = self.power_weight
        gas_weight = 1 - power_weight

        def put(name, *index, **kw):
            key = (name, *index)
            if key in keys:
                raise ValueError(f"duplicate decision {key}")
            keys[key] = grid.variable(**kw)
            return keys[key]

        def at(name, *index):
            return keys[(name, *index)]

        def ge_square(variable, other_terms, coefficient, upper):
            if coefficient < 0 or not isfinite(coefficient):
                raise ValueError("quadratic coefficients must be finite and nonnegative")
            quadratic.append((variable, tuple(other_terms), coefficient))
            if coefficient == 0 or segments == 0 or upper == 0:
                grid.row(other_terms, lower=0)
                return
            for segment in range(segments):
                left = upper * segment / segments
                right = upper * (segment + 1) / segments
                grid.row(
                    [*other_terms, (variable, -coefficient * (left + right))],
                    lower=-coefficient * left * right,
                )

        for zone in self.zones:
            for t in range(1, self.periods + 1):
                put("gas_price", zone["id"], t, lower=price_min, upper=price_min if fixed_prices else price_max)

        for gen in self.generators:
            gid = gen["id"]
            initial = gen["initial_status"]
            initial_output = gen["initial_gen"]
            pmin, pmax = gen["min_power"], gen["max_power"]
            if initial not in (0, 1) or not 0 <= pmin <= pmax:
                raise ValueError("invalid generator state or capacity")
            status_before = put("commitment", gid, 0, lower=initial, upper=initial)
            output_before = put("generation", gid, 0, lower=initial_output, upper=initial_output)
            duration = (
                gen.get("initial_active_periods", 0) if initial else gen.get("initial_inactive_periods", 0)
            )
            min_up, min_down = gen["min_up_time"], gen["min_down_time"]
            remaining = max(0, (min_up if initial else min_down) - duration) if duration else 0
            for t in range(1, self.periods + 1):
                o = put("commitment", gid, t, lower=initial if t <= remaining else 0,
                        upper=initial if t <= remaining else 1, integer=True,
                        cost=power_weight * gen["no_load_cost"])
                p = put("generation", gid, t, upper=pmax)
                start = put("startup", gid, t, upper=1, integer=True)
                stop = put("shutdown", gid, t, upper=1, integer=True)
                charge = put("startup_cost", gid, t, cost=power_weight)
                grid.equality([(start, 1), (stop, -1), (o, -1), (status_before, 1)])
                grid.row([(start, 1), (stop, 1)], upper=1)
                grid.row([(start, 1), (status_before, 1)], upper=1)
                grid.row([(stop, 1), (o, 1)], upper=1)
                grid.row([(at("startup", gid, k), 1)
                          for k in range(max(1, t - min_up + 1), t + 1)] + [(o, -1)], upper=0)
                grid.row([(at("shutdown", gid, k), 1)
                          for k in range(max(1, t - min_down + 1), t + 1)] + [(o, 1)], upper=1)
                grid.row([(p, 1), (o, -pmin)], lower=0)
                grid.row([(p, 1), (o, -pmax)], upper=0)
                grid.row([(p, 1), (output_before, -1),
                          (status_before, -gen["ramp_up"]), (start, -pmax)], upper=0)
                grid.row([(output_before, 1), (p, -1),
                          (o, -gen["ramp_down"]), (stop, -pmin)], upper=0)
                for lookback, cost in gen["startup_cost_params"]:
                    window = range(max(1, t - int(lookback)), t)
                    grid.row([(charge, 1), (o, -cost)] +
                             [(at("commitment", gid, k), cost) for k in window],
                             lower=-cost * initial * max(0, int(lookback) - t + 1))
                generation.setdefault((gen["bus"], t), []).append((p, 1))
                output, selections = [], []
                for bid in gen["bids"]:
                    bid_id = bid["id"]
                    cap = bid["max_amount"]
                    sel = put("bid_selected", gid, bid_id, t, upper=1, integer=True)
                    amount = put("bid_output", gid, bid_id, t, upper=cap,
                                 cost=power_weight * bid["price"])
                    grid.row([(sel, 1), (o, -1)], upper=0)
                    grid.row([(amount, 1), (sel, -cap)], upper=0)
                    if output:
                        grid.row([(output[-1][0], 1), (sel, -prior_cap)], lower=0)
                        grid.row([(sel, 1), (selections[-1], -1)], upper=0)
                    output.append((amount, 1))
                    selections.append(sel)
                    prior_cap = cap
                grid.equality(output + [(p, -1)])
                if gen.get("heat_rate_coefficients") is not None:
                    junction = gen["gas_junction"]
                    zone = zone_by_junction[junction]
                    hr = gen["heat_rate_coefficients"]
                    fuel = grid.variable()
                    heat.setdefault((junction, t), []).append((fuel, -1))
                    ge_square(p, [(fuel, 1), (p, -hr["H_u1"]), (o, -hr["H_u0"])],
                              hr["H_u2"], pmax)
                    thresholds = [bid.get("gas_price_limit", price_max) for bid in gen["bids"]]
                    allowable = put("allowable_price", gid, t)
                    prior = 0
                    terms = [(allowable, 1)]
                    for sel, threshold in zip(selections, thresholds):
                        terms.append((sel, prior - threshold))
                        prior = threshold
                    grid.equality(terms)
                    # Prices have no cost or gas-market clearing equation. Their lower bound
                    # is feasible whenever any higher price could satisfy profitability.
                    price = at("gas_price", zone, t)
                    grid.row([(allowable, 1), (price, -1), (o, -price_max)], lower=-price_max)
                status_before, output_before = o, p

        for t in range(1, self.periods + 1):
            bus_terms = {}
            for bus in self.buses:
                bid = bus["id"]
                put("angle", bid, t, lower=bus["voltage_angle_lb"], upper=bus["voltage_angle_ub"])
                bus_terms[bid] = generation.get((bid, t), [])
            for line in self.lines:
                fr, to = line["from_bus"], line["to_bus"]
                limit = line["thermal_limit"]
                limit_angle = line["angle_diff_limit"]
                f = put("power_flow", line["id"], t, lower=-limit, upper=limit)
                angle_diff = [(at("angle", fr, t), 1), (at("angle", to, t), -1)]
                grid.row(angle_diff, lower=-limit_angle, upper=limit_angle)
                b = line["susceptance"]
                grid.equality([(f, 1)] + [(i, -b * v) for i, v in angle_diff])
                bus_terms[fr].append((f, -1))
                bus_terms[to].append((f, 1))
            for bus in self.buses:
                grid.equality(bus_terms[bus["id"]], bus["demand_profile"][t - 1])

            gas_balance = {}
            for junction in self.junctions:
                jid = junction["id"]
                demand = junction["gas_demand_profile"][t - 1]
                supply = put("gas_supply", jid, t, upper=float("inf") if junction["is_source"] else 0)
                satisfied = put("gas_satisfied", jid, t, upper=demand)
                shed = put("gas_shed", jid, t, upper=demand,
                           cost=gas_weight * junction["demand_shedding_cost"])
                put("pressure_squared", jid, t, lower=junction["pressure_lb_squared"],
                    upper=junction["pressure_ub_squared"])
                heat_terms = heat.get((jid, t), [])
                fuel = put("gas_for_power", jid, t, upper=float("inf") if heat_terms else 0)
                grid.row([(fuel, 1)] + heat_terms, lower=0)
                grid.equality([(satisfied, 1), (shed, 1)], demand)
                gas_balance[jid] = [(supply, 1), (satisfied, -1), (fuel, -1)]
                intervals = []
                if junction["is_source"]:
                    for interval in junction["supply_intervals"]:
                        amount = put("gas_supply_interval", jid, interval["id"], t,
                                     upper=interval["interval_ub"] - interval["interval_lb"],
                                     cost=gas_weight * interval["slope"])
                        intervals.append((amount, -1))
                grid.equality([(supply, 1)] + intervals)
            for connection in self.connections:
                fr, to = connection["from_junction"], connection["to_junction"]
                pi_fr, pi_to = at("pressure_squared", fr, t), at("pressure_squared", to, t)
                kind = connection["type"]
                coefficient = connection.get("weymouth_factor")
                cap = float("inf")
                if kind == "pipeline" and coefficient:
                    pressure_range = junctions[fr]["pressure_ub_squared"] - junctions[to]["pressure_lb_squared"]
                    cap = sqrt(max(0, pressure_range) / coefficient)
                flow = put("gas_flow", connection["id"], t, upper=cap)
                gas_balance[fr].append((flow, -1))
                gas_balance[to].append((flow, 1))
                if kind == "pipeline":
                    ge_square(flow, [(pi_fr, 1), (pi_to, -1)], coefficient, cap)
                elif kind in ("compressor", "valve", "control_valve"):
                    key = "compression" if kind == "compressor" else "control"
                    low, high = (connection[f"{key}_ratio_{bound}"] for bound in ("lb", "ub"))
                    grid.row([(pi_to, 1), (pi_fr, -(low**2))], lower=0)
                    grid.row([(pi_to, 1), (pi_fr, -(high**2))], upper=0)
                else:
                    raise ValueError(f"unrecognized gas connection type {kind!r}")
            for terms in gas_balance.values():
                grid.equality(terms)
        return grid, keys, quadratic, heat

    def solve(self, seconds=10.0, *, seed=41):
        if not isfinite(seconds) or seconds < 0:
            raise ValueError("seconds must be finite and nonnegative")
        deadline = perf_counter() + seconds
        if seconds == 0:
            return None
        grid, keys, _, _ = self._model(32)
        x = grid.solve(deadline - perf_counter(), seed)
        if x is None:
            return None
        solution = {key: float(x[column]) for key, column in keys.items()}
        return {"decisions": solution, "objective": self.check(solution)}

    def check(self, decisions):
        """Check the exact nonlinear inequalities and objective from the witness."""
        grid, keys, square_constraints, heat = self._model(0, fixed_prices=False)
        if set(keys) != set(decisions):
            raise ValueError("gas and power decision keys are incomplete or unexpected")
        values = [0.0] * len(grid.cost)
        for key, i in keys.items():
            if type(decisions[key]) not in (int, float) or not isfinite(decisions[key]):
                raise ValueError(f"{key} must be finite")
            values[i] = decisions[key]
        for variable, other, coefficient in square_constraints:
            if len(other) == 3:
                fuel = other[0][0]
                values[fuel] = coefficient * values[variable] ** 2 - sum(
                    weight * values[column] for column, weight in other[1:]
                )
            else:
                lhs = sum(weight * values[column] for column, weight in other)
                rhs = coefficient * values[variable] ** 2
                if lhs < rhs and not isclose(lhs, rhs, abs_tol=1e-5, rel_tol=1e-8):
                    raise ValueError("quadratic pipeline pressure drop is violated")
        for key, terms in heat.items():
            available = decisions[("gas_for_power", *key)]
            required = -sum(weight * values[column] for column, weight in terms)
            if available + 1e-5 < required:
                raise ValueError(f"quadratic gas consumption is violated at {key}")
        grid.check(values)
        return grid.objective(values)
