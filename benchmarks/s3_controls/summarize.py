"""Summarize paired one-CPU S3 JSONL files."""
import argparse
import json
from collections import Counter, defaultdict
from pathlib import Path
from statistics import mean


def score(row):
    objective = row["objective"]
    if objective is None:
        return (float("inf"),)
    if row["group"] == "project":
        return objective, row["solution"]["makespan"]
    return (objective,)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("results", type=Path)
    args = parser.parse_args()
    groups = defaultdict(lambda: defaultdict(dict))
    for path in sorted(args.results.glob("*.jsonl")):
        if "prefix" in path.name:
            continue
        for row in map(json.loads, path.read_text().splitlines()):
            family = row["group"].removesuffix("_cp")
            by_method = groups[family, row["seconds"]][row["seed"]]
            assert row["method"] not in by_method
            by_method[row["method"]] = row
    for (family, seconds), cases in sorted(groups.items()):
        print(f"{family} {seconds:.2f}s n={len(cases)}")
        methods = sorted(set.intersection(*(set(rows) for rows in cases.values())))
        for rows in cases.values():
            assert len({r["sha256"] for r in rows.values()}) == 1
            assert len({tuple(r["affinity"]) for r in rows.values()}) == 1
            assert set(rows) == set(methods)
        for method in methods:
            rows = [case[method] for case in cases.values()]
            values = [row["objective"] for row in rows if row["objective"] is not None]
            elapsed = [row["elapsed_s"] for row in rows]
            statuses = dict(Counter(r.get("status") for r in rows if r.get("status") is not None))
            outcome = Counter()
            reductions = []
            for grouped in cases.values():
                baseline, candidate = grouped["native"], grouped[method]
                x, y = score(baseline), score(candidate)
                outcome["wins" if y < x else "ties" if y == x else "losses"] += 1
                if baseline["objective"] and candidate["objective"] is not None:
                    reductions.append((x[0] - y[0]) / x[0] * 100)
            gain = f"{mean(reductions):.3f}%" if reductions else "n/a"
            print(f"  {method:10} valid={len(values)}/{len(rows)} "
                  f"W/T/L={outcome['wins']}/{outcome['ties']}/{outcome['losses']} "
                  f"mean_gain={gain} mean_wall={mean(elapsed):.4f} max_wall={max(elapsed):.4f} "
                  f"status={statuses}")
            if method == "handoff":
                remaining = [r["master_allowance_s"] for r in rows]
                improved = sum(r["objective"] < r["native_objective"] for r in rows
                               if r["objective"] is not None and r["native_objective"] is not None)
                against_highs = Counter(
                    ("wins" if score(case[method]) < score(case["highs"]) else
                     "ties" if score(case[method]) == score(case["highs"]) else "losses")
                    for case in cases.values()
                )
                print(f"    master allowance min/mean/max={min(remaining):.4f}/"
                      f"{mean(remaining):.4f}/{max(remaining):.4f} "
                      f"improvements over warm start={improved} W/T/L vs HiGHS={dict(against_highs)}")
            if method == "pyjobshop":
                gaps = [(r["seed"], r.get("solver_reported_objective"), r["external_objective"])
                        for r in rows if r.get("reported_objective_agrees") is False]
                print(f"    solver report vs schedule scalar disagreements={gaps}")
            if family == "roster":
                improved = sum(r["objective"] < r["initial_objective"] for r in rows
                               if r["objective"] is not None)
                fallback = sum(r["generated_fallback"] for r in rows)
                print(f"    improvements over shared start={improved}, generated fallbacks={fallback}")


if __name__ == "__main__":
    main()
