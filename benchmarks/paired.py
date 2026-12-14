"""Paired constructor and complete policy, each given the same upper limits."""
import argparse
from dataclasses import asdict
import hashlib
import json
import scheduling_craft as sc
from synthetic import cases


def run(seed, scale, seconds, moves):
    limits = sc.Limits(seed=seed, seconds=seconds, max_moves=moves)
    for p in cases(seed, scale):
        for method in (sc.construct, sc.solve):
            result = method(p, limits=limits)
            if result.solution is not None:
                check = sc.check(p, result.solution)
                assert check.feasible and check.objective == result.objective
            row = asdict(result)
            witness = json.dumps(row.pop("solution"), sort_keys=True).encode()
            row.update(model=p.model, method=method.__name__, scale=scale,
                       solution_sha256=hashlib.sha256(witness).hexdigest())
            print(json.dumps(row), flush=True)


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--seed", type=int, default=41)
    p.add_argument("--scale", type=int, default=1)
    p.add_argument("--seconds", type=float, default=1)
    p.add_argument("--moves", type=int, default=100_000)
    run(**vars(p.parse_args()))
