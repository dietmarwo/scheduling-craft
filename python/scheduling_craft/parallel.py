"""Parallel-machine scheduling with shared and machine-specific durations."""
from dataclasses import dataclass
from typing import ClassVar, Sequence, TypedDict

class Job(TypedDict):
    processing_time: int
    weight: int
    due_date: int

@dataclass(frozen=True)
class LoadBalance:
    processing_times: Sequence[int]
    machines: int
    model: ClassVar[str] = "load_balance"

@dataclass(frozen=True)
class WeightedTardiness:
    jobs: Sequence[Job]
    machines: int
    horizon: int
    model: ClassVar[str] = "weighted_tardiness"


@dataclass(frozen=True)
class WeightedCompletion:
    machines: int
    processing_times: Sequence[Sequence[float]]
    weights: Sequence[float]
    model: ClassVar[str] = "weighted_completion"


@dataclass(frozen=True)
class LateJobs:
    machines: int
    processing_times: Sequence[Sequence[float]]
    weights: Sequence[float]
    due_dates: Sequence[float]
    model: ClassVar[str] = "late_jobs"


class BatchJob(TypedDict):
    release: int
    duration: int
    size: int


@dataclass(frozen=True)
class Batch:
    jobs: Sequence[BatchJob]
    machines: int
    capacity: int
    model: ClassVar[str] = "batch"


@dataclass(frozen=True)
class CompactTardiness:
    jobs: Sequence[Job]
    machines: int
    horizon: int
    model: ClassVar[str] = "compact_tardiness"
