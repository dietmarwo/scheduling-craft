"""Optional node-indexed asset planning and representative-day dispatch."""
from dataclasses import dataclass
from math import isfinite
from time import perf_counter

import numpy as np

from ._energy_linear import LinearModel


GEN_FIELDS = ("commitment", "startup", "power", "reserve")
LINE_FIELDS = ("forward", "backward")
STORE_FIELDS = ("withdrawal", "injection", "stored")
FIELDS = (*GEN_FIELDS, *LINE_FIELDS, *STORE_FIELDS)
FAMILIES = ("generators", "lines", "storage")


@dataclass
class ExpansionTree:
    buses: list
    generators: list
    lines: list
    storage: list
    nodes: list
    days: list
    peak_demand: dict
    reserve_fraction: float
    adequacy_margin: float

    def _prepare(self):
        if not self.buses or len(set(self.buses)) != len(self.buses):
            raise ValueError("buses must be nonempty and unique")
        if not self.nodes or not self.days:
            raise ValueError("nodes and representative days must be nonempty")
        if self.reserve_fraction < 0 or self.adequacy_margin < 0:
            raise ValueError("reserve requirements must be nonnegative")
        self._assets = (self.generators, self.lines, self.storage)
        self._node_ids = set()
        self._day_ids = set()
        self._bus_index = {bus: index for index, bus in enumerate(self.buses)}
        self._peak = np.array([self.peak_demand.get(bus, 0.0) for bus in self.buses])
        self._gen_bus = np.array([self._bus_index[g["bus"]] for g in self.generators], dtype=int)
        self._line_from = np.array([self._bus_index[l["from_bus"]] for l in self.lines], dtype=int)
        self._line_to = np.array([self._bus_index[l["to_bus"]] for l in self.lines], dtype=int)
        self._stor_bus = np.array([self._bus_index[s["bus"]] for s in self.storage], dtype=int)
        self._maximum = self._array(self.generators, "maximum")
        self._minimum = self._array(self.generators, "minimum")
        self._ramp = self._array(self.generators, "ramp")
        self._cap = (self._maximum, self._array(self.lines, "capacity"), self._array(self.storage, "capacity"))
        self._loss = self._array(self.lines, "loss")
        self._eff = self._array(self.storage, "efficiency")
        self._dur_on = self._array(self.generators, "min_on", dtype=int)
        self._dur_off = self._array(self.generators, "min_off", dtype=int)
        self._fixed_cost = self._array(self.generators, "fixed_cost")
        self._start_cost = self._array(self.generators, "start_cost")
        self._marginal = self._array(self.generators, "marginal_cost")
        self._derated = self._maximum * self._array(self.generators, "derating")
        self._existing = tuple(self._array(assets, "existing", dtype=bool) for assets in self._assets)
        self._capital = tuple(self._array(assets, "capital_cost") for assets in self._assets)
        self._without_commitment_cost = (self._minimum == 0) & (self._fixed_cost == 0) & (self._start_cost == 0)
        if np.any(self._peak < 0) or np.any(self._minimum < 0) or np.any(self._minimum > self._maximum):
            raise ValueError("invalid demand or generation capacities")
        if np.any(self._loss < 0) or np.any(self._loss >= 1) or np.any(self._eff <= 0) or np.any(self._eff > 1):
            raise ValueError("invalid line losses or storage efficiencies")
        if np.any(self._ramp < 0) or np.any(self._dur_on < 0) or np.any(self._dur_off < 0):
            raise ValueError("invalid generator ramp or duration")
        if any(np.any(values < 0) for values in (*self._cap, *self._capital, self._derated)):
            raise ValueError("capacities, derating and capital costs must be nonnegative")
        for assets in self._assets:
            if len({asset["id"] for asset in assets}) != len(assets):
                raise ValueError("asset identifiers must be unique in their family")
        roots = 0
        for node in self.nodes:
            if node["id"] in self._node_ids:
                raise ValueError("duplicate tree node")
            if node["parent"] is None:
                roots += 1
            elif node["parent"] not in self._node_ids:
                raise ValueError("a tree node must follow its parent")
            if not 0 <= node["probability"] <= 1 or not isfinite(node["demand_factor"]) or node["demand_factor"] < 0:
                raise ValueError("invalid node probability or demand factor")
            if not isfinite(node["capital_factor"]) or node["capital_factor"] < 0:
                raise ValueError("invalid node capital factor")
            self._node_ids.add(node["id"])
        if roots != 1:
            raise ValueError("exactly one scenario tree root is required")
        for day in self.days:
            if day["id"] in self._day_ids or not day["scenarios"]:
                raise ValueError("days must have unique ids and at least one sample")
            self._day_ids.add(day["id"])

    @staticmethod
    def _array(records, name, dtype=float):
        values = np.array([record[name] for record in records], dtype=dtype)
        if not np.all(np.isfinite(values)):
            raise ValueError(f"{name} must be finite")
        return values

    def _required(self, node):
        return (1 + self.adequacy_margin) * node["demand_factor"] * self._peak.sum()

    def _invest(self, deadline, seed):
        """Choose cheapest build timing that satisfies every node's reserve margin."""
        if all(self._derated @ self._existing[0] + 1e-7 >= self._required(n) for n in self.nodes):
            return {
                node["id"]: tuple(np.zeros(len(assets), dtype=np.int8) for assets in self._assets)
                for node in self.nodes
            }
        model = LinearModel()
        from_node = {}
        build = {}
        candidates = np.flatnonzero(~self._existing[0])
        for node in self.nodes:
            nid = node["id"]
            parent = node["parent"]
            states = {}
            for g in candidates:
                col = model.variable(upper=1, integer=True,
                                     cost=node["probability"] * node["capital_factor"] * self._capital[0][g])
                states[g] = model.variable(upper=1)
                build[nid, g] = col
                row = [(states[g], 1), (col, -1)]
                if parent is not None:
                    row.append((from_node[parent][g], -1))
                model.equality(row)
            from_node[nid] = states
            model.row([(states[g], self._derated[g]) for g in candidates],
                      lower=self._required(node) - self._derated @ self._existing[0])
        values = model.solve(deadline - perf_counter(), seed)
        if values is None:
            return None
        result = {}
        for node in self.nodes:
            nid = node["id"]
            arrays = tuple(np.zeros(len(assets), dtype=np.int8) for assets in self._assets)
            for g in candidates:
                arrays[0][g] = round(values[build[nid, g]])
            result[nid] = arrays
        return result

    def _availability(self, investments):
        if set(investments) != self._node_ids:
            raise ValueError("node investment keys must cover the complete tree")
        available = {}
        investment_value = 0.0
        for node in self.nodes:
            nid = node["id"]
            parent = node["parent"]
            parent_assets = self._existing if parent is None else available[parent]
            current = investments[nid]
            if len(current) != len(FAMILIES):
                raise ValueError("incorrect investment families")
            built = []
            for assets, prior, new, costs in zip(self._assets, parent_assets, current, self._capital):
                new = np.asarray(new)
                if new.shape != (len(assets),) or np.any((new != 0) & (new != 1)):
                    raise ValueError("invalid investment vector")
                if np.any(prior & (new == 1)):
                    raise ValueError("investment repeats along a tree path")
                built.append(prior | (new == 1))
                investment_value += node["probability"] * node["capital_factor"] * float(costs @ new)
            if self._derated @ built[0] + 1e-5 < self._required(node):
                raise ValueError("inadequate derated capacity")
            available[nid] = tuple(built)
        return available, investment_value

    def _conditions(self, node, sample):
        load = np.asarray(sample["demand_profile"], dtype=float)
        if not len(load) or not np.all(np.isfinite(load)) or np.any(load < 0):
            raise ValueError("invalid demand profile")
        demand = np.outer(load * node["demand_factor"], self._peak)
        caps = np.tile(self._maximum, (len(load), 1))
        for g, asset in enumerate(self.generators):
            tag = asset.get("profile")
            if tag is not None:
                profile = np.asarray(sample["availability"][tag])
                if len(profile) != len(load) or not np.all(np.isfinite(profile)) or np.any(profile < 0):
                    raise ValueError("invalid generator availability profile")
                caps[:, g] *= profile
        return demand, caps

    def _empty(self, hours):
        return {
            field: np.zeros((hours, len(assets)))
            for fields, assets in zip((GEN_FIELDS, LINE_FIELDS, STORE_FIELDS), self._assets)
            for field in fields
        }

    def _local_dispatch(self, demand, caps, availability):
        """Try a fast local balancing schedule using generators with free online state."""
        hours = len(demand)
        eligible = np.flatnonzero(self._without_commitment_cost & availability[0])
        block = self._empty(hours)
        power, reserve = block["power"], block["reserve"]
        left_power = demand.copy()
        left_reserve = demand * self.reserve_fraction
        for g in sorted(eligible, key=lambda g: self._marginal[g]):
            bus = self._gen_bus[g]
            capacity = np.minimum(caps[:, g], self._maximum[g])
            # Bounding all hourly output by the ramp gives a feasible path for any demand.
            power[:, g] = np.minimum(left_power[:, bus], np.minimum(capacity, self._ramp[g]))
            left_power[:, bus] -= power[:, g]
            reserve[:, g] = np.minimum(left_reserve[:, bus], capacity - power[:, g])
            left_reserve[:, bus] -= reserve[:, g]
        if np.max(left_power) > 1e-6 or np.max(left_reserve) > 1e-6:
            return None
        block["commitment"][:, eligible] = 1
        block["startup"][0, eligible] = 1
        return block

    def _start_fixed(self, worst_demand, available, hours, seed):
        """Build a reusable dispatch LP with fixed commitment."""
        model = LinearModel()
        committed = available[0].copy()
        max_exports = np.zeros(len(self.buses))
        np.add.at(max_exports, self._line_from, self._cap[1] * available[1])
        np.add.at(max_exports, self._line_to, self._cap[1] * available[1])
        np.add.at(max_exports, self._stor_bus, self._cap[2] * available[2])
        room = worst_demand.min(axis=0) + max_exports
        for g in np.argsort(self._marginal):
            bus = self._gen_bus[g]
            if available[0][g]:
                if self._minimum[g] > room[bus] + 1e-7:
                    committed[g] = False
                else:
                    room[bus] -= self._minimum[g]
        gens, lines, stores = [np.flatnonzero(x) for x in (committed, *available[1:])]
        profiles = [i for i, g in enumerate(gens) if self.generators[g].get("profile") is not None]
        signed = (self._loss == 0) & available[1]
        ix = {f: np.full(x.shape, -1, dtype=np.int32) for f, x in self._empty(hours).items()}
        demand_rows, reserve_rows = [], []
        for h in range(hours):
            balance = [[] for _ in self.buses]
            generation = [[] for _ in self.buses]
            for g in gens:
                p = model.variable(lower=self._minimum[g], upper=self._maximum[g], cost=self._marginal[g])
                ix["power"][h, g] = p
                if h and self._ramp[g] < self._maximum[g]:
                    model.row([(p, 1), (ix["power"][h - 1, g], -1)],
                              lower=-self._ramp[g], upper=self._ramp[g])
                bus = self._gen_bus[g]
                balance[bus].append((p, 1))
                generation[bus].append((p, 1))
            for l in lines:
                fr, to = self._line_from[l], self._line_to[l]
                cap = self._cap[1][l]
                if signed[l]:
                    flow = model.variable(lower=-cap, upper=cap)
                    ix["forward"][h, l] = flow
                    balance[fr].append((flow, -1))
                    balance[to].append((flow, 1))
                else:
                    forward = model.variable(upper=cap)
                    backward = model.variable(upper=cap)
                    ix["forward"][h, l], ix["backward"][h, l] = forward, backward
                    balance[fr].extend([(forward, -1), (backward, 1 - self._loss[l])])
                    balance[to].extend([(forward, 1 - self._loss[l]), (backward, -1)])
            for z in stores:
                cap = self._cap[2][z]
                stored = model.variable(upper=cap if h else 0)
                withdrawal = model.variable(upper=cap)
                injection = model.variable(upper=cap)
                ix["stored"][h, z], ix["withdrawal"][h, z], ix["injection"][h, z] = stored, withdrawal, injection
                balance[self._stor_bus[z]].extend([(withdrawal, 1), (injection, -1)])
                model.row([(withdrawal, 1), (stored, -1)], upper=0)
                if h:
                    model.equality([(stored, 1), (ix["stored"][h - 1, z], -1),
                                    (ix["withdrawal"][h - 1, z], 1),
                                    (ix["injection"][h - 1, z], -self._eff[z])])
            for bus in range(len(self.buses)):
                demand_rows.append(len(model.row_lower))
                model.equality(balance[bus])
                reserve_rows.append(len(model.row_lower))
                model.row(generation[bus], upper=0)
        runner = model.runner(seed)
        rows = np.array([*demand_rows, *reserve_rows], dtype=np.int32)
        lower = np.concatenate([np.zeros(len(demand_rows)), np.full(len(reserve_rows), -np.inf)])
        upper = np.zeros(len(rows))
        return model, runner, ix, committed, gens, rows, lower, upper, profiles, signed

    def _fixed_dispatch(self, template, demand, caps, availability, seconds):
        model, runner, ix, committed, gens, rows, lower, upper, profiles, signed = template
        count = demand.size
        effective = caps[:, gens].copy()
        candidates = ~self._existing[0][gens]
        effective[:, candidates] = np.minimum(effective[:, candidates], self._maximum[gens[candidates]])
        headroom = np.zeros(demand.T.shape)
        np.add.at(headroom, self._gen_bus[gens], effective.T)
        lower[:count] = upper[:count] = demand.ravel()
        upper[count:] = (headroom.T - demand * self.reserve_fraction).ravel()
        runner.changeRowsBounds(len(rows), rows, lower, upper)
        if profiles:
            renewable = gens[profiles]
            if np.any(effective[:, profiles] < self._minimum[renewable]):
                return None
            columns = np.ascontiguousarray(ix["power"][:, renewable].ravel())
            runner.changeColsBounds(len(columns), columns, np.tile(self._minimum[renewable], len(demand)),
                                    np.ascontiguousarray(effective[:, profiles].ravel()))
        x = model.run(runner, seconds)
        if x is None:
            return None
        block = self._empty(len(demand))
        for field, columns in ix.items():
            mask = columns >= 0
            block[field][mask] = x[columns[mask]]
        block["backward"][:, signed] = np.maximum(0, -block["forward"][:, signed])
        block["forward"][:, signed] = np.maximum(0, block["forward"][:, signed])
        block["commitment"][:, committed] = 1
        block["startup"][0, committed] = 1
        reserve_left = demand * self.reserve_fraction
        for k, g in enumerate(gens):
            bus = self._gen_bus[g]
            take = np.minimum(reserve_left[:, bus], np.maximum(0, effective[:, k] - block["power"][:, g]))
            block["reserve"][:, g] = take
            reserve_left[:, bus] -= take
        return block

    def _operational_model(self, demand, caps, availability, flexible=False):
        model = LinearModel()
        hours = len(demand)
        ix = self._empty(hours)
        ix = {field: np.full_like(value, -1, dtype=np.int32) for field, value in ix.items()}
        gens, lines, stores = [np.flatnonzero(group) for group in availability]
        reserve = self.reserve_fraction * demand
        for h in range(hours):
            balance = [[] for _ in self.buses]
            reserve_balance = [[] for _ in self.buses]
            for g in gens:
                pcap = caps[h, g]
                if not self._existing[0][g]:
                    pcap = min(pcap, self._maximum[g])
                free = self._without_commitment_cost[g]
                p = model.variable(upper=pcap, cost=self._marginal[g])
                s = model.variable(upper=pcap)
                ix["power"][h, g], ix["reserve"][h, g] = p, s
                if free:
                    model.row([(p, 1), (s, 1)], upper=pcap)
                else:
                    on = model.variable(1 if not flexible else 0, upper=1,
                                        cost=self._fixed_cost[g], integer=flexible)
                    start = model.variable(upper=1, cost=self._start_cost[g])
                    ix["commitment"][h, g], ix["startup"][h, g] = on, start
                    model.row([(p, 1), (s, 1), (on, -pcap)], upper=0)
                    model.row([(p, 1), (on, -self._minimum[g])], lower=0)
                    transition = [(on, 1), (start, -1)]
                    if h > 0:
                        prev = ix["commitment"][h - 1, g]
                        transition.append((prev, -1))
                        if flexible:
                            for k in range(max(1, h - self._dur_on[g] + 1), h):
                                model.row([(on, 1), (ix["commitment"][k, g], -1),
                                           (ix["commitment"][k - 1, g], 1)], lower=0)
                            for k in range(max(1, h - self._dur_off[g] + 1), h):
                                model.row([(on, 1), (ix["commitment"][k, g], -1),
                                           (ix["commitment"][k - 1, g], 1)], upper=1)
                    model.row(transition, upper=0)
                if h > 0:
                    ramp = self._ramp[g]
                    if ramp < pcap or ramp < caps[h - 1, g]:
                        model.row([(p, 1), (ix["power"][h - 1, g], -1)], lower=-ramp, upper=ramp)
                b = self._gen_bus[g]
                balance[b].append((p, 1))
                reserve_balance[b].append((s, 1))
            for l in lines:
                fr, to = self._line_from[l], self._line_to[l]
                upper = self._cap[1][l]
                forward = model.variable(upper=upper)
                backward = model.variable(upper=upper)
                ix["forward"][h, l], ix["backward"][h, l] = forward, backward
                balance[fr].extend([(forward, -1), (backward, 1 - self._loss[l])])
                balance[to].extend([(forward, 1 - self._loss[l]), (backward, -1)])
            for z in stores:
                b = self._stor_bus[z]
                cap = self._cap[2][z]
                stored = model.variable(upper=cap if h else 0)
                withdrawal = model.variable(upper=cap)
                injection = model.variable(upper=cap)
                ix["stored"][h, z], ix["withdrawal"][h, z], ix["injection"][h, z] = stored, withdrawal, injection
                balance[b].extend([(withdrawal, 1), (injection, -1)])
                model.row([(withdrawal, 1), (stored, -1)], upper=0)
                if h:
                    model.equality([(stored, 1), (ix["stored"][h - 1, z], -1),
                                    (ix["withdrawal"][h - 1, z], 1),
                                    (ix["injection"][h - 1, z], -self._eff[z])])
            for b in range(len(self.buses)):
                model.equality(balance[b], demand[h, b])
                if reserve[h, b] or reserve_balance[b]:
                    model.row(reserve_balance[b], lower=reserve[h, b])
        return model, ix

    def _dispatch(self, demand, caps, availability, seconds, seed, flexible=False):
        start = perf_counter()
        model, ix = self._operational_model(demand, caps, availability, flexible)
        result = model.solve(seconds - (perf_counter() - start), seed, gap=0.01)
        if result is None:
            return None
        block = self._empty(len(demand))
        for field, columns in ix.items():
            mask = columns >= 0
            block[field][mask] = result[columns[mask]]
        free = self._without_commitment_cost & availability[0]
        block["commitment"][:, free] = 1
        block["startup"][0, free] = 1
        # Startup costs are nonnegative. Canonicalize their epigraph witnesses.
        block["startup"][0, :] = block["commitment"][0, :]
        block["startup"][1:, :] = np.maximum(0, np.diff(block["commitment"], axis=0))
        return block

    def _block_cost(self, block):
        return float(np.sum(block["commitment"] @ self._fixed_cost
                            + block["startup"] @ self._start_cost
                            + block["power"] @ self._marginal))

    def _check_block(self, demand, caps, availability, block):
        if set(block) != set(FIELDS):
            raise ValueError("incomplete daily operational witness")
        tolerance = 1e-5

        def le(lhs, rhs, label):
            if np.any(lhs > rhs + tolerance):
                raise ValueError(f"{label} is violated")

        def equal(lhs, rhs, label):
            if np.any(np.abs(lhs - rhs) > tolerance):
                raise ValueError(f"{label} is violated")

        for fields, assets, built in zip((GEN_FIELDS, LINE_FIELDS, STORE_FIELDS), self._assets, availability):
            for field in fields:
                values = block[field]
                if values.shape != (len(demand), len(assets)) or not np.all(np.isfinite(values)):
                    raise ValueError(f"invalid {field} dimensions or non-finite entries")
                le(-values, 0, field)
                equal(values[:, ~built], 0, field)
        on, start, power, reserve = (block[field] for field in GEN_FIELDS)
        forward, backward = (block[field] for field in LINE_FIELDS)
        withdraw, inject, stored = (block[field] for field in STORE_FIELDS)
        equal(on, np.round(on), "commitment integrality")
        equal(start, np.round(start), "startup integrality")
        le(on, 1, "commitment upper bound")
        le(start, 1, "startup upper bound")
        le(on[0], start[0], "initial startup")
        change = np.diff(on, axis=0)
        le(change, start[1:], "startup transition")
        for h, g in np.argwhere(change > tolerance):
            le(1, on[h + 1:h + 1 + self._dur_on[g], g], "minimum up time")
        for h, g in np.argwhere(change < -tolerance):
            le(on[h + 1:h + 1 + self._dur_off[g], g], 0, "minimum down time")
        le(on * self._minimum, power, "minimum generation")
        le(power + reserve, caps * on, "available generation")
        le((power + reserve)[:, ~self._existing[0]], self._maximum[~self._existing[0]], "candidate capacity")
        le(np.abs(np.diff(power, axis=0)), self._ramp, "ramp")
        le(forward, self._cap[1], "forward transmission limit")
        le(backward, self._cap[1], "backward transmission limit")
        le(withdraw, stored, "storage withdrawal")
        le(stored, self._cap[2], "storage capacity")
        equal(stored[0], 0, "initial storage")
        equal(stored[1:], stored[:-1] + inject[:-1] * self._eff - withdraw[:-1], "storage recurrence")
        delivered = np.zeros(demand.T.shape)
        sr = np.zeros_like(delivered)
        np.add.at(delivered, self._gen_bus, power.T)
        np.add.at(sr, self._gen_bus, reserve.T)
        np.add.at(delivered, self._line_from, ((1 - self._loss) * backward - forward).T)
        np.add.at(delivered, self._line_to, ((1 - self._loss) * forward - backward).T)
        np.add.at(delivered, self._stor_bus, (withdraw - inject).T)
        equal(delivered.T, demand, "nodal power balance")
        le(self.reserve_fraction * demand, sr.T, "nodal spinning reserve")
        return self._block_cost(block)

    def witness_entries(self):
        """Return the exact count of scalar operating decisions to serialize."""
        width = 4 * len(self.generators) + 2 * len(self.lines) + 3 * len(self.storage)
        hours = sum(len(sample["demand_profile"]) for day in self.days for sample in day["scenarios"])
        return len(self.nodes) * hours * width

    def solve(self, seconds=10.0, *, seed=41):
        if not isfinite(seconds) or seconds < 0:
            raise ValueError("seconds must be finite and nonnegative")
        deadline = perf_counter() + seconds
        if seconds == 0:
            return None
        self._prepare()
        investments = self._invest(deadline, seed)
        if investments is None:
            return None
        available, investment_cost = self._availability(investments)
        cases = []
        blocks = {}
        objectives = {}
        for node in self.nodes:
            nid = node["id"]
            for day in self.days:
                count = len(day["scenarios"])
                for s, sample in enumerate(day["scenarios"]):
                    key = (nid, day["id"], s)
                    demand, caps = self._conditions(node, sample)
                    baseline = self._local_dispatch(demand, caps, available[nid])
                    if baseline is not None:
                        blocks[key] = baseline
                        objectives[key] = self._check_block(demand, caps, available[nid], baseline)
                    cases.append((key, demand, caps, node["probability"] / (len(self.days) * count)))
        # Complete the witness before improving already feasible blocks.
        cases.sort(key=lambda case: (case[0] in blocks, case[0][:2], np.sum(case[1])))
        minimum_profiles = {}
        for key, demand, _, _ in cases:
            group = key[0], len(demand)
            if group in minimum_profiles:
                minimum_profiles[group] = np.minimum(minimum_profiles[group], demand)
            else:
                minimum_profiles[group] = demand
        templates = {}
        pending_improvements = []
        for i, (key, demand, caps, weight) in enumerate(cases):
            remaining = deadline - perf_counter()
            if remaining <= 0:
                break
            nid = key[0]
            assets = available[nid]
            group = nid, len(demand)
            new_template = group not in templates
            if new_template:
                templates[group] = self._start_fixed(minimum_profiles[group], assets, len(demand), seed)
            slice_time = max(0.4 if new_template else 0.04, (deadline - perf_counter()) / (len(cases) - i))
            trial = self._fixed_dispatch(templates[group], demand, caps, assets, min(remaining, slice_time))
            if trial is None and key not in blocks:
                trial = self._dispatch(demand, caps, assets, deadline - perf_counter(), seed, flexible=True)
            if trial is not None:
                value = self._check_block(demand, caps, assets, trial)
                if key not in blocks or value < objectives[key]:
                    blocks[key], objectives[key] = trial, value
            else:
                pending_improvements.append((key, demand, caps))
        for key, demand, caps in pending_improvements:
            remaining = deadline - perf_counter()
            if remaining <= 0:
                break
            trial = self._fixed_dispatch(templates[key[0], len(demand)], demand, caps, available[key[0]], remaining)
            if trial is not None:
                value = self._check_block(demand, caps, available[key[0]], trial)
                if key not in blocks or value < objectives[key]:
                    blocks[key], objectives[key] = trial, value
        if len(blocks) != len(cases):
            return None
        # Evaluate small-instance asset moves only with complete operating witnesses.
        candidates = []
        for node in self.nodes:
            if node["parent"] is None and len(self.nodes) == 1 and len(self.generators) <= 20:
                nid = node["id"]
                for f, assets in enumerate(self._assets):
                    for index in np.flatnonzero(~self._existing[f]):
                        candidates.append((self._capital[f][index] * node["capital_factor"] * node["probability"],
                                           nid, f, index))
        current = investment_cost + sum(weight * objectives[key] for key, _, _, weight in cases)
        candidates.sort()
        cursor = 0
        while cursor < len(candidates) and perf_counter() < deadline:
            addition, nid, family, index = candidates[cursor]
            cursor += 1
            removing = bool(available[nid][family][index])
            if not removing and addition + investment_cost >= current:
                continue
            alternative = {nid: tuple(x.copy() for x in investments[nid])}
            alternative[nid][family][index] = int(not removing)
            try:
                other_available, other_capital = self._availability(alternative)
            except ValueError:
                # A proposed retirement from the investment plan can violate adequacy.
                continue
            trial_templates = {}
            trial_blocks = {}
            trial_objectives = {}
            for key, demand, caps, weight in cases:
                remaining = deadline - perf_counter()
                if remaining <= 0:
                    break
                group = nid, len(demand)
                if group not in trial_templates:
                    trial_templates[group] = self._start_fixed(
                        minimum_profiles[group], other_available[nid], len(demand), seed
                    )
                trial = self._fixed_dispatch(trial_templates[group], demand, caps, other_available[nid], remaining)
                value = float("inf") if trial is None else self._check_block(demand, caps, other_available[nid], trial)
                if value > objectives[key]:
                    try:
                        reused = self._check_block(demand, caps, other_available[nid], blocks[key])
                    except ValueError:
                        # Removing an asset may make the current dispatch unavailable.
                        pass
                    else:
                        value, trial = reused, blocks[key]
                if trial is None and removing:
                    trial = self._dispatch(demand, caps, other_available[nid], min(0.1, remaining), seed,
                                           flexible=True)
                    if trial is not None:
                        value = self._check_block(demand, caps, other_available[nid], trial)
                if trial is None:
                    break
                trial_blocks[key], trial_objectives[key] = trial, value
            if len(trial_blocks) == len(cases):
                cost = other_capital + sum(weight * trial_objectives[key] for key, _, _, weight in cases)
                if cost < current:
                    current = cost
                    investments, investment_cost = alternative, other_capital
                    blocks, objectives, available = trial_blocks, trial_objectives, other_available
                    cursor = 0
        if len(self.generators) <= 20:
            for i, (key, demand, caps, weight) in enumerate(cases):
                remaining = deadline - perf_counter()
                if remaining <= 0:
                    break
                slice_time = max(0.1, remaining / (len(cases) - i))
                trial = self._dispatch(demand, caps, available[key[0]], min(remaining, slice_time), seed, flexible=True)
                if trial is not None:
                    value = self._check_block(demand, caps, available[key[0]], trial)
                    if value < objectives[key]:
                        blocks[key], objectives[key] = trial, value
        objective = investment_cost + sum(weight * objectives[key] for key, _, _, weight in cases)
        return {"investments": investments, "blocks": blocks, "objective": objective}

    def check(self, solution):
        """Independently verify inheritance and every block's physical witness."""
        self._prepare()
        available, objective = self._availability(solution["investments"])
        blocks = solution["blocks"]
        expected = {
            (node["id"], day["id"], s)
            for node in self.nodes for day in self.days for s in range(len(day["scenarios"]))
        }
        if set(blocks) != expected:
            raise ValueError("solution must provide every scenario and day")
        for node in self.nodes:
            nid = node["id"]
            for day in self.days:
                weight = node["probability"] / (len(self.days) * len(day["scenarios"]))
                for s, sample in enumerate(day["scenarios"]):
                    demand, caps = self._conditions(node, sample)
                    objective += weight * self._check_block(demand, caps, available[nid], blocks[nid, day["id"], s])
        return objective
