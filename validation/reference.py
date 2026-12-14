"""Slow independent specifications for small problems. No solver dependency."""
from itertools import permutations, product
from math import sqrt


def balance(durations, rows):
    assert sorted(i for row in rows for i in row) == list(range(len(durations)))
    mean = sum(durations) / len(rows)
    if not mean:
        return 0.0
    return sqrt(sum((sum(durations[i] for i in row) - mean)**2 for row in rows)) / mean


def optimal_balance(durations, machines):
    assert len(durations) <= 10 and machines <= 3
    return min(balance(durations, [[i for i, k in enumerate(which) if k == m]
                                  for m in range(machines)])
               for which in product(range(machines), repeat=len(durations)))


def optimal_two_machine_tardiness(jobs, horizon):
    """Enumerate every sequence and every cut. Left shifting cannot hurt."""
    assert len(jobs) <= 7
    best = None
    for order in permutations(jobs):
        for k in range(len(jobs) + 1):
            cost = 0
            for row in (order[:k], order[k:]):
                t = 0
                for job in row:
                    t += job["processing_time"]
                    cost += job["weight"] * max(0, t - job["due_date"])
                if t > horizon:
                    break
            else:
                best = cost if best is None else min(cost, best)
    return best
