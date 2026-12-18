# Scheduling library transfer controls

These research-only controls compare the published scheduling-craft 0.1.0a4 wheel with external solvers on four generated model families. Each arm uses one pinned CPU and one solver worker. The timed arm includes Python-side conversion and construction within an already imported interpreter. The separate final schedule check follows the call. CP roster repair also charges its internal incumbent and candidate checks. The race reports observed elapsed times because several backends have cooperative limits.

| Family | Input seeds | Requested seconds | Arms |
|---|---|---:|---|
| Multi-mode projects | 31010–31021 | 0.40 | Native and PyJobShop with OR-Tools |
| Nurse roster | 31110–31121 | 0.40 | Native improve and one CP-SAT block repair from the same incumbent |
| Fixed-station line balance | 31210–31221 | 0.40 | Native and DIDPPy CABS |
| Fixed-pool duties | 31310–31321 | 0.40 and 1.00 | Native, HiGHS, native then warm-started HiGHS, SCIP, and CP-SAT |

The generators preserve each selected contract. Project schedules share renewable and nonrenewable capacity across projects. Nurse rosters include prior shifts, skills, hard minimum coverage, preferred coverage, a forbidden late-to-early succession and nonzero penalties for all supported components. Line balancing uses station windows and precedence. Duties use the original screen generator and identical listed columns for every arm, with one exact-cover constraint per trip. CP-SAT and SCIP are loaded in separate processes.

## Model mappings

- **Projects.** The project release is the modeled job release. Each native job is a mandatory task, each native local mode maps to one task mode, and every successor creates a finish-to-start constraint. All jobs have a path to their dummy sink so the project completion is the sink's start. Total flow differs from the native delay by a constant equal to the sum of the release-adjusted critical paths minus the releases. Give flow weight `horizon + 1` and makespan weight one to keep the native ordering. A zero-duration mode uses its nonrenewable material and no renewable profile. The horizon is the maximum release plus the sum of all maximum mode durations. The benchmark bounds the encoding to the backend's safe integer range, records the solver's objective and the returned schedule's objective, and uses the independently checked schedule for comparisons.
- **Nurse roster.** Start from one separately timed native construction, capped at 0.10 seconds. Both arms receive that solution. The block arm selects four nurses with the largest individual row penalties and can change their assignments over three predetermined days. Enumerated full-row patterns enforce skills and forbidden succession across history and both window boundaries. A CP-SAT set of choices enforces each day's minimum coverage. The objective includes preference, coverage, sequence, full-horizon total work and weekend penalties. A stronger checked assignment replaces the incumbent. The native arm can improve the complete roster with its native neighborhoods. The CP-SAT status qualifies only the selected block.
- **Line balance.** DIDPPy state tracks the unassigned tasks, current station and current load. Adding a task requires its predecessors to have been assigned and respects its window and the station capacity. Closing a station contributes its idle time to a max objective, including empty stations. A terminal state has all tasks assigned and all stations closed. A fixed three-station case with cycle time six and tasks 4, 2, 2, 2 can use two stations, giving six units of idle time on the unused one. Redistributing the same tasks across three stations reduces maximum idle to four. Station minimization would order these solutions differently.
- **Duties.** The handoff spends up to a quarter of the arm allowance on native search. It checks the incumbent, builds the full-pool data and passes the checked cover to HiGHS with the remaining allowance. The control's existing selection logic retains the cheaper feasible result when a warm start is provided. CP-SAT represents the generated integer costs exactly. The HiGHS incumbent and checker also support fractional costs, which a separate test exercises.

## Results

All 192 final witnesses passed the native checker across 48 distinct inputs. Win, tie and loss counts below compare each arm with native at its requested allowance. Project ranks include the makespan tie-break. Mean changes use relative reduction in the primary objective.

