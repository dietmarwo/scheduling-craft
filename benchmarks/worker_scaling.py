"""Compare native one/two-worker search with independent four/eight-worker portfolios.

Run from the repository root with ``python -m benchmarks.worker_scaling``.
The cached instances and the CSV output are external to the solver package.
"""

import argparse
import csv
import hashlib
import json
import os
import platform
from concurrent.futures import ThreadPoolExecutor
from dataclasses import asdict, dataclass
from math import isclose, isfinite
from pathlib import Path
from random import Random
from threading import Timer
from time import perf_counter, process_time

import scheduling_craft as sc

from .s3_controls.campaign_energy import tree_case
from .s3_controls.campaign_roster import crew_case
from .s3_controls.lot_cases import generate_cases as lot_cases


WORKERS = (1, 2, 4, 8)
BUDGETS = ("fixed-total", "fixed-per-worker", "time-only")
SEED_STEP = 0x9E3779B97F4A7C15
PORTFOLIO_RESERVE_FRACTION = .08
PORTFOLIO_RESERVE_CAP_S = .100
MODELS = {
    "quay_calls": (sc.terminal.QuayCalls, "min"),
    "cyclic_berth": (sc.terminal.CyclicBerth, "min"),
    "lot_sizing": (sc.project.LotSizing, "min"),
    "crew_roster": (sc.roster.CrewRoster, "min"),
    "tree_profit": (sc.energy.TreeProfit, "max"),
}


def quay_case(seed):
    rng = Random(seed)
    ports = [dict(length=14, fixed=[dict(position=2, length=4, start=2, duration=4)]),
             dict(length=15, fixed=[dict(position=5, length=4, start=5, duration=5)])]
    ships = []
    for i in range(22):
        wave = (i % 4) * 3
        calls = [dict(port=(i + k) % 2, ideal_position=rng.randint(1, 10),
                      minimum_handling=rng.randint(2, 4), earliest=wave + 4 * k + rng.randint(0, 2),
                      expected_finish=wave + 7 + 7 * k, latest_finish=wave + 13 + 8 * k)
                 for k in range(2)]
        ships.append(dict(length=rng.randint(2, 5), calls=calls,
                          sailing=[[dict(duration=2, cost=rng.randint(3, 7)),
                                    dict(duration=4, cost=1)]]))
    return sc.terminal.QuayCalls(ports, ships, .25, 2, 2, 3, 5)


