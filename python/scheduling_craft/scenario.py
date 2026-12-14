"""Experimental scheduling models."""
from dataclasses import dataclass
from typing import Any, Sequence, ClassVar


@dataclass(frozen=True)
class ScenarioAssignment:
    """Assignment under uncertain demand. See docs/scenario_assignment.md."""
    capacities: Sequence[int]
    demands: Sequence[Sequence[int]]
    release_times: Sequence[int]
    scenarios: Sequence[Any]
    model: ClassVar[str] = "scenario_assignment"


@dataclass(frozen=True)
class Surgery:
    """Operating room allocation. See docs/surgery.md."""
    days: int
    rooms: Sequence[Any]
    availability: Sequence[Sequence[float]]
    deployment_costs: Sequence[Sequence[float]]
    patients: Sequence[Any]
    alpha: float
    model: ClassVar[str] = "surgery"


@dataclass(frozen=True)
class SurgeryRecourse:
    """Surgical planning with recourse. See docs/surgery_recourse.md."""
    days: int
    suites: Sequence[Any]
    patients: Sequence[Any]
    scenarios: Sequence[Sequence[float]]
    model: ClassVar[str] = "surgery_recourse"


@dataclass(frozen=True)
class RobustAppointments:
    """Distributionally robust appointment scheduling. See docs/robust_appointments.md."""
    horizon: float
    assignment_columns: Sequence[Sequence[int]]
    time_columns: Sequence[int]
    integer_columns: Sequence[int]
    objective: Sequence[float]
    objective_offset: float
    row_offsets: Sequence[int]
    columns: Sequence[int]
    coefficients: Sequence[float]
    initial_order: Sequence[int] = ()
    variable_lower: Sequence[float | None] = None
    variable_upper: Sequence[float | None] = None
    row_lower: Sequence[float | None] = None
    row_upper: Sequence[float | None] = None
    model: ClassVar[str] = "robust_appointments"
