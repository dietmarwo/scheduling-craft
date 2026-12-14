"""Experimental scheduling models."""
from dataclasses import dataclass
from typing import Any, Sequence, ClassVar


@dataclass(frozen=True)
class Baggage:
    """Baggage assignment. See docs/baggage.md."""
    periods: int
    carousels: Sequence[Any]
    flights: Sequence[Any]
    storage_capacity: Sequence[int]
    depletion_rate: int
    depletion_offset: int
    working_rate: int
    peaks: Sequence[Sequence[int]]
    target: float
    thresholds: Sequence[float]
    penalties: Sequence[float]
    model: ClassVar[str] = "baggage"


@dataclass(frozen=True)
class CraneProfile:
    """Berth and crane profile assignment. See docs/crane_profile.md."""
    horizon: int
    steps_per_shift: int
    crane_capacity: int
    berth_windows: Sequence[Sequence[int]]
    vessels: Sequence[Any]
    berth_weight: float
    time_weight: float
    model: ClassVar[str] = "crane_profile"


@dataclass(frozen=True)
class CyclicBerth:
    """Cyclic berth allocation. See docs/cyclic_berth.md."""
    crane_capacity: Sequence[int]
    loading_distances: Sequence[Sequence[float]]
    unloading_distances: Sequence[float]
    transport_weight: float
    vessels: Sequence[Any]
    model: ClassVar[str] = "cyclic_berth"


@dataclass(frozen=True)
class QuayCalls:
    """Quay call scheduling. See docs/quay_calls.md."""
    ports: Sequence[Any]
    ships: Sequence[Any]
    position_factor: float
    waiting_weight: float
    handling_weight: float
    delay_weight: float
    late_weight: float
    model: ClassVar[str] = "quay_calls"


@dataclass(frozen=True)
class Gantry:
    """Gantry crane scheduling. See docs/gantry.md."""
    end_slot: int
    service: int
    initial: Sequence[int]
    targets: Sequence[int]
    landside: Sequence[Any]
    model: ClassVar[str] = "gantry"


@dataclass(frozen=True)
class LockQuay:
    """Lock and quay scheduling. See docs/lock_quay.md."""
    chamber_width: float
    chamber_length: float
    lock_open: float
    lock_duration: float
    lock_spacing: float
    horizon: float
    berth_objective: Any
    ships: Sequence[Any]
    berths: Sequence[Any]
    model: ClassVar[str] = "lock_quay"


@dataclass(frozen=True)
class AirTraffic:
    """Flight displacement and expected delays. See docs/air_traffic.md."""
    flights: Sequence[Any]
    displacement: int
    aircraft: Sequence[Sequence[int]]
    passengers: Sequence[Sequence[int]]
    envelopes: Sequence[Sequence[Sequence[Sequence[float]]]]
    scenarios: Sequence[Any]
    rho: float
    model: ClassVar[str] = "air_traffic"
