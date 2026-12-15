"""Build and score matched two-operation flexible-shop repair neighborhoods."""
import argparse
from collections import defaultdict
import json
from pathlib import Path
import subprocess
from time import perf_counter

import scheduling_craft as sc
from scheduling_craft import flexible_cp

from flexible_qualification import check_result, run_cp


def release_bottleneck(solution):
    machine_order = defaultdict(list)
    load = defaultdict(int)
    for j, job in enumerate(solution["jobs"]):
        for o, placement in enumerate(job):
            machine = placement["machine"]
            fragment = placement["fragments"][0]
            load[machine] += fragment["end"] - fragment["start"]
            machine_order[machine].append((fragment["start"], j, o))
    eligible = [machine for machine in machine_order if len(machine_order[machine]) >= 2]
    machine = max(eligible, key=lambda k: (load[k], -k))
    order = sorted(machine_order[machine])
    center = (len(order) - 2) // 2
    return [[j, o] for _, j, o in order[center:center + 2]]


def make_region(case):
    problem = sc.shop.Flexible(**case["problem"])
    result = sc.solve(problem, limits=sc.Limits(seconds=0.1, max_moves=1, seed=41))
    check_result(problem, result.solution, result.objective)
    return {
        "id": case["id"],
        "problem": case["problem"],
        "solution": result.solution,
        "released": release_bottleneck(result.solution),
    }


def fixed_order(solution, released):
    machines = defaultdict(list)
    for j, job in enumerate(solution["jobs"]):
        for o, placement in enumerate(job):
            if (j, o) not in released:
                start = placement["fragments"][0]["start"]
                machines[placement["machine"]].append((start, j, o))
    return {machine: [(j, o) for _, j, o in sorted(order)] for machine, order in machines.items()}


def verify_region(problem, region, solution, value):
    check_result(problem, solution, value)
    released = {tuple(op) for op in region["released"]}
    if fixed_order(solution, released) != fixed_order(region["solution"], released):
        raise ValueError("repair changed a fixed placement or its relative order")
    if value > sc.check(problem, region["solution"]).objective:
        raise ValueError("repair worsened its starting makespan")


def cp_repair(region, seconds):
    from ortools.sat.python import cp_model

    problem = sc.shop.Flexible(**region["problem"])
    incumbent = region["solution"]
    before = sc.check(problem, incumbent).objective
    start = perf_counter()
    model, rows = flexible_cp._build(
        problem, tight_windows=False, ordered_choices=True,
        neighborhood={"incumbent": incumbent, "released": region["released"]},
    )
    result = run_cp(model, lambda solver: flexible_cp._extract(solver, rows),
                    start + seconds, 41, start, {"search_branching": cp_model.FIXED_SEARCH})
    if result["solution"] is None:
        result["solution"] = incumbent
        result["reported_objective"] = before
    objective = result["reported_objective"]
    verify_region(problem, region, result["solution"], objective)
    return {"id": region["id"], "method": "cp-repair", "initial_objective": before,
            "objective": objective, "elapsed_s": perf_counter() - start, **result}


def native_repair(region, seconds, executable):
    problem = sc.shop.Flexible(**region["problem"])
    before = sc.check(problem, region["solution"]).objective
    start = perf_counter()
    payload = {key: region[key] for key in ("problem", "solution", "released")}
    child = subprocess.run(
        [str(executable.resolve()), str(seconds), "41", "1000000"],
        input=json.dumps(payload), text=True, capture_output=True, check=True,
        timeout=seconds + 1,
    )
    row = json.loads(child.stdout)
    verify_region(problem, region, row["solution"], row["objective"])
    return {"id": region["id"], "method": "native-repair", "initial_objective": before,
            **row, "elapsed_with_process_s": perf_counter() - start}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("stage", choices=("prepare", "cp", "native"))
    parser.add_argument("input", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--seconds", type=float, default=0.1)
    parser.add_argument("--native-executable", type=Path)
    args = parser.parse_args()
    if args.stage == "cp":
        from ortools.sat.python import cp_model
    if args.stage == "native" and args.native_executable is None:
        parser.error("native repair requires --native-executable")

    with args.output.open("x", buffering=1) as output:
        for line in args.input.read_text().splitlines():
            row = json.loads(line)
            if args.stage == "prepare":
                result = make_region(row)
            elif args.stage == "cp":
                result = cp_repair(row, args.seconds)
            else:
                result = native_repair(row, args.seconds, args.native_executable)
            print(json.dumps(result, separators=(",", ":")), file=output)


if __name__ == "__main__":
    main()
