from random import Random
import pytest
import scheduling_craft as sc
from validation.reference import balance, optimal_balance, optimal_two_machine_tardiness


def test_1000_relocations_and_rollbacks():
    rng = Random(41)
    for _ in range(1000):
        durations = [rng.randint(1, 1000) for _ in range(rng.randint(2, 55))]
        count = rng.randint(2, 9)
        problem = sc.parallel.LoadBalance(durations, count)
        rows = [[] for _ in range(count)]
        for i in range(len(durations)):
            rows[rng.randrange(count)].append(i)
        start = [list(row) for row in rows]
        score = lambda: sc.check(problem, {"assignment": rows}).objective
        old = score()
        a = rng.choice([k for k in range(count) if rows[k]])
        b = (a + rng.randrange(1, count)) % count
        position = rng.randrange(len(rows[a]))
        duration = durations[rows[a][position]]
        difference = sum(durations[i] for i in rows[b]) - sum(durations[i] for i in rows[a])
        delta = 2 * duration * (duration + difference)
        rows[b].append(rows[a].pop(position))
        new = score()
        assert new == pytest.approx(balance(durations, rows))
        assert (new**2 - old**2) * (sum(durations) / count)**2 == pytest.approx(delta, abs=1e-6)
        rows[a].insert(position, rows[b].pop())
        assert rows == start and score() == old


def test_exhaustive_parallel():
    rng = Random(9)
    for _ in range(18):
        d = [rng.randint(1, 18) for _ in range(6)]
        m = rng.choice([2, 3])
        r = sc.solve(sc.parallel.LoadBalance(d, m))
        assert r.objective == pytest.approx(optimal_balance(d, m))
        jobs = [dict(processing_time=t, weight=rng.randint(1, 5),
                     due_date=rng.randint(0, 30)) for t in d[:5]]
        horizon = sum(d[:5]) // 2 + rng.randint(0, 12)
        r = sc.solve(sc.parallel.WeightedTardiness(jobs, 2, horizon))
        assert r.objective == optimal_two_machine_tardiness(jobs, horizon)
