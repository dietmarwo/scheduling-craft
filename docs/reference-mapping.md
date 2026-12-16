# Algorithm and literature guide

Each linked tutorial contains the bibliographic references and an executable example. The algorithms here are independent implementations informed by those publications. The comparison column describes explicit test controls. No published performance result is assumed to carry over.

| Family | Implemented mechanisms | Comparison and scope |
|---|---|---|
| [Workload balance](load_balance.md) | LPT followed by bounded two-machine subset sum, pair moves, perturbation and small enumeration | Exhaustive assignment oracle. The pair operation does not implement the complete three-machine algorithm. |
| [Parallel tardiness](weighted_tardiness.md) | Horizon-aware packing, due date and apparent tardiness cost rules, bounded subset dynamic programming, sequence repair | Small permutation oracle. No time-indexed branch-and-price master. |
| [Job shop](job_shop.md) | Gap insertion, critical moves, cycle checks and randomized restarts | Optional interval-based CP-SAT search with one worker. Fixed job routes only. |
| [Multiple projects](multimode_rcpsp.md) | Nonrenewable mode repair, serial schedule generation, resource profiles and small branching | Independent tiny enumeration tests. Precedences are internal to each project. Projects share capacity. |
| [Duties](duty_partition.md) | Sparse exact cover and local repartitioning of released trips | HiGHS binary master or LP-IP-craft partition heuristic. Requires precomputed legal duties. |
| [Nursing](nurse_scheduling.md) | Skill matching, short rotation changes, block exchanges and incremental penalties | Full penalty recount and tiny enumeration. This is a fixed planning window with optional prior history. |
| [Thermal units](unit_commitment.md) | Feasible commitment priorities, constrained merit dispatch and neighboring-period redispatch | Optional sparse SciPy MILP or fixed-commitment LP. Single bus, no transmission or uncertainty. |

## Parallel machine and shop extensions

| Guide | Mechanism | Limit of the comparison |
|---|---|---|
| [Weighted completion](weighted_completion.md) | Ratio order, marginal placement and two-machine improvement | Uses effective processing durations. Independent permutation tests include fractional speeds. |
| [Late jobs](late_jobs.md) | Earliest due-date feasible subsets with bounded subset repair | Only on-time jobs belong in the witness. Omitted jobs incur their full weight. |
| [Compact tardiness](compact_tardiness.md) | Complementary-subset optimization in two movable blocks | No initial or internal gaps are permitted. The general tardiness variant permits idle time. |
| [Batch](batch.md) | Capacity-aware packing, splitting and merging | The longest job sets the duration and every member incurs the entire batch completion time. |
| [Flexible shop](flexible.md) | Choice of eligible machine with optional processing fragments | All fragments of one operation stay on its chosen machine. |
| [Flow shop](flow_shop.md) | Insertion and destruction/reinsertion with a common permutation | Designated machines may delay starting, then must run continuously. |
| [No wait](no_wait.md) | Pair separation and deadline-aware permutation search | Consecutive operations of a job touch. Idle time between jobs on a machine is allowed. |

## Additional families

| Models | Main search | Important limits |
|---|---|---|
| [Peak cost](peak_cost.md) and [calendar projects](calendar_project.md) | Signed-lag propagation and activity shifts | Peak resource costs differ from consumption over a designated period set. Only the sink may be deadline-bound when that option is selected. |
| [Packing](lag_packing.md), [line balance](line_balance.md), [assembly sequences](u_line.md) | Resource-aware assignment and sequence neighborhoods | The precedence and setup convention is model-specific. |
| [Order windows](order_windows.md) and [lot sizing](lot_sizing.md) | Contiguous window assignment and ordered machine-period production | Window intensities and inventory flows have different feasibility conditions. |
| [Crew recovery](crew_recovery.md) and [monthly crew rosters](crew_roster.md) | Completion paths and constrained assignment | Cancellations and uncovered minutes are priced explicitly. |
| [Personal rosters](personal_roster.md) and [shift rosters](shift_roster.md) | Rule-aware construction, matching and exchanges | Skill decisions, carry-in and coverage penalties depend on the model. |
| [Depot routes](depot_routes.md) and [vehicle crews](vehicle_crew.md) | Compatibility paths and coupled duties | Depot identity must survive each connection. |
| [Rail](rail_timetable.md) and [bus](bus_timetable.md) | Queue-aware grids and fleet-aware path selection | One model prices passenger waiting and the other headways plus vehicle cost. |

## External controls

Use `dataclasses.asdict(problem)` as the first argument. Always check a returned witness with `sc.check(problem, witness)`. A missing optional dependency raises an import error. External time limits are solver-specific. Include setup and validation when measuring application runtime.

| Call | Purpose |
|---|---|
| `shop_cp.solve(data, seconds)` | OR-Tools CP-SAT interval model for a job shop |
| `duty_mip.solve(data, seconds, initial=start)` | Sparse HiGHS binary master with an optional checked start |
| `duty_mip.solve_lp_ip(data, seconds, initial=start, policy=None)` | LP-IP-craft partition search, optionally with a compiled JSON heuristic |
| `dispatch.solve(data, seconds, initial=start)` | Fix the commitment and reoptimize dispatch. Omitting the start enables commitment decisions on smaller instances. |

Matched controls for 36 further models, with generators, external formulations and results at 10 and 60 seconds, are in [benchmarks/s3_controls](../benchmarks/s3_controls/increment7-results.md). A solver can find different witnesses on different machines when wall time binds. Compare objectives and verification results before timing. Seeded work-limited replay tests compare decisions in Python and the native executable.
