import json
import unittest
from types import SimpleNamespace
from unittest.mock import patch

import scheduling_craft as sc

from benchmarks import worker_scaling as scaling


class WorkerScalingTests(unittest.TestCase):
    def test_winner_uses_objective_sense_and_stable_ties(self):
        objectives = [None, -4.5, -3.5, -4.5]
        self.assertEqual(scaling.winner_index(objectives, "min"), 1)
        self.assertEqual(scaling.winner_index(objectives, "max"), 2)
        self.assertIsNone(scaling.winner_index([None, None], "min"))

    def test_cap_conventions(self):
        for workers in scaling.WORKERS:
            self.assertEqual(scaling.move_cap("fixed-total", workers, 1024, 16) * workers, 1024)
            self.assertEqual(scaling.move_cap("fixed-per-worker", workers, 1024, 16), 16)
            self.assertIsNone(scaling.move_cap("time-only", workers, 1024, 16))
        with self.assertRaises(ValueError):
            scaling.move_cap("fixed-total", 8, 1025, 16)

    def test_portfolio_audits_every_candidate_and_uses_common_deadline(self):
        problem = SimpleNamespace(model="test")
        seconds, base_seed = 1.0, 2**64 - 1
        allowances, tokens = {}, {}
        seeds = [(base_seed + i * scaling.SEED_STEP) % 2**64 for i in range(4)]

        def solve(problem, *, limits, cancel):
            self.assertEqual(limits.workers, 1)
            self.assertEqual(limits.max_moves, 50)
            allowances[limits.seed] = limits.seconds
            tokens[limits.seed] = cancel
            return sc.Result("feasible", float(seeds.index(limits.seed)), {"seed": limits.seed},
                             "completed", sc.Stats(15, 0, 0, 0, limits.seed))

        def check(problem, solution):
            return sc.Audit(True, float(seeds.index(solution["seed"])))

        with patch.object(sc, "solve", side_effect=solve), patch.object(sc, "check", side_effect=check) as audit:
            result = scaling.run_arm(problem, "max", 4, seconds, 50, base_seed)
        self.assertEqual(audit.call_count, 4)
        self.assertEqual(result["winner_seed"], seeds[-1])
        self.assertEqual(result["winner_index"], 3)
        self.assertEqual(result["objective"], 3.0)
        self.assertEqual(result["observed_moves"], 60)
        self.assertAlmostEqual(result["portfolio_reserve_s"], .08)
        self.assertAlmostEqual(result["search_allowance_s"], .92)
        self.assertEqual(len({id(token) for token in tokens.values()}), 1)
        self.assertGreaterEqual(result["audited_wall_s"], result["solve_wall_s"])
        for worker in json.loads(result["worker_stats"]):
            self.assertAlmostEqual(worker["started_s"] + allowances[worker["seed"]], .92, places=7)

    def test_incorrect_loser_fails_the_arm(self):
        problem = SimpleNamespace(model="test")

        def solve(problem, *, limits, cancel):
            cost = float(limits.seed != 41)
            return sc.Result("feasible", cost, {"cost": cost}, "completed",
                             sc.Stats(1, 0, 0, 0, limits.seed))

        def audit(problem, solution):
            return sc.Audit(solution["cost"] == 0, solution["cost"])

        with patch.object(sc, "solve", side_effect=solve), patch.object(sc, "check", side_effect=audit):
            with self.assertRaises(AssertionError):
                scaling.run_arm(problem, "min", 4, 1, 10, 41)

    def test_native_and_portfolio_return_checked_tree_witness(self):
        problem = scaling.tree_case(101)
        for workers in scaling.WORKERS:
            with self.subTest(workers=workers):
                result = scaling.run_arm(problem, "max", workers, 3, 4096, 41)
                self.assertEqual(result["status"], "feasible")
                self.assertEqual(result["objective"], sc.check(problem, json.loads(result["solution"])).objective)
                self.assertEqual(result["portfolio_reserve_s"], 0 if workers <= 2 else .1)


if __name__ == "__main__":
    unittest.main()
