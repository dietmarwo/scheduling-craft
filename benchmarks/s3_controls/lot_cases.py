"""Deterministic planted controls for multi-machine lot-sizing comparisons."""
import json
from itertools import product
from random import Random


def generate_cases():
    cases = []
    for machines, items, periods, draw in product((1, 2, 4), (2, 3, 5), (4, 8), range(4)):
        case_id = f"m{machines}-i{items}-t{periods}-d{draw}"
        rng = Random(f"frontieror-p1-lot-2026-12-17/{case_id}")
        tight = draw % 2 == 1
        demands = [[0.0] * periods for _ in range(items)]
        produced = [[0.0] * periods for _ in range(items)]
        machine_data, schedules = [], []
        for k in range(machines):
            setup_times = [[0 if i == j else rng.randint(1, 4) / 8
                            for j in range(items)] for i in range(items)]
            setup_costs = [[0 if i == j else rng.randint(1, 12) / 4
                            for j in range(items)] for i in range(items)]
            state = initial = k % items
            plant, parameters = [], []
            for t in range(periods):
                item = (k + t + 1) % items
                processing = [rng.randint(4, 9) / 4 for _ in range(items)]
                a, b = rng.randint(2, 7) / 4, rng.randint(2, 8) / 4
                visits = [dict(item=state, quantity=a), dict(item=item, quantity=b)]
                # A true idle period still carries a setup state.
                if machines > 1 and k and (k + t + draw) % 7 == 0:
                    visits = []
                use = 0.0
                for lot in visits:
                    j, q = lot["item"], lot["quantity"]
                    use += q * processing[j] + setup_times[state][j]
                    produced[j][t] += q
                    later = min(periods - 1, t + rng.choice([0, 0, 0, 1]))
                    demands[j][later] += q
                    state = j
                slack = rng.choice([0, 1 / 16, 1 / 8]) if tight else rng.randint(4, 12) / 4
                limits = [1] * items
                if (t + k + draw) % 4 == 0:
                    limits[state] = 2
                parameters.append(dict(capacity=use + slack, processing_times=processing,
                                       setup_limits=limits))
                plant.append(visits)
            machine_data.append(dict(periods=parameters, setup_times=setup_times,
                                     setup_costs=setup_costs))
            schedules.append(dict(initial_item=initial, periods=plant))
        limits = [[quantity + (0.25 if tight else 2.0)
                   for quantity in row] for row in produced]
        instance = dict(demands=demands, holding_costs=[rng.randint(1, 9) / 4 for _ in range(items)],
                        minimum_lots=[0.5] * items, production_limits=limits, machines=machine_data)
        cases.append(dict(id=case_id, split="development" if draw < 2 else "confirmation",
                          tight=tight, instance=instance, planted=dict(machines=schedules)))
    return cases


if __name__ == "__main__":
    print(json.dumps(generate_cases(), indent=2, allow_nan=False))
