"""Independent witness regressions for the optional joint energy backends."""
from importlib.util import find_spec
from pathlib import Path
import runpy
import unittest


def example(name):
    source = Path(__file__).parents[1] / "examples" / f"{name}.py"
    return runpy.run_path(str(source))["example"]()


@unittest.skipUnless(find_spec("highspy") is not None, "HiGHS optional backend is missing")
class CoupledEnergyTest(unittest.TestCase):
    def test_gas_power_rejects_an_inadequate_pipeline_pressure_drop(self):
        problem = example("gas_power")
        result = problem.solve()
        self.assertIsNotNone(result)
        values = result["decisions"]
        self.assertAlmostEqual(result["objective"], problem.check(values))
        values["pressure_squared", 0, 2] = values["pressure_squared", 1, 2]
        with self.assertRaisesRegex(ValueError, "pressure drop"):
            problem.check(values)

    def test_expansion_balances_and_branch_inheritance_are_checked(self):
        problem = example("expansion_tree")
        result = problem.solve()
        self.assertIsNotNone(result)
        self.assertAlmostEqual(result["objective"], problem.check(result))
        scenario = result["blocks"]["high", "weekday", 0]
        scenario["forward"][1, 0] += 1
        with self.assertRaisesRegex(ValueError, "nodal power balance"):
            problem.check(result)
        scenario["forward"][1, 0] -= 1
        result["investments"]["initial"][0][1] = 1
        result["investments"]["high"][0][1] = 1
        with self.assertRaisesRegex(ValueError, "repeats"):
            problem.check(result)
