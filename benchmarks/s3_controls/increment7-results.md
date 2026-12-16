# Increment 7 scheduling controls

All **36 native models** completed the planned 24-case comparisons at 10 and
60 seconds. The campaign produced **1,728 matched pairs** and **3,456 arm
records**. The release checker and the independent Python recomputation agreed
on all **3,442 returned witnesses**. Two generated CalendarProject cases
were proved infeasible by the external solver at both budgets. PersonalRoster
CP-SAT timed out before finding a witness on six 10-second cases and returned
a witness on every 60-second case.

## Method

- The native arm used scheduling-craft 0.1.0, seed 41, one worker and the
  release work limit of 1,000,000 moves. Each case generator used seeds
  78000–78023. Inputs came from the scheduling-craft guides and runnable
  examples. Generated data contains no task or holdout material.
- Both arms for a case ran on the same pinned CPU and received the same time
  allowance. Arm order was randomized deterministically. Timing includes
  model setup and witness extraction in a warm process. The witness checks
  ran outside timing. Cooperative stop times can exceed the target. The
  largest measured overrun was 0.148 seconds.
- The external arms used OR-Tools 9.15.6755, HiGHS 1.15.1 or PyJobShop 0.0.9
  with OR-Tools 9.15.6755. Separate interpreter processes isolate backend
  shared libraries. The PyJobShop models preserve its temporal variables and
  add the appropriate cumulative provision, period-set consumption or bin
  constraints in its CP-SAT backend. The HiGHS LotSizing control enumerates
  discrete setup paths and solves continuous quantities on each path.
- Comparisons rank natively feasible witnesses using the independently
  recomputed model objective. The mean signed gap averages the native
  objective minus the external objective, divided by the larger of the
  absolute external objective and 1. The sign is reversed for TreeProfit
  because it maximizes profit. Native losses have positive gaps. Pairs with
  a missing witness are excluded from gap means. A sole feasible witness
  wins the pair, and dual infeasibility is counted separately. Fractional
  ratios near zero, including cases with zero external penalty, can produce
  large percentages under this denominator.
- RailTimetable CP-SAT uses a quarter-minute grid. QuayCalls CP-SAT uses
  half-unit berth positions, eighth-unit time, and a 60-unit horizon. Both
  native models allow continuous values. Each grid optimum certifies its
  grid domain. All external witnesses also pass the original model checker.
- Cases are intentionally small enough to run as matched controls. The
  results describe these generated contracts. Larger instances, optional
  rules outside the generator and multiworker search need separate evidence.

## Matched objectives

All cells have 24 pairs. Win/tie/loss counts are from the native arm's
perspective. Missing counts give native/external counts, including pairs
where both had no witness.