| Arm | Seconds | Wins / ties / losses | Mean reduction |
|---|---:|---:|---:|
| Project PyJobShop | 0.40 | 1 / 1 / 10 | −16.57% |
| Roster CP-SAT block | 0.40 | 0 / 0 / 12 | −87.24% |
| Line DIDPPy | 0.40 | 0 / 12 / 0 | 0.00% |
| Duty HiGHS | 0.40 | 0 / 4 / 8 | −18.38% |
| Duty SCIP | 0.40 | 0 / 1 / 11 | −15.55% |
| Duty CP-SAT | 0.40 | 0 / 3 / 9 | −5.81% |
| Duty native-to-HiGHS | 0.40 | 0 / 8 / 4 | −0.34% |
| Duty HiGHS | 1.00 | 1 / 3 / 8 | −18.67% |
| Duty SCIP | 1.00 | 0 / 2 / 10 | −13.77% |
| Duty CP-SAT | 1.00 | 0 / 3 / 9 | −3.76% |
| Duty native-to-HiGHS | 1.00 | 0 / 10 / 2 | −0.27% |

The project mapping passed the exact fixtures and the timed screen favored native. The first timing attempt on seed 31013 reported a CP-SAT scalar of 144910 while both the returned PyJobShop schedule and the direct recomputation gave 144906. The refreshed campaign constructed the backend before computing its solve allowance and all 12 reported scalars agreed. The source of the earlier difference remains open.

The roster block proved all 12 local optima and improved 11 starts. The native full-horizon search improved all 12 starts and scored lower on every case. DIDPPy proved all 12 line objectives and matched native in all 12 cases. Its mean warm elapsed time was 0.012 seconds versus 0.014 seconds for native on these 12–16 task inputs.

The mean HiGHS allowance after the native duty handoff was 0.322 and 0.812 seconds. The master improved zero of its 24 starting covers. HiGHS alone won one of the one-second comparisons and lost eight at each allowance. Across all final runs the largest measured process peak was 207468 KiB in the one-second duty group. The largest individual overrun was 0.133 seconds for SCIP.

The seven focused tests passed across the two environments. This screen supports keeping the native defaults for the four contracts. DIDPPy provides an additional small-instance exact control for fixed-station line balancing.

## Scope

The project controls use the same resource models and exact release-adjusted scoring. ALNS and discrete-optimization were left at the plan's review stage. Their resource-aware removal, insertion and justification ideas would need implementation and the same checked multi-project scoring for a timed comparison. JobShopLib's critical-path moves stay an algorithm reference here. Weighted tardiness and flexible routing each need a benchmark for their own objective and feasibility rules.

The duty generator supplies all candidate columns. cspy pricing would address a different model where a solver has to generate legal duties. It would require rules for legal trips, connections and resource limits before a comparison could be defined. The CP-SAT nurse repair tests the neighborhood idea locally. It leaves Timefold and JVM overhead unmeasured. All timed results concern warm processes on generated data.

## Replay

Run from the scheduling-craft source root with the original scheduling screen's `probe.py` available. Prepare separate Python 3.12 environments with its `requirements-cp.txt` and `requirements-dp-mip.txt`. The second environment carries the HiGHS, SCIP and DIDPPy modules. The evaluated versions were PyJobShop 0.0.9, OR-Tools 9.15.6755, DIDPPy 0.11.1, HiGHS 1.15.1 and PySCIPOpt 6.3.0.

```sh
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 MKL_NUM_THREADS=1
taskset -c 8 "$cp_python" -B -m unittest benchmarks.s3_controls.test_controls -v
taskset -c 8 "$dp_mip_python" -B -m unittest benchmarks.s3_controls.test_controls -v
taskset -c 8 "$cp_python" -B -m benchmarks.s3_controls.run project \
    --first 31010 --count 12 --seconds .40 --output "$results/project-.40.jsonl"
taskset -c 8 "$dp_mip_python" -B -m benchmarks.s3_controls.run duty \
    --first 31310 --count 12 --seconds .40 --screen "$screen" --output "$results/duty-.40.jsonl"
taskset -c 8 "$cp_python" -B -m benchmarks.s3_controls.run duty_cp \
    --first 31310 --count 12 --seconds .40 --screen "$screen" --output "$results/duty_cp-.40.jsonl"
"$cp_python" -B -m benchmarks.s3_controls.summarize "$results"
```

Run the other groups and budgets from the table with the matching backend environment. Use `roster` with the CP environment and `line` with the DP/MIP environment. The summary expects complete paired data within each included family and budget. The fixtures cover exact tiny project and line cases, exhaustive nurse block repair, a zero-duration material-consuming activity and fractional duty costs.

## Scheduling campaign at 10 and 60 seconds

The increment 7 campaign adds 36 controls for the native models without an
earlier external comparison in the plan. The earlier four controls remain
available under `run.py`. JobShop and Flexible already have CP-SAT controls
in the package. Four additional energy models use Python solver backends and
have no separate native arm.

