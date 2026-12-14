from dataclasses import asdict
import runpy
from pathlib import Path
import pytest
import scheduling_craft as sc
from scheduling_craft import duty_mip, shop_cp


def example(name):
    return runpy.run_path(str(Path(__file__).resolve().parents[1]/"examples"/(name+".py")))["example"]()


def test_cp_sat():
    import sys
    loaded = "ortools.sat.python.cp_model" in sys.modules
    pytest.importorskip("ortools")
    p = example("job_shop")
    assert shop_cp.solve(asdict(p), 0) is None
    s = shop_cp.solve(asdict(p), 2)
    assert s is not None and sc.check(p, s).feasible
    assert ("ortools.sat.python.cp_model" in sys.modules) == loaded


def test_highs():
    pytest.importorskip("highspy")
    p = example("duty_partition")
    start = {"selected_duties": [0, 1]}
    assert duty_mip.solve(asdict(p), 0, initial=start) == start
    for initial in (None, start):
        s = duty_mip.solve(asdict(p), 2, initial=initial)
        assert s is not None
        assert sc.check(p, s).objective == pytest.approx(1.95)


def test_lp_ip_with_json_heuristic():
    lp = pytest.importorskip("lp_ip_craft")
    if not hasattr(lp, "compile_heuristic"):
        pytest.skip("requires the partition API and JSON heuristic compiler")
    p = example("duty_partition")
    start = {"selected_duties": [0, 1]}
    policy = {
        "schema": "lp-ip-craft/heuristic/1", "target": "exact_cover", "requires": [],
        "steps": [{"op": "construct", "row": "fewest_candidates",
                   "minimize": ["feature", "cost"], "restarts": 3, "choice": {"top_k": 2}}],
    }
    for program in (None, policy):
        s = duty_mip.solve_lp_ip(asdict(p), 2, initial=start, policy=program)
        a = sc.check(p, s)
        assert a.feasible and a.objective <= sc.check(p, start).objective