| Model | External arm | 10 s win/tie/loss | 10 s mean gap | 10 s missing | 60 s win/tie/loss | 60 s mean gap | 60 s missing |
|---|---|---:|---:|---:|---:|---:|---:|
| air_traffic | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| baggage | CP-SAT | 0/22/2 | +8.33% | 0/0 | 0/22/2 | +8.33% | 0/0 |
| batch | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| bus_timetable | CP-SAT | 2/18/4 | +0.08% | 0/0 | 0/20/4 | +0.24% | 0/0 |
| calendar_project | PyJobShop + CP-SAT | 0/22/0 | +0.00% | 2/2 | 0/22/0 | +0.00% | 2/2 |
| common_commitment | HiGHS | 0/17/7 | +0.48% | 0/0 | 0/17/7 | +0.48% | 0/0 |
| compact_tardiness | CP-SAT | 0/22/2 | +0.15% | 0/0 | 0/22/2 | +0.15% | 0/0 |
| crane_profile | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| crew_recovery | CP-SAT | 0/9/15 | +14.27% | 0/0 | 0/9/15 | +14.27% | 0/0 |
| crew_roster | CP-SAT | 0/23/1 | +1.52% | 0/0 | 0/23/1 | +1.52% | 0/0 |
| cyclic_berth | CP-SAT | 0/11/13 | +2.64% | 0/0 | 0/11/13 | +2.64% | 0/0 |
| depot_routes | CP-SAT | 0/21/3 | +0.66% | 0/0 | 0/21/3 | +0.66% | 0/0 |
| flow_shop | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| gantry | CP-SAT | 0/10/14 | +4.64% | 0/0 | 0/10/14 | +4.64% | 0/0 |
| lag_packing | PyJobShop + CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| late_jobs | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| load_balance | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| lock_quay | CP-SAT | 0/23/1 | +0.16% | 0/0 | 0/23/1 | +0.16% | 0/0 |
| lot_sizing | HiGHS | 0/19/5 | +10.01% | 0/0 | 0/19/5 | +10.01% | 0/0 |
| no_wait | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| order_windows | HiGHS | 0/23/1 | +0.07% | 0/0 | 0/23/1 | +0.07% | 0/0 |
| peak_cost | PyJobShop + CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| personal_roster | CP-SAT | 7/10/7 | +121.27% | 0/6 | 0/10/14 | +354.14% | 0/0 |
| quay_calls | CP-SAT | 0/10/14 | +2.09% | 0/0 | 0/10/14 | +2.09% | 0/0 |
| rail_timetable | CP-SAT | 23/1/0 | -0.45% | 0/0 | 23/1/0 | -0.45% | 0/0 |
| robust_appointments | HiGHS | 0/0/24 | +248.99% | 0/0 | 0/0/24 | +248.99% | 0/0 |
| scenario_assignment | CP-SAT | 0/21/3 | +0.85% | 0/0 | 0/21/3 | +0.85% | 0/0 |
| shift_roster | CP-SAT | 0/4/20 | +116.14% | 0/0 | 0/4/20 | +116.14% | 0/0 |
| surgery | CP-SAT | 0/17/7 | +1.23% | 0/0 | 0/17/7 | +1.23% | 0/0 |
| surgery_recourse | CP-SAT | 0/22/2 | +0.24% | 0/0 | 0/22/2 | +0.24% | 0/0 |
| tree_profit | HiGHS | 0/17/7 | +0.01% | 0/0 | 0/17/7 | +0.01% | 0/0 |
| u_line | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| unit_commitment | HiGHS | 0/9/15 | +0.32% | 0/0 | 0/9/15 | +0.32% | 0/0 |
| vehicle_crew | CP-SAT | 0/18/6 | +6.25% | 0/0 | 0/18/6 | +6.25% | 0/0 |
| weighted_completion | CP-SAT | 0/24/0 | +0.00% | 0/0 | 0/24/0 | +0.00% | 0/0 |
| weighted_tardiness | CP-SAT | 0/22/2 | +0.15% | 0/0 | 0/22/2 | +0.15% | 0/0 |

## Stops and the last incumbent

The last-incumbent values are mean observed seconds followed by the number
of observations. For native results, the release records the first feasible
time and count of strict improvements. A first timestamp with zero recorded
improvements also supplies the native last-incumbent timestamp. Otherwise
the native elapsed time bounds the last incumbent from above. External
CP-SAT and HiGHS callbacks record strict incumbent improvements. LotSizing
records when a solved setup-path LP improves the best checked result.
“Early native” counts cases whose measured last-incumbent time or elapsed-time
upper bound falls within the first tenth of the budget. Missing witnesses
supply no last-incumbent evidence.

