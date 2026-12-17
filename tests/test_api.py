from dataclasses import asdict
from pathlib import Path
import json
import os
import runpy
import subprocess
import pytest
import scheduling_craft as sc

ROOT = Path(__file__).resolve().parents[1]
OPTIONAL = {"gas_power","expansion_tree","grid_investment","cluster_investment"}
MODELS = tuple(path.stem for path in sorted((ROOT/"examples").glob("*.py")) if path.stem not in OPTIONAL)
LIMITS = sc.Limits(seconds=2, seed=54, max_moves=10000)
TIME_LIMIT_EXAMPLES = {"flow_shop", "job_shop", "lot_sizing", "nurse_scheduling"}


def example(name):
    return runpy.run_path(str(ROOT / "examples" / (name + ".py")))["example"]()


def test_models():
    assert len(MODELS) == 42
    assert sorted(sc.capabilities()) == list(MODELS)


@pytest.mark.parametrize("name", MODELS)
def test_all_apis(name):
    p = example(name)
    assert p.model == name
    sc.validate(p)
    start = sc.construct(p, limits=LIMITS)
    assert start.status == "feasible"
    saved = json.dumps(start.solution)
    assert sc.check(p, start.solution).objective == start.objective
    result = sc.improve(p, start.solution, limits=LIMITS)
    assert json.dumps(start.solution) == saved
    assert result.status == "feasible" and (result.objective >= start.objective if name == "tree_profit" else result.objective <= start.objective)
    for r in (result, sc.solve(p, limits=LIMITS)):
        assert sc.check(p, r.solution) == sc.Audit(True, r.objective)
        assert 0 <= r.stats.first_feasible_seconds <= r.stats.elapsed_seconds
        assert r.stats.moves <= LIMITS.max_moves
    token = sc.Cancellation()
    token.cancel()
    assert token.cancelled
    for kw in (dict(limits=sc.Limits(seconds=0)), dict(limits=sc.Limits(max_moves=0)),
               dict(cancel=token)):
        stopped = sc.solve(p, **kw)
        assert stopped.status == "no_incumbent" and stopped.solution is None
        assert stopped.objective is None and stopped.stats.first_feasible_seconds is None
        kept = sc.solve(p, initial=start.solution, **kw)
        assert kept.solution == start.solution and kept.objective == start.objective
        assert kept.stop_reason in ("cancelled", "time_limit", "work_limit")
    with pytest.raises(ValueError):
        sc.solve(p, initial={"invalid": 1}, cancel=token)


@pytest.mark.parametrize("name", MODELS)
def test_time_only_stop_reason(name):
    p = example(name)
    result = sc.solve(p, limits=sc.Limits(seconds=2, max_moves=None, seed=LIMITS.seed))
    expected = "time_limit" if name in TIME_LIMIT_EXAMPLES else "completed"
    assert result.stop_reason == expected
    assert result.status == "feasible"
    assert sc.check(p, result.solution) == sc.Audit(True, result.objective)


@pytest.mark.parametrize("name", MODELS)
def test_cli(name):
    cli = os.environ.get("SCHEDULE_CLI")
    if not cli:
        pytest.skip("set SCHEDULE_CLI for parity test")
    p = example(name)
    raw = json.dumps({"problem": asdict(p)})
    result = json.loads(subprocess.check_output(
        [cli, name, "solve", str(LIMITS.seconds), str(LIMITS.seed), str(LIMITS.max_moves)],
        text=True, input=raw))
    py = sc.solve(p, limits=LIMITS)
    assert (result["solution"], result["objective"]) == (py.solution, py.objective)
    assert result["stats"]["moves"] == py.stats.moves
    assert result["stats"]["trace_hash"] == py.stats.trace_hash
    assert result["stats"]["trace_count"] == py.stats.trace_count
    assert tuple(map(tuple, result["stats"]["trace_preview"])) == py.stats.trace_preview
    assert len(py.stats.trace_preview) == min(py.stats.trace_count, 32)
    checked = json.loads(subprocess.check_output(
        [cli, name, "check"], text=True,
        input=json.dumps({"problem": asdict(p), "solution": py.solution})))
    assert checked == asdict(sc.check(p, py.solution))


def test_guide():
    p = sc.parallel.LoadBalance([8, 7, 6, 5, 4], 2)
    s = sc.construct(p, method="lpt")
    assert s.objective > 0
    b = sc.solve(p, initial=s.solution, method="subset_sum", limits=sc.Limits(workers=2))
    assert b.stats.workers == 2
    assert b.objective == sc.check(p, b.solution).objective == 0
    bad = {"assignment": [[0, 1, 2], [3, 3]]}
    assert not sc.check(p, bad).feasible
    with pytest.raises(ValueError, match="initial"):
        sc.improve(p, bad)
    with pytest.raises(ValueError):
        sc.validate(sc.parallel.LoadBalance([1], 0))
    with pytest.raises(ValueError):
        sc.solve(p, method="unrecognized")
    with pytest.raises(ValueError):
        sc.check(p, dict(b.solution, objective=-1))


