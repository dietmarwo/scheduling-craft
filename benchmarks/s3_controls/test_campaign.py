"""Regression checks for the paired campaign receipt contract."""

import json
from pathlib import Path
from random import Random
import sys
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from . import campaign


class CampaignTest(unittest.TestCase):
    def test_cli_time_only_receives_none(self):
        default = ["campaign", "run", "--models", "u_line", "--output", "unused"]
        with patch.object(campaign, "replay") as replay:
            for options, expected in (([], 1_000_000), (["--time-only"], None)):
                with self.subTest(options=options), patch.object(sys, "argv", default + options):
                    campaign.main()
                    self.assertEqual(replay.call_args.args[0].max_moves, expected)

    def test_resume_rejects_changed_binary_under_same_version(self):
        for disjoint in (False, True):
            with self.subTest(disjoint=disjoint):
                self.assert_changed_binary_rejected(disjoint)

    def assert_changed_binary_rejected(self, disjoint):
        control = campaign.CONTROLS["u_line"]
        seed = 78000
        order = ["native", control.backend]
        Random(seed).shuffle(order)
        problem = control.generate(seed)
        package = {"scheduling-craft": "0.2.0", "ortools": "pin",
                   "protobuf": "pin", "numpy": "pin"}
        receipt = dict(
            model="u_line", seconds=10, seed=seed, affinity=[2],
            arm=order[0], sha256=campaign.problem_digest(problem),
            max_moves=1_000_000, pins=package, build={"binary_sha256": "before"},
            pair_order=0, wheel_sha256=None,
            external_contract=dict(
                code="hash", python={"version": "fixture"},
                packages={key: "hash" for key in package if key != "scheduling-craft"},
                pins={key: value for key, value in package.items() if key != "scheduling-craft"},
                threads=dict.fromkeys(("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS",
                                       "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS")),
            ),
        )
        with TemporaryDirectory() as directory:
            output = Path(directory) / "run.jsonl"
            original = json.dumps(receipt) + "\n"
            output.write_text(original)
            args = SimpleNamespace(
                models=["u_line"], seconds=[10], first=seed + int(disjoint), count=1,
                max_moves=1_000_000, output=output, reuse_external=[], wheel_sha256=None,
            )
            with (
                patch.object(campaign.os, "sched_getaffinity", return_value={2}),
                patch.dict(campaign.os.environ, {}, clear=True),
                patch.object(campaign, "file_digest", return_value="hash"),
                patch.object(campaign, "package_digest", return_value="hash"),
                patch.object(campaign, "scheduling_build", return_value={"binary_sha256": "after"}),
                patch.object(campaign, "runtime_identity", return_value={"version": "fixture"}),
                patch.object(campaign, "version", side_effect=package.__getitem__),
                patch.object(campaign, "import_module"),
                patch.object(campaign, "run_arm", side_effect=AssertionError("Solver run on mismatched receipt")),
            ):
                with self.assertRaisesRegex(SystemExit, "changed input or build"):
                    campaign.replay(args)
            self.assertEqual(output.read_text(), original)


    def test_ortools_runtime_contract_covers_direct_imports(self):
        for backend in ("cp_sat", "cp_sat_balance", "pyjobshop"):
            with self.subTest(backend=backend):
                self.assertTrue({"ortools", "pandas", "numpy", "protobuf"} <=
                                set(campaign.PACKAGES[backend]))

    def test_changed_runtime_does_not_resume_same_build(self):
        with TemporaryDirectory() as directory:
            output = Path(directory) / "historical.jsonl"
            receipt = dict(model="u_line", seconds=10, seed=1, arm="native",
                           affinity=[2], build={"binary_sha256": "unchanged"},
                           wheel_sha256=None, external_contract={"python": {"version": "old"}})
            original = json.dumps(receipt) + "\n"
            output.write_text(original)
            args = SimpleNamespace(models=["u_line"], seconds=[10], first=2, count=1,
                                   max_moves=None, output=output, reuse_external=[], wheel_sha256=None)
            with (
                patch.object(campaign.os, "sched_getaffinity", return_value={2}),
                patch.object(campaign, "scheduling_build", return_value=receipt["build"]),
                patch.object(campaign, "runtime_identity", return_value={"version": "new"}),
                patch.object(campaign, "run_arm", side_effect=AssertionError("Unexpected solver run")),
            ):
                with self.assertRaisesRegex(SystemExit, "new output"):
                    campaign.replay(args)
            self.assertEqual(output.read_text(), original)

    def test_reuse_external_rejects_a_different_interpreter(self):
        name = "u_line"
        control = campaign.CONTROLS[name]
        seed = 78000
        methods = ["native", control.backend]
        Random(seed).shuffle(methods)
        packages = {package: "hash" for package in campaign.PACKAGES[control.backend]}
        expected_python = {"version": "current"}
        base = dict(model=name, seconds=10, seed=seed, arm=control.backend, affinity=[2],
                    sha256=campaign.problem_digest(control.generate(seed)), max_moves=None,
                    pair_order=methods.index(control.backend), build={"binary_sha256": "donor"},
                    solution=None, objective=None, status="TIME", stop_reason="time")

        for same_runtime in (False, True):
            with self.subTest(same_runtime=same_runtime), TemporaryDirectory() as directory:
                donor = Path(directory) / "donor.jsonl"
                output = Path(directory) / "new.jsonl"
                contract = dict(
                    code="hash", packages=packages, pins=dict.fromkeys(packages, "pin"),
                    python=expected_python if same_runtime else {"version": "previous"},
                    threads=dict.fromkeys(("OMP_NUM_THREADS", "OPENBLAS_NUM_THREADS",
                                           "MKL_NUM_THREADS", "NUMEXPR_NUM_THREADS")),
                )
                donor.write_text(json.dumps(base | {"external_contract": contract}) + "\n")
                args = SimpleNamespace(models=[name], seconds=[10], first=seed, count=1,
                                       max_moves=None, output=output, reuse_external=[donor],
                                       wheel_sha256=None)
                with (
                    patch.object(campaign.os, "sched_getaffinity", return_value={2}),
                    patch.dict(campaign.os.environ, {}, clear=True),
                    patch.object(campaign, "scheduling_build", return_value={"binary_sha256": "new"}),
                    patch.object(campaign, "runtime_identity", return_value=expected_python),
                    patch.object(campaign, "version", return_value="pin"),
                    patch.object(campaign, "package_digest", return_value="hash"),
                    patch.object(campaign, "file_digest", return_value="hash"),
                    patch.object(campaign, "import_module"),
                    patch.object(campaign, "run_arm", return_value={"stop_reason": "time"}) as solve,
                ):
                    campaign.replay(args)
                self.assertEqual(solve.call_count, 1 if same_runtime else 2)
                rows = [json.loads(line) for line in output.read_text().splitlines()]
                external = next(row for row in rows if row["arm"] == control.backend)
                self.assertEqual("reused_from_build" in external, same_runtime)
