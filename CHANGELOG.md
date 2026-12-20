# Changelog

All notable changes to scheduling-craft are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versions are PEP 440
versions of the Python package; the Rust crate carries the matching SemVer
version (`0.1.0a4` = `0.1.0-alpha.4`).

## [Unreleased]

## [0.5.0] - 2026-12-20

Start plans and recovery steps for the Python shuttle solver, and an optional
time-indexed vehicle-flow model with lower bounds on the `mip` extra. Only
Python code changed; the native searches and their results are the same as in
0.4.0.

### Added

- `scheduling_craft.shuttle_flow`: an optional single-threaded HiGHS
  time-indexed vehicle-flow model with global lower bounds and checked MIP
  starts. It needs the `mip` extra; with LP-IP-Craft installed as well, the
  LP bound is certified by an outward-rounded dual bound. See
  [the guide](docs/shuttle.md).
- `shuttle.prepare` returns a validated `ShuttleCase` with routes, release
  queues and cost helpers for model builders.
- Experimental: `scheduling_craft.shuttle_hybrid` combines wave construction,
  a flow solve and LP rounding with the existing search. It did not beat the
  existing approach on cost in development tests and its construction missed
  5 of 41 near-saturated cases; `shuttle.solve` remains the recommended
  solver. See [its notes](docs/shuttle-hybrid.md).
- `shuttle.solve` accepts a checked start plan as the keyword argument
  `initial`. An invalid plan raises `ValueError`; a valid one is returned if
  search finds nothing better, also with a zero time limit or when the
  optional backend fails.

### Fixed

- `shuttle.solve` no longer stops after its construction portfolio when no
  plan passed the checker. With the `cp` extra it packs released riders into
  synchronized departures, on a grid from the first release and on a grid
  ending at the last departure, before the dispatch model, and then keeps
  retrying constructions while time remains. More near-saturated feasible
  instances return a checked plan for every seed; `None` remains possible
  and still does not prove infeasibility.
- The CP-SAT dispatch model stops building inside the reserve that its
  solution extraction uses, so releasing a large unfinished model no longer
  makes a call return about 0.1 s late.
- The optional lot-sizing warm-start example keeps its checked incumbent when
  the final native improvement raises or returns a rejected schedule.

### Known weaknesses

- Some highspy and OR-Tools builds cannot both be loaded into one process.
  With such builds, calling the flow modules makes CP-SAT unavailable to later
  `shuttle.solve` calls in that process; run them in a separate process.

## [0.4.0] - 2026-12-19

A Python solver for fixed-route shuttle dispatch, and stronger searches for
quay calls, cyclic berth and lot sizing. Five models also change in default
builds, and results at a fixed work budget can differ from 0.3.0, so this is a
minor release. Pin `scheduling-craft==0.3.0` to keep the earlier behaviour.

### Added

- `scheduling_craft.shuttle`: `solve` and `evaluate` for catalogue routes with
  passenger release queues and vehicle reuse. It builds a timetable, searches
  small instances exactly and can use CP-SAT through the optional `cp` extra.
  The limit is cooperative, and `None` means that no timetable was found, not
  that none exists. See [the guide](docs/shuttle.md).
- Offline budget sweeps and independent worker portfolio benchmarks.

### Changed

- Keep the main quay search separate from alternative cold starts, recover
  from failed insertions and refine bounded groups on larger schedules.
- Enforce cyclic berth phase limits during yard assignment and revisit
  an earlier berth centre when the coupled repair changes it.
- Reuse quantity results for identical lot-sizing setup paths within a
  solve. Compare several checked final paths in the recovery beam. The
  optional beam now has up to one quarter of remaining work and time.
- Add bounded restarts for two-machine load balancing and weighted
  completion when the exact subproblem does not fit. Explore small
  scenario assignments and trim excess common-commitment production.
- Default builds (no search features) also change: two-machine load balancing
  (11-128 jobs, exact subset sum too large) and two-machine weighted
  completion (16-64 jobs) run up to eight bounded restarts; scenario
  assignment adds a small-instance enumeration; common commitment adds a final
  dispatch trim; quay calls no longer stop after a failed construction but
  retry while the budget allows. Fixed-work schedules, move counts and traces
  can therefore differ from 0.3.0 with and without features. Public solver
  worker counts and objective conventions are unchanged.

### Fixed

- A search result that fails the final check no longer discards a supplied
  start: the checked start is returned. Without a start it stays an error.
