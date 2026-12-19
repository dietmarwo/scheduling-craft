"""Run with python -m benchmarks.s3_controls.lot_warm_start problem.json."""
import argparse
import json
import os
import signal
import subprocess
import sys
from math import isfinite
from queue import Empty, Queue
from tempfile import TemporaryFile
from threading import Thread
from time import monotonic

from .lot_reference import check


_MAX_REPLY_BYTES = 4 * 1024 * 1024
# SIGKILL teardown of a large HiGHS heap can take longer than tens of milliseconds.
_REAP_SECONDS = 2.0
_REFERENCE_STATUSES = {
    "witness", "unresolved", "proved", "infeasible", "time",
    "inconsistent_bound", "inconsistent_infeasibility", "reference_unavailable",
}


def _read_reply(pipe, messages):
    try:
        with pipe:
            messages.put(pipe.read(_MAX_REPLY_BYTES + 1))
    except OSError:
        messages.put(None)


def _reject_constant(name):
    raise ValueError(f"nonfinite JSON constant {name}")


def _finite_float(token):
    value = float(token)
    if not isfinite(value):
        raise ValueError("worker number exceeds float range")
    return value


def _decode_reply(reply):
    result = json.loads(reply, parse_constant=_reject_constant, parse_float=_finite_float)
    if not isinstance(result, dict) or not {"solution", "status"} <= result.keys():
        raise ValueError("missing worker reply fields")
    candidate, status = result["solution"], result["status"]
    if type(status) is not str or status not in _REFERENCE_STATUSES:
        raise ValueError("invalid worker status")
    if candidate is not None and not isinstance(candidate, dict):
        raise ValueError("invalid solution field")
    if (status in {"witness", "proved"} and candidate is None
            or status in {"infeasible", "reference_unavailable"} and candidate is not None):
        raise ValueError("worker status and solution disagree")
    return candidate, status


def _defer_cleanup(child, reader):
    # The group has already received SIGKILL. A process in kernel teardown
    # may outlive the deadline and still needs a wait while this parent lives.
    def finish():
        try:
            child.wait()
        finally:
            if reader is not None:
                reader.join()
            else:
                child.stdout.close()

    Thread(target=finish, daemon=True, name="lot-reference-reaper").start()


def _independent_start(problem, deadline, *, cleanup_deadline=None):
    started = monotonic()
    command = [sys.executable, "-m", __spec__.name, "--reference-worker"]
    child = reader = candidate = None
    diagnostic = dict(status="launch_error", returncode=None, signal=None, error=None,
                      reference_check=None, native_check=None, cleanup_deferred=False)
    try:
        payload = json.dumps(problem, allow_nan=False).encode()
        with TemporaryFile() as worker_input:
            worker_input.write(payload)
            worker_input.seek(0)
            remaining = deadline - monotonic()
            if remaining <= 0:
                raise subprocess.TimeoutExpired(command, 0)
            child = subprocess.Popen(
                command + [str(remaining * 0.85)],
                stdin=worker_input, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                start_new_session=os.name == "posix",
            )
            messages = Queue(maxsize=1)
            reader = Thread(target=_read_reply, args=(child.stdout, messages), daemon=True)
            reader.start()
            reply = messages.get(timeout=max(0, deadline - monotonic()))
            if reply is None or len(reply) > _MAX_REPLY_BYTES:
                diagnostic.update(status="protocol_error",
                                  error="worker reply unavailable or oversized")
            else:
                returncode = child.wait(timeout=max(0, deadline - monotonic()))
                if returncode:
                    diagnostic.update(status="signal" if returncode < 0 else "exit_error",
                                      error="worker terminated before returning a result")
                else:
                    try:
                        candidate, status = _decode_reply(reply)
                    except (ValueError, RecursionError):
                        diagnostic.update(status="protocol_error",
                                          error="invalid worker JSON or reply fields")
                    else:
                        diagnostic["status"] = status
                        if status == "reference_unavailable":
                            diagnostic["error"] = "highspy unavailable"
            if monotonic() >= deadline and candidate is not None:
                raise subprocess.TimeoutExpired(command, 0)
    except (Empty, subprocess.TimeoutExpired):
        candidate = None
        diagnostic.update(status="time_limit", error="worker deadline expired")
    except OSError:
        diagnostic.update(status="launch_error" if child is None else "protocol_error",
                          error="worker I/O failed")
    finally:
        if child is not None:
            # Reader and worker share one allowance. Never spend it twice or
            # borrow time beyond the caller's finalization reserve.
            reap_by = monotonic() + _REAP_SECONDS
            if cleanup_deadline is not None:
                reap_by = min(reap_by, cleanup_deadline)
            try:
                if os.name == "posix":
                    os.killpg(child.pid, signal.SIGKILL)
                elif child.returncode is None:
                    child.kill()
            except ProcessLookupError:
                pass
            except OSError:
                candidate = None
                diagnostic.update(status="cleanup_error", error="worker group cleanup failed")
                # Still stop the direct child, so that a deferred wait never
                # leaves a live worker running after this call returns.
                try:
                    child.kill()
                except OSError:
                    pass
            pending = False
            try:
                returncode = child.wait(timeout=max(0, reap_by - monotonic()))
            except subprocess.TimeoutExpired:
                pending = True
                candidate = None
                diagnostic.update(status="cleanup_error", error="worker could not be reaped")
            else:
                diagnostic["returncode"] = returncode
                if returncode < 0:
                    diagnostic["signal"] = -returncode
            if reader is not None:
                reader.join(timeout=max(0, reap_by - monotonic()))
                if reader.is_alive():
                    pending = True
                    candidate = None
                    diagnostic.update(status="cleanup_error", error="worker reply pipe stayed open")
            elif not pending:
                child.stdout.close()
            if pending:
                try:
                    _defer_cleanup(child, reader)
                except RuntimeError:
                    diagnostic.update(status="cleanup_error", error="could not start deferred worker cleanup")
                else:
                    diagnostic["cleanup_deferred"] = True
        diagnostic["elapsed_s"] = monotonic() - started
    return candidate, diagnostic


