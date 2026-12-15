"""Warm paired one-machine tardiness comparison. DIDPPy is benchmark-only."""
import argparse
import hashlib
import json
import os
from pathlib import Path
from random import Random
from statistics import mean, median
import subprocess
from time import perf_counter

import didppy as dp


def problem(times, weights, dues):
    jobs = [
        dict(processing_time=t, weight=w, due_date=d)
        for t, w, d in zip(times, weights, dues, strict=True)
    ]
    return dict(jobs=jobs, machines=1, horizon=sum(times))


def generated():
    sizes = [24, 26, 28, 30, 32, 34, 36, 38, 40]
    boundary = [(18, "tight"), (19, "tight"), (50, "tight"), (100, "tight"),
                (18, "loose"), (19, "loose"), (50, "loose"), (100, "loose")]
    for index, (n, stratum) in enumerate(
        [(sizes[i % len(sizes)], "medium") for i in range(60)] + boundary
    ):
        seed = 731381 + index
        rng = Random(seed)
        times = [rng.randint(1, 30) for _ in range(n)]
        horizon = sum(times)
        low, high = {
            "medium": (horizon // 5, 4 * horizon // 5),
            "tight": (-horizon // 8, horizon // 3),
            "loose": (horizon // 2, horizon),
        }[stratum]
        weights = [rng.randint(1, 10) for _ in times]
        dues = [rng.randint(low, high) for _ in times]
        yield f"synthetic-{seed}", stratum, problem(times, weights, dues), None, False


def or_library(source):
    for n in (40, 50, 100):
        values = list(map(int, (source / f"wt{n}.txt").read_text().split()))
        if len(values) != 125 * 3 * n:
            raise ValueError(f"invalid OR-Library wt{n} length")
        bestfile = "wtbest100b.txt" if n == 100 else f"wtopt{n}.txt"
        best = list(map(int, (source / bestfile).read_text().split()))
        if len(best) != 125:
            raise ValueError(f"invalid OR-Library {bestfile} length")
        unsolved = {40: {19}, 50: {11, 12, 14, 19, 36, 44, 66, 87, 88, 111}, 100: set(range(1, 126))}
        # Select every fifth published instance, starting with the first.
        for i in range(0, 125, 5):
            offset = i * 3 * n
            times = values[offset:offset + n]
            weights = values[offset + n:offset + 2 * n]
            dues = values[offset + 2 * n:offset + 3 * n]
            if not all(t > 0 for t in times) or not all(w > 0 for w in weights):
                raise ValueError(f"invalid OR-Library wt{n} job")
            yield f"wt{n}-{i+1:03d}", f"orlib-{n}", problem(times, weights, dues), best[i], i + 1 not in unsolved[n]


def reference(data, seconds):
    begin = perf_counter()
    model = dp.Model()
    jobs = data["jobs"]
    objtype = model.add_object_type(number=len(jobs))
    left = model.add_set_var(object_type=objtype, target=list(range(len(jobs))))
    times = model.add_int_table([j["processing_time"] for j in jobs])
    model.add_base_case([left.is_empty()])
    for i, job in enumerate(jobs):
        cost = job["weight"] * dp.max(times[left] - job["due_date"], 0)
        model.add_transition(dp.Transition(
            name=str(i),
            cost=dp.IntExpr.state_cost() + cost,
            preconditions=[left.contains(i)],
            effects=[(left, left.remove(i))],
        ))
    model.add_dual_bound(0)
    result = dp.CABS(model, time_limit=max(0, begin + seconds - perf_counter()),
                     threads=1, quiet=True).search()
    elapsed = perf_counter() - begin
    row = []
    start = 0
    for transition in reversed(result.transitions):
        i = int(transition.name)
        row.append(dict(job=i, start_time=start))
        start += jobs[i]["processing_time"]
    solution = dict(schedule=[row]) if result.cost is not None else None
    return dict(solution=solution, reported=result.cost, lower_bound=result.best_bound,
                optimal=result.is_optimal, expanded=result.expanded, generated=result.generated,
                elapsed_s=elapsed, timeout=result.time_out)


def verify(data, result):
    if result.get("error"):
        raise ValueError(result["error"])
    solution = result["solution"]
    if solution is None:
        assert result["reported"] is None and not result["optimal"]
        return None
    schedule, = solution["schedule"]
    jobs = data["jobs"]
    assert sorted(item["job"] for item in schedule) == list(range(len(jobs)))
    end = value = 0
    for item in schedule:
        assert item["start_time"] == end
        job = jobs[item["job"]]
        end += job["processing_time"]
        value += job["weight"] * max(end - job["due_date"], 0)
    assert end == data["horizon"] and value == result["reported"]
    if result.get("exact_objective") is not None:
        assert value == int(result["exact_objective"])
    if result["optimal"] and "lower_bound" in result:
        assert value == result["lower_bound"]
    return value


def compare(benchmark, cases, methods, seconds, output):
    with subprocess.Popen([str(benchmark)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          text=True, bufsize=1) as worker, output.open("w") as stream:
        for case, stratum, data, best_known, best_known_is_optimal in cases:
            digest = hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()
            methods = sorted(methods)
            Random(case).shuffle(methods)
            for method in methods:
                if method == "didp":
                    result = reference(data, seconds)
                else:
                    request = dict(problem=data, method=method, seconds=seconds)
                    worker.stdin.write(json.dumps(request) + "\n")
                    result = json.loads(worker.stdout.readline())
                value = verify(data, result)
                if best_known_is_optimal:
                    assert value is None or value >= best_known
                    assert not result["optimal"] or value == best_known
                print(json.dumps(dict(case=case, stratum=stratum, size=len(data["jobs"]),
                                      sha256=digest, seconds=seconds, method=method,
                                      best_known=best_known, best_known_is_optimal=best_known_is_optimal,
                                      objective=value, **result)), file=stream, flush=True)
        worker.stdin.close()
        if worker.wait() != 0:
            raise RuntimeError("benchmark driver exited unsuccessfully")


def summary(path):
    strata = {}
    for line in path.read_text().splitlines():
        row = json.loads(line)
        strata.setdefault(row["stratum"], {}).setdefault(row["case"], {})[row["method"]] = row
    for stratum, cases in strata.items():
        print(f"{stratum} ({len(cases)} cases)")
        groups = {}
        for methods in cases.values():
            for name, row in methods.items():
                groups.setdefault(name, []).append(row)
        for method, rows in sorted(groups.items()):
            seconds = [r["elapsed_s"] for r in rows]
            print(f"  {method:8s} feasible {sum(r['objective'] is not None for r in rows):2d}, "
                  f"proofs {sum(r['optimal'] for r in rows):2d}, "
                  f"median {median(seconds):.6f} s, max {max(seconds):.6f} s, "
                  f"peak beam bytes {max(r.get('peak_bytes', 0) for r in rows)}")
            if method not in {"zero", "earliest"}:
                continue
            for reference in ("native", "didp"):
                pairs = [(r[method]["objective"], r[reference]["objective"], r[reference]["optimal"])
                         for r in cases.values() if method in r and reference in r]
                valid = [(a, b, proof) for a, b, proof in pairs if a is not None and b is not None]
                if not valid:
                    continue
                wins = sum(a < b for a, b, _ in valid)
                ties = sum(a == b for a, b, _ in valid)
                losses = len(valid) - wins - ties
                solved = [(a, b) for a, b, proof in valid if proof]
                positive = [(a-b)/b for a, b, _ in valid if b > 0]
                line = f"    vs {reference:6s} {wins}/{ties}/{losses}, {len(valid)} checked pairs"
                if positive:
                    line += f", mean positive-reference loss {100 * mean(positive):+.4f}%"
                    rng = Random(921413)
                    samples = sorted(mean(rng.choices(positive, k=len(positive))) for _ in range(5000))
                    line += f", bootstrap 95% upper {100 * samples[4749]:+.4f}%"
                if solved:
                    line += f", solved references matched {sum(a == b for a, b in solved)}/{len(solved)}"
                print(line)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--benchmark", type=Path)
    parser.add_argument("--or-library", type=Path)
    parser.add_argument("--synthetic", action="store_true")
    parser.add_argument("--seconds", type=float, default=1)
    parser.add_argument("--methods", nargs="+", default=["native", "earliest", "didp"],
                        choices=["native", "earliest", "zero", "didp"])
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--summarize", action="store_true")
    args = parser.parse_args()
    if args.summarize:
        summary(args.output)
    else:
        if args.benchmark is None or not (args.synthetic or args.or_library):
            parser.error("--benchmark and at least one source of instances are required")
        if hasattr(os, "sched_getaffinity") and len(os.sched_getaffinity(0)) != 1:
            parser.error("pin to one core with taskset")
        cases = []
        if args.synthetic:
            cases.extend(generated())
        if args.or_library:
            cases.extend(or_library(args.or_library))
        compare(args.benchmark.resolve(), cases, args.methods, args.seconds, args.output)
        summary(args.output)


if __name__ == "__main__":
    main()