- A candidate that fails its check inside the scenario-assignment enumeration
  or the lot-sizing recovery beam is skipped. It no longer ends the solve and
  discards the schedule found so far.

### Results

Review measurements on generated instances, one worker. They describe these
instances and this host only.

- **Against 0.3.0** on the 533 calls of the 0.3.0 review: no late, invalid or
  lost result. Time-only calls: 14 better, 355 equal, 6 worse. Lot sizing at
  100,000 moves: 3 better, 151 equal, none worse.
- **Quay calls.** The enlarged case with 22 ships that was 1.0% and 2.8% behind
  0.2.0 is now 16% ahead of both releases from one second on. At 10 seconds,
  six cases with 100, 200 and 300 ships were all better than 0.3.0, by 0.02%
  to 3.1%.
- **Shuttle.** In review, more than 3,000 solver calls and about 53,000
  altered schedules were compared with a separate evaluator and an exhaustive
  search: no invalid result and no wrong cost.

### Known weaknesses

- On quay calls the new restarts can cost quality at short limits: worse than
  0.3.0 at 0.2 s on some cases with 10 to 40 ships and at 1 s on cases with 16
  and 60 ships. The limit below which this happens grows with the instance.
- One enlarged cyclic berth case with 12 vessels stays 0.4% behind 0.2.0.
- Time-only calls follow speed-dependent paths, so two identical time-only
  calls can differ; fixed-move runs are reproducible only when the time limit
  is far from binding.
- The shuttle solver does not improve the boarding of its own trips, and
  without CP-SAT it has no improvement phase above twelve passengers.
- Limits of 60 and 300 seconds were measured by the patch author only.
- With a work cap, which is the default, the Python functions reserve no time
  for the final check. A call whose time limit ends the search returns a few
  milliseconds late (up to 4.7 ms in review, in 0.3.0 as well). Pass
  `max_moves=None` when the time limit must hold.

## [0.3.0] - 2026-12-18

Recovery and repair steps for the lot-sizing, cyclic berth, quay and crew
searches in the Python wheels. Lot sizing counts work differently (work
accounting version 2), so answers, move counts and traces at a fixed move cap
can differ from 0.2.0. Time-only limits (`max_moves=None`) are not affected by
the new accounting, but the new recovery and repair steps change time-only
results as well, mostly for the better (see Results). Pin
`scheduling-craft==0.2.0` to keep the earlier behaviour.

These feature-enabled searches can change fixed-work answers and traces.
A completed heuristic search does not establish optimality or infeasibility.

### Added

- Add a bounded setup and joint quantity repair when ordinary lot sizing
  construction has no witness. Preserve checked starts and the narrow
  stagnation rule. See the optional independent start example in
  `benchmarks/s3_controls/lot_warm_start.py`.
- With `lot-sizing-search`, retry compact cold lot-sizing instances once, at
  trial 384, with a bounded setup-prefix beam if ordinary recovery still has
  no checked solution and at least 65,536 moves remain. The beam handles up
  to two machines, six items and twelve periods.
  It keeps up to sixteen feasible prefixes, considers at most three setup
  changes per machine and period, and sends at most 256 ranked prefixes per
  period to the continuous quantity solver. It uses at most one eighth of
  remaining work and time. Beam failure leaves the ordinary search running.
- Reopen small cyclic berth groups around tight crane slots and shared
  yard blocks. Vary early quay order and sailing choices on cold starts.
- Reassign scarce crew coverage at stagnation while preserving the incumbent.

### Changed

- Charge each lot-sizing simplex pivot to the caller and its local budget
  with `lot-sizing-search`. Work accounting version 2 changes the meaning of
  a fixed move cap. Keep interrupted enumeration inconclusive and try
  neighbouring setup paths after a missed construction. The fallback start
  gets at least 2,048 moves while the caller has them.
  Under a fixed move cap, single lot-sizing results can be worse than with
  0.2.0, because pivots consume the enumeration and reoptimization shares.
  With the setup-prefix recovery above, on 72 generated cases, seeds 41-44,
  at 100,000 moves: 9 better, 4 worse, 100 schedules found where 0.2.0 found
  none, none lost; at 1,000,000 moves 3 cases are still worse.
  Time-only limits (`max_moves=None`) are not affected. An enumeration gain
  now replaces the working schedule only when there is none, so a warm start
  or a fallback schedule stays the working path.
