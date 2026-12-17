"""Run with python -m benchmarks.s3_controls.lot_warm_start problem.json."""
import argparse
import json
import subprocess
import sys
from time import monotonic

from .lot_reference import check


def _independent_start(problem, seconds):
    command = [
        sys.executable, "-m", __spec__.name, "--reference-worker", str(seconds * 0.85)
    ]
    # The subprocess cap covers model construction as well as optimization.
    try:
        run = subprocess.run(
            command, input=json.dumps(problem), text=True, capture_output=True, timeout=seconds
        )
    except subprocess.TimeoutExpired:
        return None, "time_limit"
    run.check_returncode()
    result = json.loads(run.stdout)
    return result["solution"], result["status"]


def solve_with_reference(problem_data, seconds, *, seed=41, probe_moves=4096):
    import scheduling_craft as sc

    deadline = monotonic() + seconds
    problem = sc.project.LotSizing(**problem_data)
    probe = sc.solve(
        problem,
        limits=sc.Limits(seconds=min(seconds / 8, max(0, deadline - monotonic())),
                         seed=seed, max_moves=probe_moves),
    )
    start, source = probe.solution, "native" if probe.solution is not None else None
    reference_status = None
    if start is None:
        allowance = (deadline - monotonic()) / 2
        if allowance > 0:
            candidate, reference_status = _independent_start(problem_data, allowance)
            if candidate is not None:
                check(problem_data, candidate)
                if not sc.check(problem, candidate).feasible:
                    raise ValueError("native checker rejected independent witness")
                start, source = candidate, "reference"

    result = sc.solve(
        problem,
        initial=start,
        limits=sc.Limits(seconds=max(0, deadline - monotonic()), seed=seed),
    )
    if result.solution is not None:
        check(problem_data, result.solution)
    return dict(source=source, reference_status=reference_status, objective=result.objective,
                solution=result.solution, stop_reason=result.stop_reason)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("problem", nargs="?", type=argparse.FileType())
    parser.add_argument("--seconds", type=float, default=4.0)
    parser.add_argument("--probe-moves", type=int, default=4096)
    parser.add_argument("--reference-worker", type=float, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.reference_worker is not None:
        from .lot_reference import construct_start, solve_reference

        try:
            problem = json.load(sys.stdin)
            deadline = monotonic() + args.reference_worker
            result = construct_start(problem, time_limit=args.reference_worker * 0.65)
            if result["solution"] is None and monotonic() < deadline:
                result = solve_reference(problem, time_limit=max(0, deadline - monotonic()))
        except ModuleNotFoundError as error:
            if error.name != "highspy":
                raise
            result = dict(status="reference_unavailable", solution=None)
    else:
        if args.problem is None or not (0 < args.seconds < float("inf")) or args.probe_moves < 0:
            parser.error("provide a problem file, finite positive seconds, and nonnegative probe moves")
        result = solve_with_reference(json.load(args.problem), args.seconds, probe_moves=args.probe_moves)
    print(json.dumps(result))


if __name__ == "__main__":
    main()