| Model | Budget (s) | Native stops | External stops | Native last (s, count) | External last (s, count) | Early native |
|---|---:|---|---|---:|---:|---:|
| air_traffic | 10 | completed 24 | proved 24 | 0.000142 (24) | 0.229168 (24) | 24/24 |
| air_traffic | 60 | completed 24 | proved 24 | 0.000091 (24) | 0.265039 (24) | 24/24 |
| baggage | 10 | completed 24 | proved 24 | 0.000090 (9) | 0.196254 (24) | 24/24 |
| baggage | 60 | completed 24 | proved 24 | 0.000197 (9) | 0.230339 (24) | 24/24 |
| batch | 10 | completed 24 | proved 24 | 0.000051 (3) | 0.114620 (24) | 24/24 |
| batch | 60 | completed 24 | proved 24 | 0.000043 (3) | 0.077348 (24) | 24/24 |
| bus_timetable | 10 | completed 24 | proved 15, time 9 | — (0) | 2.406255 (24) | 24/24 |
| bus_timetable | 60 | completed 24 | proved 24 | — (0) | 2.385008 (24) | 24/24 |
| calendar_project | 10 | completed 24 | infeasible 2, proved 22 | 0.000254 (13) | 0.018560 (22) | 22/24 |
| calendar_project | 60 | completed 24 | infeasible 2, proved 22 | 0.000140 (13) | 0.021184 (22) | 22/24 |
| common_commitment | 10 | completed 24 | proved 24 | — (0) | 0.038990 (24) | 24/24 |
| common_commitment | 60 | completed 24 | proved 24 | — (0) | 0.037449 (24) | 24/24 |
| compact_tardiness | 10 | completed 20, work_limit 4 | proved 23, time 1 | 0.000031 (4) | 0.306528 (24) | 24/24 |
| compact_tardiness | 60 | completed 20, work_limit 4 | proved 24 | 0.000067 (4) | 0.248801 (24) | 24/24 |
| crane_profile | 10 | completed 24 | proved 24 | 0.000068 (13) | 0.141211 (24) | 24/24 |
| crane_profile | 60 | completed 24 | proved 24 | 0.000297 (13) | 0.069047 (24) | 24/24 |
| crew_recovery | 10 | completed 24 | proved 24 | — (0) | 0.076574 (24) | 24/24 |
| crew_recovery | 60 | completed 24 | proved 24 | — (0) | 0.056616 (24) | 24/24 |
| crew_roster | 10 | completed 24 | proved 24 | — (0) | 0.052154 (24) | 24/24 |
| crew_roster | 60 | completed 24 | proved 24 | — (0) | 0.058203 (24) | 24/24 |
| cyclic_berth | 10 | completed 24 | proved 24 | — (0) | 0.052030 (24) | 24/24 |
| cyclic_berth | 60 | completed 24 | proved 24 | — (0) | 0.050639 (24) | 24/24 |
| depot_routes | 10 | completed 24 | proved 24 | 0.000117 (2) | 0.195981 (24) | 24/24 |
| depot_routes | 60 | completed 24 | proved 24 | 0.000104 (2) | 0.247512 (24) | 24/24 |
| flow_shop | 10 | completed 2, work_limit 22 | proved 23, time 1 | — (0) | 0.107175 (24) | 24/24 |
| flow_shop | 60 | completed 2, work_limit 22 | proved 24 | — (0) | 0.104580 (24) | 24/24 |
| gantry | 10 | completed 24 | proved 24 | — (0) | 2.224943 (24) | 24/24 |
| gantry | 60 | completed 24 | proved 24 | — (0) | 1.968247 (24) | 24/24 |
| lag_packing | 10 | completed 24 | proved 24 | 0.000084 (8) | 0.048438 (24) | 24/24 |
| lag_packing | 60 | completed 24 | proved 24 | 0.000071 (8) | 0.055919 (24) | 24/24 |
| late_jobs | 10 | completed 24 | proved 24 | 0.000038 (13) | 0.021021 (24) | 24/24 |
| late_jobs | 60 | completed 24 | proved 24 | 0.000045 (13) | 0.021329 (24) | 24/24 |
| load_balance | 10 | completed 24 | proved 24 | 0.000084 (3) | 0.040879 (24) | 24/24 |
| load_balance | 60 | completed 24 | proved 24 | 0.000028 (3) | 0.038401 (24) | 24/24 |
| lock_quay | 10 | completed 24 | proved 24 | 0.000368 (14) | 0.631682 (24) | 24/24 |
| lock_quay | 60 | completed 24 | proved 24 | 0.000077 (14) | 0.645134 (24) | 24/24 |
| lot_sizing | 10 | work_limit 24 | proved 24 | 0.000151 (2) | 0.038727 (24) | 20/24 |
| lot_sizing | 60 | work_limit 24 | proved 24 | 0.000056 (2) | 0.029847 (24) | 24/24 |
| no_wait | 10 | completed 24 | proved 24 | 0.000082 (3) | 0.008548 (24) | 24/24 |
| no_wait | 60 | completed 24 | proved 24 | 0.000108 (3) | 0.007826 (24) | 24/24 |
| order_windows | 10 | work_limit 24 | proved 24 | 0.000042 (4) | 0.213596 (24) | 4/24 |
| order_windows | 60 | work_limit 24 | proved 24 | 0.000044 (4) | 0.256053 (24) | 24/24 |
| peak_cost | 10 | completed 19, work_limit 5 | proved 24 | — (0) | 0.014688 (24) | 19/24 |
| peak_cost | 60 | completed 19, work_limit 5 | proved 24 | — (0) | 0.014705 (24) | 24/24 |
| personal_roster | 10 | completed 24 | proved 17, time 7 | 0.001001 (18) | 4.557357 (18) | 24/24 |
| personal_roster | 60 | completed 24 | proved 24 | 0.000372 (18) | 6.604218 (24) | 24/24 |
| quay_calls | 10 | completed 24 | proved 24 | 0.000093 (11) | 0.055544 (24) | 24/24 |
| quay_calls | 60 | completed 24 | proved 24 | 0.000097 (11) | 0.060021 (24) | 24/24 |
| rail_timetable | 10 | completed 24 | proved 24 | — (0) | 1.496150 (24) | 24/24 |
| rail_timetable | 60 | completed 24 | proved 24 | — (0) | 1.041560 (24) | 24/24 |
| robust_appointments | 10 | completed 24 | proved 24 | 0.000266 (24) | 0.573499 (24) | 24/24 |
| robust_appointments | 60 | completed 24 | proved 24 | 0.000655 (24) | 0.489672 (24) | 24/24 |
| scenario_assignment | 10 | completed 24 | proved 24 | 0.000040 (5) | 0.019660 (24) | 24/24 |
| scenario_assignment | 60 | completed 24 | proved 24 | 0.000042 (5) | 0.029939 (24) | 24/24 |
| shift_roster | 10 | completed 24 | proved 24 | 0.000376 (4) | 0.193754 (24) | 24/24 |
| shift_roster | 60 | completed 24 | proved 24 | 0.000304 (4) | 0.223673 (24) | 24/24 |
| surgery | 10 | completed 24 | proved 24 | 0.000063 (1) | 0.447094 (24) | 24/24 |
| surgery | 60 | completed 24 | proved 24 | 0.000061 (1) | 0.433371 (24) | 24/24 |
| surgery_recourse | 10 | completed 24 | proved 24 | — (0) | 0.103105 (24) | 24/24 |
| surgery_recourse | 60 | completed 24 | proved 24 | — (0) | 0.175059 (24) | 24/24 |
| tree_profit | 10 | completed 24 | proved 24 | — (0) | 0.055810 (24) | 24/24 |
| tree_profit | 60 | completed 24 | proved 24 | — (0) | 0.058364 (24) | 24/24 |
| u_line | 10 | completed 24 | proved 24 | 0.000042 (1) | 0.775304 (24) | 24/24 |
| u_line | 60 | completed 24 | proved 24 | 0.000042 (1) | 0.751858 (24) | 24/24 |
| unit_commitment | 10 | completed 24 | proved 24 | — (0) | 0.053112 (24) | 24/24 |
| unit_commitment | 60 | completed 24 | proved 24 | — (0) | 0.059107 (24) | 24/24 |
| vehicle_crew | 10 | completed 24 | proved 24 | — (0) | 0.484959 (24) | 24/24 |
| vehicle_crew | 60 | completed 24 | proved 24 | — (0) | 0.447939 (24) | 24/24 |
| weighted_completion | 10 | completed 24 | proved 24 | 0.000072 (6) | 0.330556 (24) | 24/24 |
| weighted_completion | 60 | completed 24 | proved 24 | 0.000050 (6) | 0.364904 (24) | 24/24 |
| weighted_tardiness | 10 | completed 24 | proved 23, time 1 | 0.000031 (4) | 0.278813 (24) | 24/24 |
| weighted_tardiness | 60 | completed 24 | proved 24 | 0.000030 (4) | 0.380927 (24) | 24/24 |