- Skip infeasible setup paths when a production upper bound cannot cover a
  demand prefix. Small-instance enumeration retains its dispatch threshold and
  one-sixteenth limit on remaining time and work. These changes are active
  when `lot-sizing-search` is enabled. The 2,048-move recovery floor,
  per-pivot accounting and checked warm-start behavior remain in effect.
- The quay start portfolio and the cyclic berth joint repair run only when
  their work fits in a small share of the remaining moves and time, and are
  capped at that share. At small and short budgets both models then give
  the 0.2.0 results; the gains at larger budgets stay.

### Fixed

- Keep checked results in the optional lot-sizing example if the separate
  HiGHS worker fails. Bound its reply and expose `reference_diagnostic`.
- The optional lot-sizing reference worker rejects overflowing JSON decimals
  and shares a single two-second cleanup allowance between its process and
  reply thread, bounded by the caller's remaining time.

### Results

Review measurements against the published 0.2.0 wheel on generated instances,
one worker. They describe these instances and this host only.

- **Time-only calls**: 377 per version over all 42 models at 0.2, 1 and 5
  seconds. No call of either version returned late and every result passed
  its check. 0.3.0 was better on 25, equal on 332 and worse on 15. Three
  lot-sizing cases got a schedule only from 0.3.0, none only from 0.2.0.
- **Persistent losses**: one enlarged quay case with 22 ships is 1.0% and 2.8%
  worse for two seeds, because the 0.3.0 search ends on its own earlier, and
  one enlarged cyclic berth case with 12 vessels is 0.4% worse. More time
  changes neither. One lot-sizing case is worse at 0.2 and 1 second and equal
  at 10 seconds.
- **Lot sizing at 100,000 moves**: 156 calls, 4 better, 99 equal, 1 worse;
  50 schedules found only by 0.3.0, none only by 0.2.0.
- Limits of 60 and 300 seconds, more than one worker and warm starts were
  not measured.

## [0.2.0] - 2026-12-17

The Python wheels now contain the twelve native searches that 0.1.1 offered
only as Cargo features. Answers, move counts and traces at a fixed work budget
can differ from 0.1.1, and some models take longer for the same answer. Pin
`scheduling-craft==0.1.1` to keep the earlier behaviour.

### Added

- `scheduling_craft.native_searches()` reports the optional searches compiled
  into the extension.
- Independent multi-machine lot-sizing controls, exact coefficient scaling for
  the cyclic berth reference, boundary cases for every search and a check of
  the installed searches, all under `benchmarks/s3_controls`.

### Changed

- The Python build selects the twelve native searches through an explicit
  list in `pyproject.toml`. Cargo defaults stay unchanged: a Rust build
  without features behaves as 0.1.1.
- Lot sizing with `lot-sizing-search`: for one machine, two items, three or
  four periods and all setup limits one, the walk stops after the path
  enumeration completed and 100,000 moves brought no improvement. The stop
  reason is `completed`, which never claims an optimum. Larger instances keep
  the existing budget.
- Quay calls with `quay-calls-search`: joint adjustment of positions and
  times, reopening of delayed groups of ships, and tighter time and geometry
  bounds.

### Results

Development measurements on generated instances. They describe these
instances and hosts only.

- **Against the 0.1.1 wheel at one million moves**, 24 fresh cases for each
  of the twelve models: 148 better, 140 equal, none worse.
- **Lot-sizing exit**, 24 original and 24 fresh small cases: the same checked
  cost as without the exit, at a median time 9.8 and 10.1 times lower.
- **Deadlines in review**: 648 time-only calls over 36 generated models at
  0.05, 0.2 and 1 second with one and two workers. Every call returned before
  its deadline and passed its check. Against the 0.1.1 wheel 90 were better,
  552 equal and none worse.
- **Cost of the searches**: several models spend more time even when the
  cost ties. A large warm crew-roster case took about 31 seconds for a tie.
  To leave a search out, remove its feature from the list and build from
  source.

## [0.1.1] - 2026-12-16

### Added

- Crew rostering has an opt-in native search under `crew-roster-search`.
- Cyclic berth scheduling has an opt-in native search under `cyclic-berth-search`.
- Gantry scheduling has an opt-in native search under `gantry-search`.
- Quay call scheduling has an opt-in native search under `quay-calls-search`.
- Surgery has an opt-in native search under `surgery-search`.
- Vehicle and crew scheduling has an opt-in native search under `vehicle-crew-search`.
- In review, these six searches were never worse than the default build at
  the same move budget, and every returned schedule passed its check. They
  give no certificate of optimality.