Each control specifies a fresh seeded generator, an external formulation,
and independent Python witness verification. The runner times already imported
single-worker solvers on one pinned CPU, randomizes arm order per seed, includes
model setup and witness extraction, and checks each final witness after timing.
Use the 0.1.0 wheel for direct replay. The campaign used seeds 78000–78023
and the release wheel's default limit of 1,000,000 moves in addition to each
requested deadline. Actual solve times and stop reasons are in the receipts.

Run each batch in its own process. CP-SAT and the separately packaged HiGHS
can load incompatible shared libraries when imported into the same interpreter.
The PyJobShop controls extend the published 0.0.9 CP-SAT model with additional
resource or packing constraints and use OR-Tools' incumbent callback.

```sh
export OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 MKL_NUM_THREADS=1

taskset -c 4 "$python" -B -m benchmarks.s3_controls.campaign run \
    --models vehicle_crew crew_recovery baggage crane_profile \
    --output "$results/fast-cp.jsonl"
taskset -c 4 "$python" -B -m benchmarks.s3_controls.campaign run \
    --models unit_commitment common_commitment tree_profit \
    --output "$results/energy.jsonl"
taskset -c 4 "$pyjobshop_python" -B -m benchmarks.s3_controls.campaign run \
    --models calendar_project peak_cost --output "$results/project.jsonl"

"$python" -B -m benchmarks.s3_controls.campaign verify "$results"/*.jsonl
"$python" -B -m benchmarks.s3_controls.campaign summarize "$results"/*.jsonl
```

The output appends and resumes by model, budget, seed and arm. Use one writer
per file and one backend, interpreter build, scheduling build, and campaign
revision per output file. Replay on the original CPU. Before writing, the
runner checks the existing file's build, interpreter, and external solver
contract, even when the requested seeds do not overlap. It also checks each
reused row's input digest and work limit.

Keep existing receipts with their original source and environment. Start a
new output file when upgrading the receipt contract, and use the original
runner to replay or verify historical receipts. Older external receipts which
lack the current interpreter or package identity are run again in the new
campaign. Do not edit historical receipts to backfill a current digest or
mix their timings into a new paired campaign.

`process_peak_rss_kib` is the Python process's cumulative high-water mark
when sampled after an arm. Earlier arms and setup can contribute to any later
sample. Compare whole-process peaks, or use separate solver processes if
isolated per-arm peaks are needed. The full model and budget matrix and
follow-up criteria are in [increment7-results.md](increment7-results.md).

## Native search and reference checks

The optional lot-sizing reference worker and its output reader share a
synchronous cleanup allowance. If teardown exceeds that allowance after the
kill is sent, `cleanup_error` leaves the existing checked result in place,
skips additional solving, and schedules a deferred reap when possible.
`cleanup_deferred` records that the background wait started. It does not
certify process exit before the request returned.

Run these commands in the repository root with the selected wheel installed.
The reference tests need the corresponding scheduling extras. Run the HiGHS
and OR-Tools tests in separate processes.

```sh
python -m unittest benchmarks.s3_controls.test_wheel_searches
python -m unittest benchmarks.s3_controls.test_lot_reference
python -m unittest benchmarks.s3_controls.test_cyclic_berth_control
python -m benchmarks.s3_controls.feature_boundaries --build selected > selected.jsonl
```

Compare the last command across separate environments by model, input hash,
action and work cap. Keep constructor output, missing witnesses and infeasible
inputs separate from objective comparisons. The native checker and another
objective calculation validate each solution.

Use `lot_reference.tiny_oracle` to enumerate setup paths and solve a joint
production LP for small cases. `lot_reference.solve_reference` builds a
continuous-quantity MILP with shared production and inventory constraints.
The input is a dictionary. `lot_cases.generate_cases()` supplies examples
with feasible starting schedules. Record time limits and open bounds, even
when a start was supplied.

For cyclic berth inputs outside the synthetic generator's coefficient range,
call `cyclic_berth_control.checked_reference` to select exact integer scaling
or a continuous-cost HiGHS reference. The ordinary CP-SAT campaign refuses
unsafe integer scaling. The quay CP-SAT control uses a bounded grid. Its
optimality results apply only to that grid.