## Proposed follow-ups

The improvement threshold is an average native loss above 1% or any native
case without a schedule. Twelve models cleared the objective threshold at
60 seconds. The intended ticket scopes follow.

| Model | 60 s gap | Proposed change |
|---|---:|---|
| baggage | +8.33% | Optimize the coupled carousel choices around peaks before restarting the incumbent. |
| crew_recovery | +14.27% | Add coordinated multi-duty reassignment to escape single-duty pricing plateaus. |
| crew_roster | +1.52% | Add bounded coordinated crew exchanges covering missed high-minute pairings. |
| cyclic_berth | +2.64% | Optimize the berth and exclusive yard decisions jointly in the repair neighborhood. |
| gantry | +4.64% | Expand joint crane retiming and landside order search around checked schedules. |
| lot_sizing | +10.01% | Reoptimize quantities across periods for selected setup paths, including carryover. |
| personal_roster | +354.14% | Build a coordinated full-roster repair over checked individual shift and skill patterns. |
| quay_calls | +2.09% | Coordinate multiple port calls and sailing alternatives while retaining continuous coordinates. |
| robust_appointments | +248.99% | Reoptimize appointment times and the supplied continuous witness after assignment changes. |
| shift_roster | +116.14% | Add coordinated swaps of several complete contract-feasible staffing rows. |
| surgery | +1.23% | Reassign cases across rooms and surgeons, charging deployment and overtime together. |
| vehicle_crew | +6.25% | Coordinate depot, vehicle block, and duty changes in the same neighborhood. |

