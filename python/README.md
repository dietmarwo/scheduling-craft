# scheduling-craft

Native scheduling solvers with independent checkers, written in Rust, for Python 3.10 and later. Each of the 42 models has a constructor, a bounded improvement search and a checker that recomputes feasibility and the objective from a proposed schedule. No external solver is needed at runtime.

This is an alpha release. Each model supports the specific assumptions in its guide.

## Native search selection

From 0.2.0 on, `scheduling_craft.native_searches()` returns
the optional Rust searches compiled into the extension. Model support and
search eligibility are distinct. An input outside a search's size limits
uses the general solver. Work counts and solution traces can change when
a search is enabled. Keep the package version and the compiled feature list
with benchmark results. For earlier packages, including 0.1.1, this
query is unavailable.

0.3.0 adds recovery and repair steps to the lot-sizing, cyclic berth, quay
and crew searches. From 0.3.0 on, lot sizing also counts each simplex pivot
as work, so a fixed move cap stops at a different point than in 0.2.0.
Time-only limits are not affected by that change.

0.4.0 strengthens the quay, cyclic berth and lot-sizing searches and changes
five models in default builds too, so fixed-work results can differ from
0.3.0. See the changelog.

0.5.0 changes only Python code; native search results are the same as in
0.4.0.


## Install

```sh
python -m pip install scheduling-craft
```

The wheels use the stable ABI (`abi3`), so one wheel serves CPython 3.10 and every later version on Linux (x86-64, aarch64), macOS (x86-64, arm64) and Windows (x64). Other platforms build from the source distribution, which needs a recent stable Rust.

Optional extras: `scheduling-craft[mip]` adds HiGHS, SciPy and NumPy for the duty-selection and dispatch controls and the four energy planning entry points; `scheduling-craft[cp]` adds the OR-Tools CP-SAT job-shop control and shuttle dispatch optimization.

## Example

```python
import scheduling_craft as sc

p = sc.parallel.LoadBalance([8, 7, 6, 5, 4], machines=2)
start = sc.construct(p, method="lpt")
result = sc.solve(p, initial=start.solution, method="subset_sum",
                  limits=sc.Limits(seconds=1, max_moves=20000, seed=41))
audit = sc.check(p, result.solution)
assert audit.feasible and audit.objective == 0
print(result.solution, result.stats)
```

The two final loads are 15 and 15. `solve(p, limits=...)` constructs and improves in one call; `improve(p, solution, limits=...)` resumes from a checked schedule; `validate(p)` raises on malformed models. Pass `cancel=sc.Cancellation()` to stop a search from another thread.

## Models

Since 0.4.0 the separate Python `scheduling_craft.shuttle` solver handles
catalogue routes, passenger releases and reusable vehicles. The **cp** extra
enables optional CP-SAT improvement. See the
[guide](https://github.com/dietmarwo/scheduling-craft/blob/main/docs/shuttle.md).

0.5.0 lets `shuttle.solve` start from a checked plan (`initial=`) and adds
recovery steps, so more near-saturated feasible instances get a plan; `None`
remains possible. With the **mip** extra, `scheduling_craft.shuttle_flow` adds
a vehicle-flow model with lower bounds and checked MIP starts. The
[hybrid](https://github.com/dietmarwo/scheduling-craft/blob/main/docs/shuttle-hybrid.md)
in `scheduling_craft.shuttle_hybrid` is experimental; `shuttle.solve` remains
the recommended solver. Some highspy and OR-Tools builds cannot both be loaded
into one process: on such installations, calling the flow modules makes CP-SAT
unavailable to later `shuttle.solve` calls in that process.

| Family | Models |
|---|---|
| Parallel machines | `LoadBalance`, `WeightedTardiness`, `WeightedCompletion`, `LateJobs`, `CompactTardiness`, `Batch` |
| Shops | `JobShop`, `Flexible`, `FlowShop`, `NoWait` |
| Projects and production | `MultimodeRCPSP`, `PeakCost`, `CalendarProject`, `LagPacking`, `LineBalance`, `ULine`, `OrderWindows`, `LotSizing` |
| Rosters and crews | `DutyPartition`, `NurseScheduling`, `CrewRecovery`, `CrewRoster`, `PersonalRoster`, `ShiftRoster` |
| Transit | `DepotRoutes`, `RailTimetable`, `BusTimetable`, `VehicleCrew` |
| Scenarios and healthcare | `ScenarioAssignment`, `Surgery`, `SurgeryRecourse`, `RobustAppointments` |
| Terminals and air traffic | `Baggage`, `CraneProfile`, `CyclicBerth`, `QuayCalls`, `Gantry`, `LockQuay`, `AirTraffic` |
| Energy | `UnitCommitment`, `CommonCommitment`, `TreeProfit` (maximizes) |

Every model has a guide and a runnable example; see the [model table](https://github.com/dietmarwo/scheduling-craft#readme) and the [tutorial](https://github.com/dietmarwo/scheduling-craft/blob/main/docs/tutorial.md).

## Status and limits

- `feasible` means the returned schedule passed the full model checker. Neither `feasible` nor `no_incumbent` proves optimality or infeasibility.
- Stopping is cooperative. Validation, serialization and optional backend calls can run past the requested time; use a separate process and a safety margin for a hard deadline.
- Integer costs cross the API as double precision; keep exact comparisons below 2^53.

[Source and issues](https://github.com/dietmarwo/scheduling-craft) · [Changelog](https://github.com/dietmarwo/scheduling-craft/blob/main/CHANGELOG.md) · MIT license
