<p align="center">
  <img src="docs/images/scheduling-craft.png" alt="scheduling-craft: scheduling in Rust and Python" width="100%">
</p>

# scheduling-craft

42 native scheduling solvers for Rust and Python. Each model has a bounded search or witness constructor and a checker that recomputes feasibility and objective from a proposed schedule. TreeProfit maximizes expected profit. The other native models minimize cost. The core uses Rust, Serde and JSON. It needs no external solver at runtime.

Development status: alpha. Each model supports the specific assumptions in its guide.

| Python model | Objective | Guide and example |
|---|---|---|
| `parallel.LoadBalance` | Normalized dispersion of machine loads | [Guide](docs/load_balance.md) · [Run](examples/load_balance.py) |
| `parallel.WeightedTardiness` | Weighted tardiness under a hard horizon | [Guide](docs/weighted_tardiness.md) · [Run](examples/weighted_tardiness.py) |
| `parallel.WeightedCompletion` | Weighted completion on identical or unrelated machines | [Guide](docs/weighted_completion.md) · [Run](examples/weighted_completion.py) |
| `parallel.LateJobs` | Weight of omitted jobs with due-date-feasible retained jobs | [Guide](docs/late_jobs.md) · [Run](examples/late_jobs.py) |
| `parallel.CompactTardiness` | Weighted tardiness without initial or internal idle time | [Guide](docs/compact_tardiness.md) · [Run](examples/compact_tardiness.py) |
| `parallel.Batch` | Sum of member completion times in capacity-limited batches | [Guide](docs/batch.md) · [Run](examples/batch.py) |
| `shop.Flexible` | Makespan with eligible machines and optional preemption | [Guide](docs/flexible.md) · [Run](examples/flexible.py) |
| `shop.FlowShop` | Permutation makespan with mixed no-idle machines | [Guide](docs/flow_shop.md) · [Run](examples/flow_shop.py) |
| `shop.NoWait` | Permutation makespan with no waiting inside jobs and hard due dates | [Guide](docs/no_wait.md) · [Run](examples/no_wait.py) |
| `shop.JobShop` | Weighted tardiness of fixed-route jobs | [Guide](docs/job_shop.md) · [Run](examples/job_shop.py) |
| `project.MultimodeRCPSP` | Total delay across projects sharing resources | [Guide](docs/multimode_rcpsp.md) · [Run](examples/multimode_rcpsp.py) |
| `roster.DutyPartition` | Cost of an exact cover from a supplied duty pool | [Guide](docs/duty_partition.md) · [Run](examples/duty_partition.py) |
| `roster.NurseScheduling` | Penalties subject to skills, coverage and succession rules | [Guide](docs/nurse_scheduling.md) · [Run](examples/nurse_scheduling.py) |
| `energy.UnitCommitment` | Thermal startup, commitment and dispatch cost | [Guide](docs/unit_commitment.md) · [Run](examples/unit_commitment.py) |
| `project.PeakCost` | Cost of provisioned peak resources | [Guide](docs/peak_cost.md) · [Run](examples/peak_cost.py) |
| `project.CalendarProject` | Project duration with signed lags and period sets | [Guide](docs/calendar_project.md) · [Run](examples/calendar_project.py) |
| `project.LagPacking` | Occupied bin and time pairs | [Guide](docs/lag_packing.md) · [Run](examples/lag_packing.py) |
| `project.LineBalance` | Maximum station idle time | [Guide](docs/line_balance.md) · [Run](examples/line_balance.py) |
| `project.ULine` | Cycle time with sequence-dependent setups | [Guide](docs/u_line.md) · [Run](examples/u_line.py) |
| `project.OrderWindows` | Overtime and tardiness of contiguous orders | [Guide](docs/order_windows.md) · [Run](examples/order_windows.py) |
| `project.LotSizing` | Inventory and sequence-dependent setup cost | [Guide](docs/lot_sizing.md) · [Run](examples/lot_sizing.py) |
| `roster.CrewRecovery` | Cancellations and crew changes | [Guide](docs/crew_recovery.md) · [Run](examples/crew_recovery.py) |
| `roster.CrewRoster` | Uncovered pairing minutes | [Guide](docs/crew_roster.md) · [Run](examples/crew_roster.py) |
| `roster.PersonalRoster` | Individualized roster penalties | [Guide](docs/personal_roster.md) · [Run](examples/personal_roster.py) |
| `roster.ShiftRoster` | Staffing deviations and request penalties | [Guide](docs/shift_roster.md) · [Run](examples/shift_roster.py) |
| `transit.DepotRoutes` | Depot-consistent fleet cost | [Guide](docs/depot_routes.md) · [Run](examples/depot_routes.py) |
| `transit.RailTimetable` | Passenger waiting under capacity constraints | [Guide](docs/rail_timetable.md) · [Run](examples/rail_timetable.py) |
| `transit.BusTimetable` | Fleet and headway penalties | [Guide](docs/bus_timetable.md) · [Run](examples/bus_timetable.py) |
| `transit.VehicleCrew` | Integrated vehicle and driver cost | [Guide](docs/vehicle_crew.md) · [Run](examples/vehicle_crew.py) |
| `scenario.ScenarioAssignment` | Assignment under uncertain demand | [Guide](docs/scenario_assignment.md) · [Run](examples/scenario_assignment.py) |
| `scenario.Surgery` | Operating room allocation | [Guide](docs/surgery.md) · [Run](examples/surgery.py) |
| `scenario.SurgeryRecourse` | Surgical planning with recourse | [Guide](docs/surgery_recourse.md) · [Run](examples/surgery_recourse.py) |
| `scenario.RobustAppointments` | Distributionally robust appointment scheduling | [Guide](docs/robust_appointments.md) · [Run](examples/robust_appointments.py) |
| `terminal.Baggage` | Baggage assignment | [Guide](docs/baggage.md) · [Run](examples/baggage.py) |
| `terminal.CraneProfile` | Berth and crane profile assignment | [Guide](docs/crane_profile.md) · [Run](examples/crane_profile.py) |
| `terminal.CyclicBerth` | Cyclic berth allocation | [Guide](docs/cyclic_berth.md) · [Run](examples/cyclic_berth.py) |
| `terminal.QuayCalls` | Quay call scheduling | [Guide](docs/quay_calls.md) · [Run](examples/quay_calls.py) |
| `terminal.Gantry` | Gantry crane scheduling | [Guide](docs/gantry.md) · [Run](examples/gantry.py) |
| `terminal.LockQuay` | Lock and quay scheduling | [Guide](docs/lock_quay.md) · [Run](examples/lock_quay.py) |
| `terminal.AirTraffic` | Flight displacement and expected delays | [Guide](docs/air_traffic.md) · [Run](examples/air_traffic.py) |
| `energy.CommonCommitment` | Common commitment across scenarios | [Guide](docs/common_commitment.md) · [Run](examples/common_commitment.py) |
| `energy.TreeProfit` | Expected profit on a scenario tree (maximize) | [Guide](docs/tree_profit.md) · [Run](examples/tree_profit.py) |