- All twelve opt-in searches are off by default and are not in the published
  wheels. To use them, build the library, CLI and Python bindings from source
  with the matching Cargo features.
- Add joint baggage assignment under `baggage-search`.
- Add bounded setup enumeration and continuous production optimization under `lot-sizing-search`.
- Coordinate duty completions with the opt-in `crew-recovery-search` feature.
- Add coverage-preserving transfers to the shift roster window repair.
- Use seeded two- and three-nurse exchanges to repair penalized personal rosters.
- Personal rostering has an opt-in native search under the Cargo feature `personal-search`.
- Shift rostering has an opt-in native search under the Cargo feature `shift-search`.
- Robust appointment scheduling has an opt-in native search under the Cargo feature `appointment-search`.
- For a time-only search, pass `Limits(max_moves=None)` with finite,
  nonnegative seconds. The CLI accepts `none` in the work-cap argument.
  The default cap is one million work units. Time-only runs can visit
  different events before their deadlines, so trace hashes can vary.
- `benchmarks/s3_controls/campaign*.py`: matched external controls for 36 native
  models, each with a seeded generator, an OR-Tools, HiGHS or PyJobShop
  formulation and independent witness verification. The campaign report
  `benchmarks/s3_controls/increment7-results.md` records 24 pairs per model at 10
  and 60 seconds against the 0.1.0 wheel: the external control has the better
  mean at 60 seconds on 23 models, by more than 1% on 12. Library code and
  defaults are unchanged.

### Changed

- Faster native searches, from three rounds of paired performance
  experiments. Fixed-work answers are unchanged. An independent review
  compared objectives, solutions, move counts and trace hashes on 462
  instances, with default and all features, against the code before these
  changes and found them identical. Development measurements on generated
  inputs:
  - Round one: 72% less time on long peak-cost horizons, 68% on scenario
    assignment, 51% on ordinary flow shops and 38% on lot sizing.
  - Round two: 74% less time on no-idle flow shops, 26% on scaled surgery
    recourse, 13% on lot sizing and 9% on order windows.
  - Round three: over 36 public models, 1.4% less time with one worker
    and 38% less with two.
- Two workers (`Limits(workers=2)`) decode the request once and run both
  searches in one native call. The result is still the better checked
  answer of the two seeds, with the moves of both. Peak-cost solves and
  improvements keep two independent workers.
- Install the Python package and its extension together. The 0.1.1
  extension adds the native pair call. A development build without it
  falls back to two independent workers.
- Reserve up to 30 ms of the Python time-only search allowance for the final
  audit and result handling.
- Exclude `docs/images/` from the source distribution.
- Releases: macOS jobs no longer gate the PyPI upload during the FrontierOR
  competition. Linux and Windows wheels and the source distribution are
  published as soon as they pass; macOS wheels follow when their jobs succeed.

### Finite search

With a two-second time-only budget, the following native models reported
`completed` on their bundled examples. Larger instances may reach the
deadline before the search finishes.

- `air_traffic`, `baggage`, `batch`, `bus_timetable`, `calendar_project`,
  `common_commitment`, `compact_tardiness`, `crane_profile`, `crew_recovery`,
  `crew_roster`, `cyclic_berth`, `depot_routes`, `duty_partition`, `flexible`,
  `gantry`, `lag_packing`, `late_jobs`, `line_balance`, `load_balance`,
  `lock_quay`, `multimode_rcpsp`, `no_wait`, `order_windows`, `peak_cost`,
  `personal_roster`, `quay_calls`, `rail_timetable`, `robust_appointments`,
  `scenario_assignment`, `shift_roster`, `surgery`, `surgery_recourse`,
  `tree_profit`, `u_line`, `unit_commitment`, `vehicle_crew`,
  `weighted_completion`, `weighted_tardiness`.

The bundled examples for `flow_shop`, `job_shop`, `lot_sizing` and
`nurse_scheduling` reported `time_limit`.

## [0.1.0] - 2026-12-15

A stronger nonpreemptive flexible job-shop search and an opt-in exact-leaning
search for single-machine compact tardiness. All other models are unchanged.
This is the first release without a pre-release marker. It replaces 0.1.0a5,
which was tagged but never uploaded to PyPI.