def _check_reference_candidate(sc, problem, problem_data, candidate, diagnostic):
    try:
        machines = candidate["machines"]
        if type(machines) is not list or any(
            type(machine) is not dict or type(machine["periods"]) is not list
            or any(type(lots) is not list for lots in machine["periods"])
            for machine in machines
        ):
            raise ValueError("invalid schedule containers")
        cost = check(problem_data, candidate)
    except (KeyError, TypeError, ValueError, OverflowError):
        diagnostic.update(status="candidate_rejected", error="independent checker rejected witness",
                          reference_check=dict(feasible=False))
        return None
    diagnostic["reference_check"] = dict(feasible=True, objective=cost)

    try:
        audit = sc.check(problem, candidate)
    except ValueError:
        audit = None
    if audit is None or not audit.feasible or not isfinite(audit.objective):
        diagnostic.update(status="candidate_rejected", error="native checker rejected witness",
                          native_check=dict(feasible=False))
        return None
    diagnostic["native_check"] = dict(feasible=True, objective=audit.objective)
    return cost


def _check_native(sc, problem, problem_data, solution):
    cost = check(problem_data, solution)
    audit = sc.check(problem, solution)
    if not audit.feasible or not isfinite(audit.objective):
        raise ValueError("native checker rejected native witness")
    return cost


def solve_with_reference(problem_data, seconds, *, seed=41, probe_moves=4096):
    import scheduling_craft as sc

    if type(seconds) not in (int, float) or not isfinite(seconds) or seconds <= 0:
        raise ValueError("seconds must be finite and positive")
    deadline = monotonic() + seconds
    problem = sc.project.LotSizing(**problem_data)
    probe = sc.solve(
        problem,
        limits=sc.Limits(seconds=min(seconds / 8, max(0, deadline - monotonic())),
                         seed=seed, max_moves=probe_moves),
    )
    start, objective, source = probe.solution, None, None
    diagnostic = None
    reference_status = None
    if start is not None:
        objective = _check_native(sc, problem, problem_data, start)
        source = "native"
    else:
        now = monotonic()
        if now < deadline:
            remaining = deadline - now
            candidate, diagnostic = _independent_start(
                problem_data, now + remaining / 2,
                cleanup_deadline=deadline - min(0.030, remaining / 10),
            )
            reference_status = diagnostic["status"]
            if candidate is not None and monotonic() < deadline:
                cost = _check_reference_candidate(sc, problem, problem_data, candidate, diagnostic)
                if cost is not None:
                    start, objective, source = candidate, cost, "reference"

    # Reserve part of the remaining time for the native result and its check.
    stop_reason = probe.stop_reason
    remaining = deadline - monotonic()
    if remaining > 0 and (diagnostic is None or diagnostic["status"] != "cleanup_error"):
        try:
            result = sc.solve(
                problem,
                # A native probe is a fallback incumbent. Feeding it back as an
                # initial schedule would change the seeded restart trajectory.
                initial=start if source == "reference" else None,
                limits=sc.Limits(seconds=remaining - min(0.030, remaining / 10), seed=seed),
            )
            stop_reason = result.stop_reason
            if result.solution is not None:
                cost = _check_native(sc, problem, problem_data, result.solution)
                if objective is None or cost < objective:
                    start, objective = result.solution, cost
        except Exception:
            if start is None:
                raise
            stop_reason = "improvement_error"
    return dict(source=source, reference_status=reference_status, reference_diagnostic=diagnostic,
                objective=objective, solution=start, stop_reason=stop_reason)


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