### Explicit optimization backends

The Python [shuttle dispatch solver](docs/shuttle.md), new in 0.4.0, handles
catalogue routes, passenger releases and reusable vehicles. It can use the
optional **cp** extra.

0.5.0 lets the shuttle solver start from a checked plan (`initial=`) and adds
recovery steps, so more near-saturated feasible instances get a plan; `None`
remains possible. With the **mip** extra, `scheduling_craft.shuttle_flow`
adds a vehicle-flow model with lower bounds and checked MIP starts. The
[hybrid](docs/shuttle-hybrid.md) in `scheduling_craft.shuttle_hybrid` is
experimental; `shuttle.solve` remains the recommended solver. Some highspy and
OR-Tools builds cannot both be loaded into one process: on such installations,
calling the flow modules makes CP-SAT unavailable to later `shuttle.solve`
calls in that process.

Install the **mip** extra for these research entry points. Network models use the functions in their guides. They have no entry in the native CLI. Robust appointments also offers a native witness validator.

| Model | Guide | Example |
|---|---|---|
| energy.GridInvestment | [Method](docs/grid_investment.md) | [Run](examples/grid_investment.py) |
| energy.ClusterInvestment | [Method](docs/cluster_investment.md) | [Run](examples/cluster_investment.py) |
| energy.GasPower | [Method](docs/gas_power.md) | [Run](examples/gas_power.py) |
| energy.ExpansionTree | [Method](docs/expansion_tree.md) | [Run](examples/expansion_tree.py) |

