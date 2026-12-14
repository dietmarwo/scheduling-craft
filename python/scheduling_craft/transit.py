"""Vehicle paths, passenger queues and timetable selection."""
from dataclasses import dataclass
from typing import Any, Sequence, ClassVar


@dataclass(frozen=True)
class DepotRoutes:
    """Depot-consistent fleet cost. See docs/depot_routes.md."""
    trips: Sequence[Any]
    depots: Sequence[Any]
    connections: Sequence[Any]
    model: ClassVar[str] = "depot_routes"


@dataclass(frozen=True)
class RailTimetable:
    """Passenger waiting under capacity constraints. See docs/rail_timetable.md."""
    rates: Sequence[float]
    period: float
    services: int
    capacity: float
    min_gap: float
    max_gap: float
    model: ClassVar[str] = "rail_timetable"


@dataclass(frozen=True)
class BusTimetable:
    """Fleet and headway penalties. See docs/bus_timetable.md."""
    trips: Sequence[Any]
    lines: int
    vehicle_cost: int
    weight: float
    model: ClassVar[str] = "bus_timetable"


@dataclass(frozen=True)
class VehicleCrew:
    """Integrated vehicle and driver cost. See docs/vehicle_crew.md."""
    trips: Sequence[Any]
    depots: Sequence[int]
    travel_times: Sequence[Sequence[float]]
    duty_types: Sequence[Any]
    sign_on: float
    sign_off: float
    changeovers: bool
    model: ClassVar[str] = "vehicle_crew"