def cyclic_case(seed):
    rng = Random(seed)
    periods, count, berths = 18, 12, 3
    vessels = []
    for i in range(count):
        anchor = (1, 5, 9, 16)[i // berths]
        lo = max(0, anchor - rng.randint(1, 3))
        vessels.append(dict(feasible_window=[lo, anchor + rng.randint(5, 7)],
                            expected_window=[anchor, anchor + 3], time_weight=rng.randint(2, 9),
                            loading=2 * rng.randint(3, 8), unloading=rng.randint(2, 6),
                            yard_blocks=rng.randint(1, 2), profiles=[[1, 2, 1], [3, 2]]))
    return sc.terminal.CyclicBerth([rng.randint(5, 8) for _ in range(periods)],
                                  [[rng.randint(1, 11) for _ in range(berths)] for _ in range(2 * count)],
                                  [rng.randint(1, 9) for _ in range(berths)], .125, vessels)


def generate_suite():
    lots = {case["id"]: case["instance"] for case in lot_cases()}
    for seed in (101, 102, 103):
        lot_id = f"m2-i3-t8-d{seed - 101}"
        cases = [(f"quay-22-{seed}", quay_case(seed)),
                 (f"cyclic-12-{seed}", cyclic_case(seed)),
                 (f"lot-{lot_id}", sc.project.LotSizing(**lots[lot_id])),
                 (f"crew-{seed}", crew_case(seed)),
                 (f"tree-{seed}", tree_case(seed))]
        for case_id, problem in cases:
            yield dict(case_id=case_id, model=problem.model, problem=asdict(problem))


def instance_digest(instance):
    data = json.dumps(instance, sort_keys=True, separators=(",", ":"), allow_nan=False)
    return hashlib.sha256(data.encode()).hexdigest()


def checked_objective(problem, result):
    if result.solution is None:
        if result.objective is not None:
            raise AssertionError("reported objective without a witness")
        return None
    audit = sc.check(problem, result.solution)
    if not (audit.feasible and audit.objective is not None and result.objective is not None
            and isfinite(audit.objective) and isfinite(result.objective)
            and isclose(audit.objective, result.objective, rel_tol=0, abs_tol=1e-6)):
        raise AssertionError((problem.model, result.stats.seed, result.objective, audit))
    return audit.objective


def winner_index(objectives, sense):
    direction = 1 if sense == "min" else -1
    checked = [(direction * value, index) for index, value in enumerate(objectives) if value is not None]
    return min(checked)[1] if checked else None


def move_cap(budget, workers, total, per_worker):
    if budget == "fixed-total":
        if total % workers:
            raise ValueError("fixed total must divide evenly among workers")
        return total // workers
    if budget == "fixed-per-worker":
        return per_worker
    return None


@dataclass(frozen=True)
class Search:
    result: sc.Result
    started_s: float
    returned_s: float


def run_arm(problem, sense, workers, seconds, max_moves, seed):
    cpu_start = process_time()
    start = perf_counter()
    reserve = min(PORTFOLIO_RESERVE_CAP_S, PORTFOLIO_RESERVE_FRACTION * seconds) if workers > 2 else 0
    search_allowance = seconds - reserve
    end = start + search_allowance

    def search(index, count, cancel=None):
        called = perf_counter()
        run_seed = (seed + index * SEED_STEP) % 2**64
        limits = sc.Limits(seconds=max(0, end - called), max_moves=max_moves,
                           seed=run_seed, workers=count)
        result = sc.solve(problem, limits=limits, cancel=cancel)
        return Search(result, called - start, perf_counter() - start)

    if workers <= 2:
        searches = [search(0, workers)]
    else:
        cancel = sc.Cancellation()
        timer = Timer(max(0, end - perf_counter()), cancel.cancel)
        timer.start()
        try:
            with ThreadPoolExecutor(max_workers=workers) as pool:
                searches = list(pool.map(lambda index: search(index, 1, cancel), range(workers)))
        finally:
            timer.cancel()
            timer.join()

    solve_wall = perf_counter() - start
    objectives = [checked_objective(problem, entry.result) for entry in searches]
    best_index = winner_index(objectives, sense)
    best = searches[best_index].result if best_index is not None else None
    elapsed = perf_counter() - start
    cpu = process_time() - cpu_start
    first = min((item.started_s + item.result.stats.first_feasible_seconds for item in searches
                 if item.result.stats.first_feasible_seconds is not None), default=None)
    moves = sum(item.result.stats.moves for item in searches)
    if max_moves is not None and moves > max_moves * workers:
        raise AssertionError((problem.model, workers, moves, max_moves))
    return dict(objective=objectives[best_index] if best_index is not None else None,
                status=best.status if best else searches[0].result.status,
                winner_seed=best.stats.seed if best else None,
                search_allowance_s=search_allowance, portfolio_reserve_s=reserve,
                winner_index=best_index, solve_wall_s=solve_wall, audited_wall_s=elapsed,
                process_cpu_s=cpu, deadline_overrun_s=max(0, elapsed - seconds),
                first_feasible_s=first, observed_moves=moves,
                stop_reasons=json.dumps([item.result.stop_reason for item in searches]),
                worker_stats=json.dumps([dict(seed=item.result.stats.seed, objective=objective,
                                             started_s=item.started_s, returned_s=item.returned_s,
                                             moves=item.result.stats.moves, status=item.result.status,
                                             trace_hash=item.result.stats.trace_hash,
                                             trace_count=item.result.stats.trace_count)
                                         for item, objective in zip(searches, objectives, strict=True)]),
                solution=json.dumps(best.solution if best else None, allow_nan=False))


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cache", type=Path, required=True)
    parser.add_argument("--generate", action="store_true", help="write the deterministic suite to --cache")
    parser.add_argument("--output", type=Path, help="write benchmark observations to this CSV")
    parser.add_argument("--label", default="unspecified", help="build identifier")
    parser.add_argument("--load", default="unreported", help="describe concurrent machine load")
    parser.add_argument("--cases", nargs="+", metavar="ID")
    parser.add_argument("--workers", type=int, nargs="+", choices=WORKERS, default=WORKERS)
    parser.add_argument("--budgets", nargs="+", choices=BUDGETS, default=BUDGETS)
    parser.add_argument("--repeats", type=int, default=1)
    parser.add_argument("--seed", type=int, default=41)
    parser.add_argument("--total-moves", type=int, default=131072)
    parser.add_argument("--per-worker-moves", type=int, default=32768)
    parser.add_argument("--fixed-seconds", type=float, default=15)
    parser.add_argument("--time-seconds", type=float, default=1)
    args = parser.parse_args(argv)

    if args.generate:
        args.cache.write_text(json.dumps(list(generate_suite()), indent=2, allow_nan=False) + "\n")
    if args.output is None:
        if args.generate:
            return
        parser.error("supply --output when running the benchmark")
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    if args.total_moves % max(args.workers):
        parser.error("--total-moves must divide evenly among all requested worker counts")
    sc.Limits(seconds=args.fixed_seconds, max_moves=args.total_moves, seed=args.seed)
    sc.Limits(seconds=args.time_seconds, max_moves=args.per_worker_moves, seed=args.seed)

    instances = json.loads(args.cache.read_text())
    case_ids = {item["case_id"] for item in instances}
    if args.cases and (unknown := set(args.cases) - case_ids):
        parser.error(f"unknown case IDs: {sorted(unknown)}")
    affinity = getattr(os, "sched_getaffinity", None)
    environment = dict(build=args.label, load=args.load, version=sc.__version__,
                       package_path=sc.__file__, python=platform.python_version(),
                       platform=platform.platform(),
                       affinity=json.dumps(sorted(affinity(0))) if affinity else None,
                       searches=json.dumps(sc.native_searches()))

    with args.output.open("w", newline="") as output:
        writer = None
        for item in instances:
            case_id, model, data = item["case_id"], item["model"], item["problem"]
            if args.cases and case_id not in args.cases:
                continue
            model_type, sense = MODELS[model]
            problem = model_type(**data)
            sc.validate(problem)
            instance_hash = instance_digest(item)
            for repeat in range(args.repeats):
                seed = (args.seed + repeat) % 2**64
                arms = [(budget, workers) for budget in args.budgets for workers in args.workers]
                Random(f"worker-scaling/{case_id}/{seed}").shuffle(arms)
                for order, (budget, workers) in enumerate(arms):
                    cap = move_cap(budget, workers, args.total_moves, args.per_worker_moves)
                    seconds = args.time_seconds if budget == "time-only" else args.fixed_seconds
                    outcome = run_arm(problem, sense, workers, seconds, cap, seed)
                    row = dict(**environment, case_id=case_id, instance_sha256=instance_hash,
                               model=model, sense=sense, replicate=repeat, order=order, seed=seed,
                               method="native" if workers <= 2 else "independent-portfolio",
                               workers=workers, budget=budget, seconds=seconds, max_moves_per_worker=cap,
                               aggregate_move_ceiling=cap * workers if cap is not None else None,
                               **outcome)
                    if writer is None:
                        writer = csv.DictWriter(output, fieldnames=row)
                        writer.writeheader()
                    writer.writerow(row)
                    output.flush()


if __name__ == "__main__":
    main()
