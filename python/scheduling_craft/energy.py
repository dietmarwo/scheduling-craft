"""Single-bus thermal generation with piecewise costs."""
from dataclasses import dataclass
from typing import Any, ClassVar, Sequence, TypedDict

class Segment(TypedDict):
    width: float
    marginal_cost: float

class Startup(TypedDict):
    maximum_downtime: int | None
    cost: float

class Generator(TypedDict):
    minimum_output: float
    maximum_output: float
    ramp_up: float
    ramp_down: float
    startup_limit: float
    shutdown_limit: float
    minimum_up: int
    minimum_down: int
    initial_duration: int
    initial_output: float
    no_load_cost: float
    production_cost: Sequence[Segment]
    startup_cost: Sequence[Startup]

@dataclass(frozen=True)
class UnitCommitment:
    generators: Sequence[Generator]
    demand: Sequence[float]
    reserve: Sequence[float]
    model: ClassVar[str] = "unit_commitment"


@dataclass(frozen=True)
class CommonCommitment:
    """Common commitment across scenarios. See docs/common_commitment.md."""
    units: Sequence[Any]
    scenarios: Sequence[Any]
    model: ClassVar[str] = "common_commitment"


@dataclass(frozen=True)
class TreeProfit:
    """Expected profit on a scenario tree (maximize). See docs/tree_profit.md."""
    nodes: Sequence[Any]
    min_power: float
    max_power: float
    ramp_up: float
    ramp_down: float
    min_up: int
    min_down: int
    startup_cost: float
    shutdown_cost: float
    operating_cost: float
    variable_cost: float
    fuel_segments: Sequence[Any] = ()
    model: ClassVar[str] = "tree_profit"


def __getattr__(name: str):
    """Load optional optimization modules only at the explicit entry point."""
    from importlib import import_module
    module = {"ClusterInvestment": "grid_opt", "GridInvestment": "grid_opt",
              "GasPower": "gas_power_opt", "ExpansionTree": "expansion_tree_opt"}.get(name)
    if module is None:
        raise AttributeError(name)
    return getattr(import_module("." + module, __package__), name)