@pytest.mark.parametrize("options", [dict(seconds=-1),dict(seconds=float("nan")),
    dict(seconds=float("inf")),dict(seconds=float("inf"), max_moves=None),
    dict(max_moves=-1),dict(max_moves=2**64),dict(max_moves=True),dict(seed=2**64),
    dict(workers=3)])
def test_limits(options):
    with pytest.raises(ValueError):
        sc.Limits(**options)


def test_default_work_cap():
    assert sc.Limits().max_moves == 1_000_000


@pytest.mark.parametrize(
    ("seconds", "max_moves", "native_seconds"),
    [(0.47, None, 0.44), (0.01, None, 0.009), (0., None, 0.), (0.47, 100, 0.47)],
)
def test_python_time_only_result_reserve(monkeypatch, seconds, max_moves, native_seconds):
    original = sc._native.run

    def run(model, action, request, allowance, seed, work, token):
        assert allowance == pytest.approx(native_seconds)
        assert work == max_moves
        return original(model, action, request, allowance, seed, work, token)

    monkeypatch.setattr(sc, "perf_counter", lambda: 1.)
    monkeypatch.setattr(sc._native, "run", run)
    sc.solve(example("flexible"), limits=sc.Limits(seconds=seconds, max_moves=max_moves))


def test_time_only_cli():
    cli = os.environ.get("SCHEDULE_CLI")
    if not cli:
        pytest.skip("set SCHEDULE_CLI for parity test")
    p = example("load_balance")
    start = sc.construct(p)
    raw = json.dumps({"problem": asdict(p), "solution": start.solution})
    result = json.loads(subprocess.check_output(
        [cli, p.model, "improve", "0", "41", "none"], text=True, input=raw))
    assert result["stop_reason"] == "time_limit"
    assert result["solution"] == start.solution
    invalid = subprocess.run(
        [cli, p.model, "improve", "inf", "41", "none"], text=True, input=raw,
        capture_output=True, check=False)
    assert invalid.returncode == 2
    assert "seconds must be finite" in invalid.stderr


def test_synthetic():
    for p in runpy.run_path(str(ROOT/"benchmarks"/"synthetic.py"))["cases"]():
        r = sc.solve(p, limits=LIMITS)
        assert r.solution is not None and sc.check(p, r.solution).feasible


def test_cancellation_from_another_thread():
    from threading import Timer
    p = next(p for p in runpy.run_path(str(ROOT/"benchmarks"/"synthetic.py"))["cases"]()
             if p.model == "job_shop")
    start = sc.construct(p).solution
    token = sc.Cancellation()
    timer = Timer(0.025, token.cancel)
    timer.start()
    try:
        r = sc.improve(p, start, cancel=token, limits=sc.Limits(seconds=3, max_moves=2**63))
    finally:
        timer.join()
    assert r.stop_reason == "cancelled"
    assert sc.check(p, r.solution).objective <= sc.check(p, start).objective


@pytest.mark.parametrize("name", ("peak_cost", "tree_profit", "late_jobs"))
def test_two_workers_keep_checked_winner_and_total_moves(name):
    p = example(name)
    seed = 71
    other = (seed + 0x9E3779B97F4A7C15) % 2**64
    limits = dict(seconds=5, max_moves=3000)
    results = [sc.solve(p, limits=sc.Limits(seed=s, **limits)) for s in (seed, other)]
    pair = sc.solve(p, limits=sc.Limits(workers=2, seed=seed, **limits))
    direction = -1 if name == "tree_profit" else 1
    best = min(results, key=lambda r: (direction * r.objective, r.solution.get("makespan", 0)))
    assert pair.solution == best.solution
    assert pair.objective == sc.check(p, pair.solution).objective == best.objective
    assert pair.stats.seed == best.stats.seed
    assert pair.stats.trace_hash == best.stats.trace_hash
    assert pair.stats.moves == sum(r.stats.moves for r in results)
    assert 0 <= pair.stats.first_feasible_seconds <= pair.stats.elapsed_seconds


@pytest.mark.parametrize("name", ("tree_profit", "late_jobs"))
def test_two_workers_without_native_pair_call(name, monkeypatch):
    # A development build of the extension without the pair call falls back
    # to two independent workers and keeps the same winner.
    monkeypatch.delattr(sc._native, "run_pair")
    test_two_workers_keep_checked_winner_and_total_moves(name)
