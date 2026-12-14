"""Fixed duty pools and skill-constrained nurse assignments."""
from dataclasses import dataclass, field
from typing import Any, ClassVar, Sequence, TypedDict

class Duty(TypedDict):
    trips: Sequence[int]
    cost: float

@dataclass(frozen=True)
class DutyPartition:
    trip_count: int
    duties: Sequence[Duty]
    model: ClassVar[str] = "duty_partition"

class Bounds(TypedDict):
    minimum: int
    maximum: int

class Demand(TypedDict):
    minimum: int
    optimal: int

class Shift(TypedDict):
    consecutive: Bounds

class NurseRules(TypedDict):
    skills: Sequence[int]
    total_work: Bounds
    consecutive_work: Bounds
    consecutive_rest: Bounds
    max_worked_weekends: int

class Nurse(NurseRules, total=False):
    preferred_off: Sequence[Sequence[int]]
    history: Sequence[int | None]

class Weights(TypedDict):
    coverage: int
    consecutive_work: int
    consecutive_shift: int
    consecutive_rest: int
    preference: int
    incomplete_weekend: int
    total_work: int
    worked_weekends: int

@dataclass(frozen=True)
class NurseScheduling:
    skill_count: int
    shifts: Sequence[Shift]
    nurses: Sequence[Nurse]
    demand: Sequence[Sequence[Sequence[Demand]]]
    weights: Weights
    forbidden_successions: Sequence[Sequence[int]] = field(default_factory=list)
    first_weekday: int = 0
    model: ClassVar[str] = "nurse_scheduling"


@dataclass(frozen=True)
class CrewRecovery:
    """Cancellations and crew changes. See docs/crew_recovery.md."""
    stations: int
    tasks: Sequence[Any]
    duties: Sequence[Any]
    taxis: Sequence[Any]
    minimum_connection: int
    duty_change_cost: float
    reassignment_cost: float
    new_transfer_cost: float
    taxi_cost: float
    model: ClassVar[str] = "crew_recovery"


@dataclass(frozen=True)
class CrewRoster:
    """Uncovered pairing minutes. See docs/crew_roster.md."""
    horizon_days: int
    rules: Any
    pairings: Sequence[Any]
    crew: Sequence[Any]
    rest_tail_minutes: int = 0
    model: ClassVar[str] = "crew_roster"


@dataclass(frozen=True)
class PersonalRoster:
    """Individualized roster penalties. See docs/personal_roster.md."""
    shift_count: int
    skill_count: int
    nurses: Sequence[Any]
    demand: Sequence[Sequence[Sequence[int]]]
    demand_penalty: float
    coverage: str
    weekends: Sequence[Sequence[int]] = ()
    rules: Sequence[Any] = ()
    skill_mismatch_penalty: float | None = None
    model: ClassVar[str] = "personal_roster"


@dataclass(frozen=True)
class ShiftRoster:
    """Staffing deviations and request penalties. See docs/shift_roster.md."""
    shift_minutes: Sequence[int]
    nurses: Sequence[Any]
    coverage: Sequence[Sequence[Any]]
    forbidden_successions: Sequence[Sequence[int]] = ()
    requests: Sequence[Any] = ()
    model: ClassVar[str] = "shift_roster"
