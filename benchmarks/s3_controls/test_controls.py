"""Correctness checks for the offline controls, run in the matching backend environment."""
from dataclasses import replace
from functools import wraps
from pathlib import Path
import os
import subprocess
import sys
from itertools import product
from time import perf_counter
from unittest import TestCase, skipUnless
from importlib.util import find_spec

import scheduling_craft as sc

from . import line_control, project_control, roster_control


def separate_cp(test):
    """Keep libhighs and CP-SAT apart regardless of test collection order."""
    @wraps(test)
    def isolated(self):
        if os.environ.get("S3_ISOLATED_CP") == "1":
            # Correctness tests use the same warm imports as the control runs.
            # Installation and process startup get separate cold tests.
            __import__("ortools.sat.python.cp_model")
            if isinstance(self, ProjectControls):
                __import__("pyjobshop")
            return test(self)
        # pytest can collect this package as s3_controls. The fresh child
        # starts at the repository root and imports through benchmarks.
        module = type(self).__module__.rsplit(".", 1)[-1]
        name = f"benchmarks.s3_controls.{module}.{type(self).__name__}.{test.__name__}"
        subprocess.run([sys.executable, "-B", "-m", "unittest", name],
                       cwd=Path(__file__).resolve().parents[2], check=True, timeout=60,
                       env=dict(os.environ, S3_ISOLATED_CP="1"))
    return isolated


@skipUnless(find_spec("pyjobshop") is not None, "requires PyJobShop")
class ProjectControls(TestCase):
    @separate_cp
    def test_exhaustive_delay_and_makespan(self):
        fixtures = [project_control.tie_fixture()]
        fixtures.extend(project_control.case(seed, tiny=True) for seed in range(31990, 31996))
        for problem in fixtures:
            with self.subTest(problem=problem):
                (delay, makespan), witness = project_control.exhaustive(problem)
                solution, info = project_control.pyjobshop(problem, perf_counter() + 2)
                self.assertEqual(info["status"], "Optimal")
                self.assertEqual(sc.check(problem, witness).objective, delay)
                self.assertEqual(sc.check(problem, solution).objective, delay)
                self.assertEqual(solution["makespan"], makespan)
        self.assertEqual(project_control.exhaustive(fixtures[0])[0], (1, 4))

    @separate_cp
    def test_zero_length_mode_consumes_material_and_no_renewable_capacity(self):
        problem = project_control.tie_fixture()
        jobs = list(problem.jobs)
        jobs[1] = dict(jobs[1], modes=[
            dict(duration=0, renewable=[99], nonrenewable=[5]),
            dict(duration=2, renewable=[1], nonrenewable=[0]),
        ])
        for capacity, expected in [(6, 0), (5, 1)]:
            instance = replace(problem, jobs=jobs, nonrenewable_capacities=[capacity])
            solution, info = project_control.pyjobshop(instance, perf_counter() + 2)
            self.assertEqual(info["status"], "Optimal")
            self.assertEqual(solution["assignments"][1]["mode"], expected)
            self.assertTrue(sc.check(instance, solution).feasible)


@skipUnless(find_spec("ortools") is not None, "requires OR-Tools")
class RosterControls(TestCase):
    @separate_cp
    def test_matches_exhaustive_small_block_and_freezes_complement(self):
        problem, incumbent = roster_control.case(31110)
        people, first, stop = [0, 1], 0, 2
        original = incumbent["assignments"]
        choices = [
            [None, *(dict(shift=s, skill=k) for s in range(len(problem.shifts))
                      for k in problem.nurses[n]["skills"])]
            for n in people
        ]
        scores = []
        for assignments in product(*[list(product(choice, repeat=stop-first)) for choice in choices]):
            rows = original.copy()
            for n, block in zip(people, assignments):
                rows[n] = [*original[n][:first], *block, *original[n][stop:]]
            audit = sc.check(problem, dict(assignments=rows))
            if audit.feasible:
                scores.append(audit.objective)
        answer, info = roster_control.repair(problem, incumbent, people, first, stop, perf_counter()+2)
        self.assertEqual(info["status"], "OPTIMAL")
        self.assertEqual(sc.check(problem, answer).objective, min(scores))
        for n, row in enumerate(answer["assignments"]):
            for d, assignment in enumerate(row):
                if n not in people or not first <= d < stop:
                    self.assertEqual(assignment, original[n][d])

    @separate_cp
    def test_expired_repair_returns_incumbent(self):
        problem, incumbent = roster_control.case(31111)
        answer, info = roster_control.repair(problem, incumbent, [0], 1, 3, perf_counter())
        self.assertEqual(answer, incumbent)
        self.assertEqual(info["status"], "model_budget_exhausted")


@skipUnless(find_spec("didppy") is not None, "requires DIDPPy")
class LineControls(TestCase):
    def test_exhaustive_fixed_stations(self):
        for seed in range(31990, 31996):
            problem = line_control.case(seed, tiny=True)
            with self.subTest(seed=seed):
                score, witness = line_control.exhaustive(problem)
                answer, info = line_control.didp(problem, perf_counter() + 2)
                self.assertEqual(info["status"], "optimal")
                self.assertEqual(info["external_objective"], score)
                self.assertEqual(sc.check(problem, witness).objective, score)
                self.assertEqual(sc.check(problem, answer).objective, score)

    def test_station_count_solution_leaves_idle_time(self):
        problem = sc.project.LineBalance([4, 2, 2, 2], 3, 6, [])
        score, _ = line_control.exhaustive(problem)
        self.assertEqual(sc.check(problem, dict(assignment=[0, 0, 1, 1])).objective, 6)
        self.assertEqual(score, 4)
        self.assertEqual(line_control.didp(problem, perf_counter() + 2)[1]["external_objective"], 4)


@skipUnless(find_spec("highspy") is not None, "requires HiGHS")
class DutyControls(TestCase):
    def test_warm_handoff_checks_start_and_retains_fractional_incumbent(self):
        from dataclasses import asdict
        from scheduling_craft import duty_mip

        problem = sc.roster.DutyPartition(3, [
            dict(trips=[0], cost=1.2), dict(trips=[1], cost=1.4),
            dict(trips=[2], cost=1.5), dict(trips=[0, 1], cost=1.1),
            dict(trips=[1, 2], cost=1.0),
        ])
        start = dict(selected_duties=[0, 1, 2])
        self.assertEqual(duty_mip.solve(asdict(problem), 0, initial=start), start)
        solved = duty_mip.solve(asdict(problem), 1, initial=start)
        audit = sc.check(problem, solved)
        self.assertTrue(audit.feasible)
        self.assertAlmostEqual(audit.objective, 2.2)
        with self.assertRaises(ValueError):
            duty_mip.solve(asdict(problem), 0, initial=dict(selected_duties=[0, 3, 4]))
