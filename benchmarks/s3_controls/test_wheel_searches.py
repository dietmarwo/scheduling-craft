"""Checked work-limited examples that distinguish a feature build from the base."""
import unittest

import scheduling_craft as sc

from .campaign_sparse import lot_case
from .feature_boundaries import cases, run


# Each threshold improves on the previous no-feature build. Recompute the cost
# independently. A better future answer should also pass.
PROBES = {
    "lot-sizing-search": ("small-lots", 100_000, 10.25),
    "appointment-search": ("F02/convex", 10_000, 22.25),
    "shift-search": ("F03/exchange", 10_000, 14),
    "personal-search": ("F04/penalized-longer", 10_000, 0),
    "crew-recovery-search": ("F05/overlap", 10_000, 253),
    "baggage-search": ("F06/dominated-profiles", 10_000, 4),
    "crew-roster-search": ("F07/three-roster-exchange", 10_000, 0),
    "cyclic-berth-search": ("F08/periods-128", 10_000, 20.75),
    "gantry-search": ("F09/opposing", 10_000, 23),
    "quay-calls-search": ("F10/blockers-and-sailing", 10_000, 52),
    "surgery-search": ("F11/same-hospital-same-day", 100_000, -229),
    "vehicle-crew-search": ("F12/changeovers", 10_000, 4),
}


class WheelSearches(unittest.TestCase):
    def test_checked_improvements(self):
        fixtures = {name: problem for name, problem, _ in cases()}
        fixtures["small-lots"] = lot_case(9)
        for feature in sc.native_searches():
            with self.subTest(feature=feature):
                name, cap, target = PROBES[feature]
                record, solution = run("cold", fixtures[name], cap)
                self.assertIsNotNone(solution)
                self.assertLessEqual(record["objective"], target + 1e-6)
