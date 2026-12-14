"""Ordered operations on shared machines."""
from dataclasses import dataclass
from typing import ClassVar, Sequence, TypedDict

class Operation(TypedDict):
    machine: int
    duration: int

class Job(TypedDict):
    operations: Sequence[Operation]
    release_date: int
    weight: int
    due_date: int

@dataclass(frozen=True)
class JobShop:
    machine_count: int
    jobs: Sequence[Job]
    model: ClassVar[str] = "job_shop"


@dataclass(frozen=True)
class FlowShop:
    processing_times: Sequence[Sequence[int]]
    no_idle: Sequence[bool]
    model: ClassVar[str] = "flow_shop"


@dataclass(frozen=True)
class NoWait:
    processing_times: Sequence[Sequence[int]]
    due_dates: Sequence[int]
    model: ClassVar[str] = "no_wait"


class Alternative(TypedDict):
    machine: int
    duration: int


class FlexibleOperation(TypedDict):
    alternatives: Sequence[Alternative]


@dataclass(frozen=True)
class Flexible:
    machine_count: int
    jobs: Sequence[Sequence[FlexibleOperation]]
    preemption_allowed: bool = False
    model: ClassVar[str] = "flexible"
