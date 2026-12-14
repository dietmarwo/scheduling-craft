"""Resource-constrained, multi-mode, multi-project schedules."""
from dataclasses import dataclass
from typing import Any, ClassVar, Sequence, TypedDict

class Project(TypedDict):
    release: int
    source: int
    sink: int

class Mode(TypedDict):
    duration: int
    renewable: Sequence[int]
    nonrenewable: Sequence[int]

class Job(TypedDict):
    project: int
    successors: Sequence[int]
    modes: Sequence[Mode]

@dataclass(frozen=True)
class MultimodeRCPSP:
    projects: Sequence[Project]
    jobs: Sequence[Job]
    renewable_capacities: Sequence[int]
    nonrenewable_capacities: Sequence[int]
    model: ClassVar[str] = "multimode_rcpsp"


@dataclass(frozen=True)
class PeakCost:
    """Cost of provisioned peak resources. See docs/peak_cost.md."""
    durations: Sequence[int]
    demands: Sequence[Sequence[int]]
    lags: Sequence[Any]
    deadline: int
    costs: Sequence[int]
    model: ClassVar[str] = "peak_cost"


@dataclass(frozen=True)
class CalendarProject:
    """Project duration with signed lags and period sets. See docs/calendar_project.md."""
    durations: Sequence[int]
    lags: Sequence[Any]
    deadline: int
    resources: Sequence[Any]
    sink_deadline_only: bool = False
    model: ClassVar[str] = "calendar_project"


@dataclass(frozen=True)
class LagPacking:
    """Occupied bin and time pairs. See docs/lag_packing.md."""
    weights: Sequence[int]
    capacity: int
    horizon: int
    arcs: Sequence[Any]
    bins_per_period: int | None = None
    model: ClassVar[str] = "lag_packing"


@dataclass(frozen=True)
class LineBalance:
    """Maximum station idle time. See docs/line_balance.md."""
    processing_times: Sequence[int]
    stations: int
    cycle_time: int
    precedence: Sequence[Sequence[int]]
    station_windows: Sequence[Sequence[int]] | None = None
    model: ClassVar[str] = "line_balance"


@dataclass(frozen=True)
class ULine:
    """Cycle time with sequence-dependent setups. See docs/u_line.md."""
    processing_times: Sequence[int]
    stations: int
    precedence: Sequence[Sequence[int]]
    forward_setup_times: Sequence[Sequence[int]]
    backward_setup_times: Sequence[Sequence[int]]
    cycle_time_lower_bound: int | None = None
    cycle_time_upper_bound: int | None = None
    model: ClassVar[str] = "u_line"


@dataclass(frozen=True)
class OrderWindows:
    """Overtime and tardiness of contiguous orders. See docs/order_windows.md."""
    capacities: Sequence[float]
    overtime_cost: float
    orders: Sequence[Any]
    model: ClassVar[str] = "order_windows"


@dataclass(frozen=True)
class LotSizing:
    """Inventory and sequence-dependent setup cost. See docs/lot_sizing.md."""
    demands: Sequence[Sequence[float]]
    holding_costs: Sequence[float]
    minimum_lots: Sequence[float]
    production_limits: Sequence[Sequence[float]]
    machines: Sequence[Any]
    model: ClassVar[str] = "lot_sizing"
