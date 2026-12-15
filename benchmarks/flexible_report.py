"""Verify paired flexible-shop witnesses and compute qualification statistics."""
import argparse
from collections import defaultdict
from glob import glob
import json
from pathlib import Path
from random import Random
from statistics import mean, median

import scheduling_craft as sc

from flexible_qualification import check_result, model_fingerprint


def verified_rows(manifest, files):
    cases = {case["id"]: case for case in map(json.loads, manifest.read_text().splitlines())}
    rows = defaultdict(dict)
    for file in files:
        for row in map(json.loads, Path(file).read_text().splitlines()):
            case = cases[row["id"]]
            method = row["method"]
            if method in rows[row["id"]]:
                raise ValueError(f"duplicate {row['id']} {method}")
            if row["problem_sha256"] != model_fingerprint(case["problem"]):
                raise ValueError(f"mismatched input for {row['id']} {method}")
            problem = sc.shop.Flexible(**case["problem"])
            value = check_result(problem, row["solution"], row["reported_objective"])
            if value != row["objective"]:
                raise ValueError(f"checked objective mismatch for {row['id']} {method}")
            rows[row["id"]][method] = row
    return cases, rows


def paired(cases, rows, candidate, reference, gain=False, require_affinity=True):
    results = defaultdict(list)
    missing = []
    for key, case in cases.items():
        arms = rows.get(key, {})
        references = reference.split("+")
        needed = [candidate, *references]
        if any(arm not in arms or arms[arm]["objective"] is None for arm in needed):
            missing.append(key)
            continue
        budget = {(arms[arm]["seconds"], arms[arm]["solver_seed"],
                   tuple(arms[arm]["cpu"]) if require_affinity else None)
                  for arm in needed}
        if len(budget) != 1:
            raise ValueError(f"unmatched deadline, seed or affinity for {key}")
        previous = min(arms[arm]["objective"] for arm in references)
        new = arms[candidate]["objective"]
        difference = 100 * (new - previous) / previous
        results[case["size"]].append((key, (-difference if gain else difference) or 0.0))
    return results, missing


def bootstrap(groups, count, seed, low, high):
    rng = Random(seed)
    draws = sorted(
        mean(value for group in groups.values()
             for _, value in rng.choices(group, k=len(group)))
        for _ in range(count)
    )
    return draws[int(count * low)], draws[int(count * high)]


def render_comparison(cases, rows, method, reference, require_affinity=True):
    gain = reference == "restart"
    groups, missing = paired(cases, rows, method, reference, gain, require_affinity)
    values = [value for group in groups.values() for _, value in group]
    if not values:
        print(f"- {method} vs {reference} has no matched verified pairs.")
        return
    label = "gain" if gain else "loss"
    low, high = bootstrap(groups, 4096 if gain else 10_000, 530,
                          0.025 if gain else 0.05, 0.975 if gain else 0.95)
    wins = sum((value > 0 if gain else value < 0) for value in values)
    ties = values.count(0)
    leave = mean(sorted(values, reverse=not gain)[:-1]) if len(values) > 1 else float("nan")
    worst = sorted((value, name) for group in groups.values() for name, value in group)
    if not gain:
        worst.reverse()
    print(f"### {method} versus {reference}\n")
    print(f"Paired {label} on {len(values)}/{len(cases)} cases. "
          f"Mean {mean(values):+.3f}%, median {median(values):+.3f}%, "
          f"bootstrap endpoints {low:+.3f}% and {high:+.3f}%, "
          f"and {wins}/{ties}/{len(values)-wins-ties} wins/ties/losses. "
          f"Mean after dropping the best case {leave:+.3f}%.\n")
    endpoint = "Lower 95% interval endpoint" if gain else "Upper 95% bound"
    print(f"| Machines | Pairs | Mean | Median | {endpoint} |")
    print("|---:|---:|---:|---:|---:|")
    for size, group in sorted(groups.items()):
        size_values = [value for _, value in group]
        subgroup = bootstrap({size: group}, 4096 if gain else 10_000, 530,
                             0.025 if gain else 0.05, 0.975 if gain else 0.95)
        print(f"| {size} | {len(group)} | {mean(size_values):+.3f}% | "
              f"{median(size_values):+.3f}% | {subgroup[0 if gain else 1]:+.3f}% |")
    print()
    print("Worst five " + ", ".join(f"`{name}` {value:+.3f}%" for value, name in worst[:5]) + ".\n")
    if gain:
        rng = Random(530)
        observed = sum(values)
        as_large = sum(
            sum(value if rng.getrandbits(1) else -value for value in values) >= observed
            for _ in range(4096)
        )
        print(f"One-sided paired sign-flip diagnostic {(as_large + 1) / 4097:.5f}.\n")
    families = defaultdict(list)
    for group in groups.values():
        for key, value in group:
            case = cases[key]
            if "modes" in case and "concentrated" in case:
                families[(case["modes"], case["concentrated"])].append(value)
    if families:
        print("| Modes per operation | Concentrated | Pairs | Mean |")
        print("|---:|:---:|---:|---:|")
        for (modes, concentrated), family in sorted(families.items()):
            print(f"| {modes} | {'yes' if concentrated else 'no'} | {len(family)} | {mean(family):+.3f}% |")
        print()
    if missing:
        print("Missing pairs " + ", ".join(missing) + ".\n")


def render_timing(cases, rows):
    groups = defaultdict(list)
    for key, arms in rows.items():
        for method, row in arms.items():
            groups[(cases[key]["size"], method)].append(row)
    print("| Machines | Method | Rows | Feasible | Median wall s | Max wall s | Median first incumbent s | Max process RSS KiB |")
    print("|---:|---|---:|---:|---:|---:|---:|---:|")
    for (size, method), records in sorted(groups.items()):
        times = [r["elapsed_s"] for r in records]
        firsts = []
        for record in records:
            first_native = record.get("first_feasible_s")
            if first_native is not None:
                firsts.append(first_native)
            elif record.get("incumbents"):
                firsts.append(record["incumbents"][0][0])
        first = f"{median(firsts):.5f}" if firsts else "—"
        feasible = sum(r["objective"] is not None for r in records)
        recorded_rss = [r["peak_rss_kib"] for r in records if r.get("peak_rss_kib") is not None]
        rss = max(recorded_rss) if recorded_rss else "—"
        print(f"| {size} | {method} | {len(records)} | {feasible} | {median(times):.4f} | {max(times):.4f} | {first} | {rss} |")
    print()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("manifest", type=Path)
    parser.add_argument("rows", nargs="+")
    parser.add_argument("--candidate", default="native")
    parser.add_argument("--references", nargs="*", default=["restart", "pyjobshop", "direct+pyjobshop"])
    parser.add_argument("--historical-affinity", action="store_true",
                        help="allow historical reference rows whose CPU affinity was not recorded")
    args = parser.parse_args()
    files = [file for pattern in args.rows for file in sorted(glob(pattern))]
    if len(files) < 1:
        raise ValueError("no result files match")
    cases, rows = verified_rows(args.manifest, files)
    for reference in args.references:
        render_comparison(cases, rows, args.candidate, reference, not args.historical_affinity)
    render_timing(cases, rows)


if __name__ == "__main__":
    main()