CalendarProject also triggered the no-schedule criterion on seeds 78000 and
78017 at both budgets. The external solver proved those instances infeasible.
A diagnostic ticket would distinguish proven infeasibility from an exhausted
native search. There were no observed native misses on feasible cases.

The first-tenth timing criterion was met for every returned native witness
at 60 seconds, sometimes through elapsed-time bounds. Diversification
tickets have actionable objective evidence on the 23 models with a strict
external win. Twelve of those also qualify for the improvements above.
For the other 13 models, use a larger generated size band before investing
in diversification. Eleven tied the external arm on all 24 cases. CalendarProject tied on its
22 feasible cases. The rail grid gives a narrower comparison. The tickets
are local proposals.

At 60 seconds the following external arms beat at least one native solution.
The guides can offer them as a second process for compatible instances.

| Backend | Models |
|---|---|
| CP-SAT | baggage, bus_timetable, compact_tardiness, crew_recovery, crew_roster, cyclic_berth, depot_routes, gantry, lock_quay, personal_roster, quay_calls, scenario_assignment, shift_roster, surgery, surgery_recourse, vehicle_crew, weighted_tardiness |
| HiGHS | common_commitment, lot_sizing, order_windows, robust_appointments, tree_profit, unit_commitment |

For QuayCalls, choose the CP-SAT control only with a compatible discrete
domain. For LotSizing, the measured HiGHS routine covers two items and one
machine with at most one setup per item per period. CrewRecovery, VehicleCrew
and the personal and shift rosters enumerate complete options on the generated
instances. Their formulation and construction cost grows as the instances
get larger. The developed controls provide reproducible comparisons on these
cases, and model coverage of other tools should be established separately.

The four original S3 comparison families and the existing JobShop/Flexible
CP-SAT comparisons were outside the new 36-model campaign. GridInvestment,
ClusterInvestment, ExpansionTree and GasPower are Python-backend models without
a separate native arm. The campaign therefore covers all 42 native capabilities
when combined with the six prior comparisons.