See the [tutorial](docs/tutorial.md) for user schedules, timing conventions and capability limits. The [offline policy experiment](docs/policy_search.md) is separate from production search.

## Install and solve

Prebuilt wheels on [PyPI](https://pypi.org/project/scheduling-craft/) cover CPython 3.10 and later on Linux (x86-64, aarch64), macOS (x86-64, arm64) and Windows (x64):

```sh
python -m pip install scheduling-craft
```

Pin the version (`scheduling-craft==0.5.0`) for reproducible runs; the API can still change before 1.0. To build from the repository root instead, use CPython 3.10 or newer, a C linker and recent stable Rust (tested with 1.90 and 1.97):

```sh
python -m pip install .
python examples/load_balance.py
```

```python
import scheduling_craft as sc

p = sc.parallel.LoadBalance([8, 7, 6, 5, 4], machines=2)
start = sc.construct(p, method="lpt")
assert start.solution is not None
result = sc.solve(p, initial=start.solution, method="subset_sum",
                  limits=sc.Limits(seconds=1, max_moves=20000, seed=41))
assert result.solution is not None
audit = sc.check(p, result.solution)
assert audit.feasible and audit.objective == 0
print(result.solution, result.stats)
```

The two final loads are 15 and 15. For a single budget, call `solve(p, limits=...)` directly. Use `improve(p, start.solution, limits=...)` to resume a checked incumbent. Each call starts its own clock. `validate(p)` checks model structure and raises on malformed input. A well-typed invalid witness gives a failed audit. Malformed fields, unsupported operations and invalid warm starts raise errors. Indices start at zero.

## Search limits and status

- `feasible` means the returned witness passed the full model checker. `no_incumbent` means the search has no witness. Neither status proves optimality or infeasibility. A finite neighborhood may finish before its time limit.
- `Limits` defaults to one second, one million model-specific work units, seed 41 and one worker. A work unit can mean a search node, a trial move, a batch of columns or a construction attempt. The work cap can end a search early with `stop_reason == "work_limit"`. Pass `Limits(seconds=5, max_moves=None)` to remove the work cap. This requires finite, nonnegative seconds. The search can still finish early with `stop_reason == "completed"`. That reason says that the search ended on its own. It never claims an optimum. The Python `solve`, `improve` and `construct` functions reserve 10% of a time-only allowance, capped at 30 ms, for the final audit and result handling. With a work cap, which is the default, nothing is reserved: if the time limit ends the search first, the call returns a few milliseconds after it. Use `max_moves=None` when the time limit must hold.
- The optional second worker runs an independent seed with the same work cap and shared time allowance. Python returns the better checked answer. Moves are summed. First feasibility is the earliest reported time, while seed, improvements and stop reason describe the selected worker. Deterministic methods can repeat work.
- Pass a `sc.Cancellation()` object as `cancel=` and call its `cancel()` from another thread. Rust releases the GIL during search. Stopping is cooperative. Large validation, sorting, serialization and external backend calls can run past the requested time. Use a separate process and a safety margin for a hard deadline.
- Counters use the native monotonic clock. Integer costs cross the common API as double precision, so keep exact comparisons below 2^53. A witness carries decisions only. An external application should always verify exported IDs, units and cost.

## Replaying a decision sequence

`result.stats.trace_hash` is a 64-bit diagnostic hash of the selected worker’s ordered events. It includes the seed, work counters and the IEEE-754 bits of the first and improved objectives. For reproducible traces, use fixed work with generous time and identical inputs, seeds and builds. Time-only runs can reach different events before the deadline, so their trace hashes have no reproducibility guarantee. `trace_count` counts all events and `trace_preview` retains the first 32 as four integers each. The fields are work counter, event kind and two payload values.

Kind 0 carries objective bits and the number of improvements. Load balancing adds LPT placements (1), rejected and accepted pairs (2 and 3), small enumeration assignments (4), and three-machine repair placements (5). Pairs record two machine indices. Placements record job and machine indices. Other solvers currently emit incumbent events only. Timings are excluded. Always compare the checked witness as well.

## Rust and the CLI

```rust
use scheduling_craft::{parallel::load_balance as lb, Budget};
fn main() -> Result<(), String> {
    let p = lb::Problem { processing_times: vec![8, 7, 6, 5, 4], machines: 2 };
    let s = lb::solve(&p, None, &mut Budget::new(1.0, 20_000, 41))?.unwrap();
    assert_eq!(lb::check(&p, &s)?, 0.0);
    Ok(())
}
```

```sh
cargo build --release --locked --bin schedule-cli
target/release/schedule-cli --models
echo '{"problem":{"processing_times":[8,7,6,5,4],"machines":2}}' | target/release/schedule-cli load_balance solve 1 41 20000
```

The CLI reads one JSON object with `problem` and optional `solution` on standard input. Actions are `validate`, `construct`, `solve`, `check` and `improve`. The last two require a solution. Use `none` in the final argument position for a time-only budget. Errors go to standard error and exit with code 2.

## Optional native scheduling searches

The Python build selects twelve searches explicitly in `pyproject.toml`. The
wheels contain them from 0.2.0 on; the 0.1.1 wheels have none. Inspect
`scheduling_craft.native_searches()` to see which searches were compiled.
0.3.0 adds recovery and repair steps to the lot-sizing, cyclic berth, quay
and crew searches, and lot sizing counts each simplex pivot as work
([lot sizing](docs/lot_sizing.md#interpreting-work-and-failed-starts)).
A search may skip inputs outside its supported range or return to the ordinary
solver when the budget runs out. The function reports compiled options only.
These searches need no external Python solvers.

Cargo keeps its original defaults. To compare the Python extension with a
matching CLI, run the following from the repository root.

```sh
cargo build --release --locked --bin schedule-cli --features "$(python scripts/wheel_features.py)"
maturin develop --release --locked
```

For a baseline Python build, set `features = []` in a separate checkout and
rebuild the wheel in a fresh environment. For an isolated trial, list only
the search under study. Match the CLI to the same list for each run.

These searches use the shared cooperative limits and return checked feasible witnesses. They expose no optimality certificate. Record the build features when comparing traces.

### Robust appointment scheduling · `appointment-search`

For convex patient costs encoded by assignment-gated affine lower bounds, optimize the order and times when the profiles are position independent. For position-dependent profiles, keep the incumbent or initial order and pool adjacent blocks of appointment times until their minimizers are nondecreasing. The specialized path requires redundant inactive rows, nonnegative recourse weights and no coupling across patients. Other models retain the existing constructor or warm start.

### Shift rostering · `shift-search`

Enumerate feasible complete rows when there are at most 24 nurses, 64 day-shift cells and 65,536 total candidate rows before filtering. Use staffing bounds, projected prices and memoization to coordinate row choices. A second search reassigns pairs of nurses over short windows and separated days, including on longer horizons. It checks complete rows before accepting an improvement. The search can also exchange short blocks without changing daily coverage or preference cost. It checks both affected rows before retrying window repair. Only a checked improvement replaces the incumbent.

### Personal rostering · `personal-search`

For penalized demand, combine daily shift and skill choices using lower bounds on remaining row penalties. The joint search is limited to 10 nurses, 16 days, 60,000 total shift rows and 30,000 combinations on any day. Larger rosters can still repair shortages or preferences through exchanges between nurses. A final full check protects the previous solution. Minimum and exact coverage use the existing search. When the first repair stalls, try seeded block rotations between two or three nurses and edits focused on unmet preferences. The walk may cross a plateau, but only a complete checked improvement replaces the incumbent. Excessive preference lists skip this stage.

### Crew recovery · `crew-recovery-search`

Build alternative completions and select one per duty. Duties may cover the same task. A task left uncovered incurs one cancellation penalty. For up to 18 tasks and 16 duties, the search can split duties into two groups and combine coverage masks. Each group is limited to two million combinations. A bounded branch-and-bound search handles larger combinations. Route generation, retained options and task storage have separate limits. Search can finish without enumerating every route.

### Lot sizing · `lot-sizing-search`

For small instances, enumerate setup sequences and solve for production quantities across machines and periods using a bounded two-phase simplex method. The model accounts for setup carryover, minimum lots and cumulative demand. Enumeration visits at most 4,096 nodes and runs only when at most a sixteenth of the remaining work cap (at least 65,536 moves) and of the remaining time would be spent on it; smaller work caps keep the default search unchanged. Larger models can still reoptimize selected fixed sequences within the tableau limits. A search move may include a bounded linear solve. For a single machine, two items, three or four periods and one setup per item per period, the search can finish after a full enumeration and at least 100,000 moves without an improved feasible solution. The check occurs every 384 trials. This is a heuristic stop. It provides no proof that the result is optimal. All quantities must pass the schedule checker.

### Baggage handling · `baggage-search`

Enumerate feasible flight assignments, discard dominated load profiles and branch on the flight with the fewest remaining options. The peak-cost bound handles nonmonotone penalties. Limits on flight count, profile storage and search domains protect the existing incumbent on wide instances.

### Crew rostering · `crew-roster-search`

Build legal monthly rosters per crew member and combine them under pairing demand limits. Remaining crew availability and achievable coverage bound the search. The master is limited to 64 crew, 64 positive-demand pairings and 131,072 roster choices. A prefix that fails a reserve rule can still be extended.

### Cyclic berth scheduling · `cyclic-berth-search`

Combine berth assignments with cyclic timing and crane-capacity checks. Yard assignment prices give a bound before the exact yard assignment is known. The search covers up to 16 vessels, 16 berths, 128 periods and 128 yard blocks within its work budget.

### Gantry scheduling · `gantry-search`

Branch on crane service events. Check the travel and separation of the two cranes, bound the unfinished work and memoize partial schedules. The specialized search handles end slots up to 64 and up to 16 jobs per side. Larger inputs retain the existing search.

### Quay call scheduling · `quay-calls-search`

Improve checked routes using continuous berth positions and starts. Reoptimize small groups of ships, then use a linear relaxation and branch on conflicting rectangles, sailing choices and handling durations. Geometry, tableau size and search depth are capped. A completed call provides no certificate of optimality.

### Surgery · `surgery-search`

Build room plans by packing each surgeon’s cases together and checking load and span limits. Use patient prices and memoization to combine plans across days. The extra search covers up to 24 patients, 24 rooms and 64 surgeons. Where a hospital has multiple rooms on one day, the added search considers at most one room per surgeon that day. The original search can still supply other feasible schedules.

### Vehicle and crew scheduling · `vehicle-crew-search`

For changeovers, search joint one- and two-piece duties and cover the selected pieces with vehicle paths. Fleet and crew bounds prune the search. Limits include 128 trips, 4,096 pieces and 65,536 duties. Without changeovers the original solver remains in use.

## Optional comparisons and development

Install `.[cp]` for the OR-Tools job shop comparison and the [flexible-shop CP-SAT control](docs/flexible_cp.md) (`scheduling_craft.flexible_cp`), or `.[mip]` for HiGHS duty selection and SciPy dispatch. The [single-machine tardiness beam](docs/compact_tardiness.md#experimental-single-machine-search) (`scheduling_craft.tardiness_beam`) is native and needs no extra. The LP-IP-craft comparison needs a separate build exposing its partition API. These controls are explicit calls. [Method notes and boundaries](docs/reference-mapping.md) describe what each control tests.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python -m pip install '.[test]'
SCHEDULE_CLI="$PWD/target/release/schedule-cli" python -m pytest -q
python benchmarks/paired.py --seed 41 --scale 1 --seconds 1
```

The synthetic benchmark prints one JSON record per model and method. Each method receives a fresh allowance. The constructor is the baseline. The complete policy includes its own construction. The two-machine tests use exhaustive enumeration and independent cost checks. No external dataset is required.

Changes are listed in the [changelog](CHANGELOG.md); [RELEASING.md](RELEASING.md) describes how a version reaches PyPI. MIT licensed. See [LICENSE](LICENSE).