### Changed
- **Flexible job shop without preemption.** `solve` now continues after
  construction with a search over machine orders: incremental completion
  times with cycle checks, moves across critical blocks, paired moves of two
  consecutive critical operations, operation tabu, and restarts that mix
  fresh priority decodes with the best orders. Every new incumbent is fully
  decoded and checked. The preemptive path is unchanged. The default one
  million work units can end a run after a few seconds; raise `max_moves`
  for longer time limits ([guide](docs/flexible.md#longer-time-limits)).
- Flexible decoding now also stops on cancellation, not only at the time
  limit.
- Release workflow: each macOS wheel is built and tested in one job. If
  GitHub cancels that job for want of a runner, the upload goes ahead
  without that wheel, and re-running the job adds it later. A failing macOS
  build or test still blocks the upload.

### Added
- `scheduling_craft.tardiness_beam.solve` (Rust:
  `parallel::compact_tardiness::solve_one_machine_beam`, `BeamBound`,
  `BeamStats`) for one machine with horizon equal to the total processing
  time. Backward subset search with dominance rules and a lower bound; a
  dense table up to 18 jobs, a widening beam for 19–128 jobs under a 64 MiB
  cap. `result.beam.optimal` reports a proof; `result.beam.time_guard` an
  early stop that kept the incumbent.
- `scheduling_craft.flexible_cp.solve` and `repair` (`cp` extra): a CP-SAT
  control for nonpreemptive flexible shops, run in a fresh interpreter within
  the caller's deadline. Returns a checked witness or `None`.
- Benchmarks: `flexible_qualification.py` and `flexible_report.py` (paired
  flexible-shop runs against PyJobShop and CP-SAT), `tardiness_beam.py`
  (against DIDPPy), `s3_controls/` (projects, rosters, line balancing and
  duties against external solvers), and the `flexible_region` and
  `tardiness_beam_benchmark` Rust examples.

### Results
Recorded when the changes were made; see the guides for conditions.
- Flexible shops, 3 s, 96 generated cases: 4.44% shorter makespan than the
  previous solver, 15.85% shorter than PyJobShop 0.0.9. At 9.5 s with 20
  million work units: level with PyJobShop overall (0.01% shorter), 1.17%
  longer on the 5-machine, 12-job family.
- Single-machine tardiness, 1 s: better than or equal to DIDPPy 0.11.1 CABS on
  all 60 generated and 75 OR-Library cases, matching every objective DIDPPy
  proved.

## [0.1.0a4] - 2026-12-14

First public release. Alpha: each model supports the assumptions stated in its
guide, and no result is claimed optimal unless a guide says so. The Python
package is published on PyPI; the Rust crate is not published on crates.io.

### Added

- 42 native models in eight families: parallel machines, shops, projects and
  production, rosters and crews, transit, scenarios and healthcare, terminals
  and air traffic, and energy. Each has a constructor, a bounded improvement
  search, an independent checker, a guide in `docs/` and an example in
  `examples/`.
- Python API: `construct`, `solve`, `improve`, `check`, `validate`,
  `capabilities`, `Limits`, `Cancellation`, an optional second worker with an
  independent seed, and trace hashes for work-limited replay.
- `schedule-cli` with the same actions over JSON on standard input.
- Optional controls: OR-Tools CP-SAT for the job shop (`[cp]`), HiGHS duty
  selection and SciPy dispatch (`[mip]`), and an LP-IP-craft partition control
  that needs a build exposing its partition API.
- Four research entry points that need the `[mip]` extra: grid investment,
  cluster investment, gas and power, and expansion on a scenario tree.
- abi3 wheels for CPython 3.10+ on Linux x86-64 and aarch64, macOS x86-64 and
  arm64, and Windows x64, plus the source distribution.

### Fixed before release

- `SurgeryRecourse`: a suite with an absurd room count (for example 10^18)
  passed validation and the solver then aborted the process while allocating
  the room list. Validation now rejects more than 1,000,000 rooms in total.
- `CrewRecovery`: Clippy's `needless_range_loop` on Rust 1.97 failed the
  `-D warnings` build. Behavior is unchanged.
- `examples/robust_appointments.py` no longer fails without NumPy and SciPy; it
  falls back to the native witness constructor.

### Changed

- `scheduling_craft.__version__` reports the PyPI version (`0.1.0a4`). The
  import check against the extension's Cargo version is unchanged.

[0.5.0]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.5.0
[0.4.0]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.4.0
[0.3.0]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.3.0
[0.2.0]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.2.0
[0.1.1]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.1.1
[0.1.0]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.1.0
[0.1.0a4]: https://github.com/dietmarwo/scheduling-craft/releases/tag/v0.1.0a4
