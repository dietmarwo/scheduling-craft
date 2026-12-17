"""Deterministic small safety probes for optional native scheduling searches.

Run as a module separately for each wheel installation and compare the JSONL
records by fixture, action and work cap. Trace previews are public diagnostics;
the runner does not infer optional branch entry from them.
"""
import argparse
from collections import Counter
from copy import deepcopy
from dataclasses import asdict, replace
import hashlib
import json
from math import isclose
import os
from pathlib import Path

import scheduling_craft as sc
from scheduling_craft.terminal import Baggage, Gantry

from .campaign import CONTROLS, problem_digest
from .campaign_roster import personal_row


def _case(model):
    return CONTROLS[model].generate(41)


def _arrival_row(problem, columns, coefficients, lower, upper):
    indices = list(problem.columns) + list(columns)
    return replace(problem, columns=indices,
                   coefficients=[*problem.coefficients, *coefficients],
                   row_offsets=[*problem.row_offsets, len(indices)],
                   row_lower=[*problem.row_lower, lower], row_upper=[*problem.row_upper, upper])


def cases():
    appointments = _case("robust_appointments")
    yield "F02/convex", appointments, None
    first_recourse = max(appointments.time_columns) + 1
    order = list(appointments.initial_order)
    values = list(appointments.variable_lower)
    for position, patient in enumerate(order):
        values[appointments.assignment_columns[patient][position]] = 1
    values[first_recourse:] = [2 * appointments.horizon] * (len(values) - first_recourse)
    warm = dict(sequence=order, schedule=[0.0] * len(order), values=values)
    yield "F02/coupled-recourse", _arrival_row(
        appointments, [first_recourse, first_recourse + 2], [1, 1], 1, None), warm
    lower = list(appointments.row_lower)
    lower[2] += 1
    yield "F02/position-dependent", replace(appointments, row_lower=lower), None
    lower[2] = appointments.horizon + 1
    yield "F02/nonredundant-inactive", replace(appointments, row_lower=lower), None

    shift = _case("shift_roster")
    yield "F03/exchange", shift, None
    for count in (24, 25):
        yield f"F03/nurses-{count}", replace(shift, nurses=[shift.nurses[0]] * count), None
    one_shift = dict(shift.nurses[0], min_minutes=0, max_minutes=10_000,
                     max_shifts=[4], min_work_run=1, unavailable=[])
    for days in (64, 65):
        coverage = [[shift.coverage[t % len(shift.coverage)][0]] for t in range(days)]
        nurse = dict(one_shift, unavailable=list(range(8, days)))
        yield f"F03/cells-{days}", replace(shift, coverage=coverage, shift_minutes=[480],
                                          nurses=[nurse], forbidden_successions=[], requests=[]), None
    for count in (65536, 65537):
        nurses = [one_shift]
        if count == 65537:
            nurses.append(dict(one_shift, unavailable=list(range(16))))
        yield f"F03/candidate-rows-{count}", replace(
            shift, coverage=[[shift.coverage[0][0]]] * 16, shift_minutes=[480],
            nurses=nurses, forbidden_successions=[], requests=[]), None

    personal = _case("personal_roster")
    yield "F04/penalized", personal, None
    yield "F04/penalized-longer", replace(personal, demand=list(personal.demand) * 2), None
    skills = [dict(skills=[0, 1], preferences=[])] * 2
    paired = replace(personal, nurses=skills, rules=[], demand=[[[1, 0], [0, 1]],
                                                                 [[1, 0], [0, 0]]])
    yield "F04/skill-reassignment", paired, dict(shifts=[[0, None], [1, None]],
                                                skills=[[0, None], [1, None]])
    for coverage in ("minimum", "exact"):
        yield f"F04/{coverage}", replace(personal, coverage=coverage), None
    for count in (10, 11):
        nurses = [personal.nurses[i % len(personal.nurses)] for i in range(count)]
        yield f"F04/nurses-{count}", replace(personal, nurses=nurses), None
    for count in (4096, 4097):
        nurse = dict(personal.nurses[0], preferences=personal.nurses[0]["preferences"] * count)
        yield f"F04/preferences-{count}", replace(personal, nurses=[nurse, *personal.nurses[1:]]), None

    recovery = _case("crew_recovery")
    yield "F05/overlap", recovery, None
    for tasks, duties in ((18, 3), (19, 3), (18, 16), (18, 17)):
        task_rows = list(recovery.tasks)
        task_rows.extend(dict(task_rows[-1], departure=550 + 20 * i, arrival=560 + 20 * i)
                         for i in range(tasks - len(task_rows)))
        duty_rows = list(recovery.duties)
        duty_rows.extend(dict(duty_rows[0], original_tasks=[]) for _ in range(duties - len(duty_rows)))
        yield f"F05/tasks-{tasks}-duties-{duties}", replace(
            recovery, tasks=task_rows, duties=duty_rows), None

    baggage = Baggage(3, [dict(stations=1, parking=1, belt=belt) for belt in (5, 10)],
                      [dict(earliest=0, latest=0, end=3, containers=1,
                            arrivals=[bags], station_bounds=[[1, 1], [1, 1]]) for bags in (7, 5)],
                      [0] * 3, 1, 0, 3, [[0, 2]], 0.4, [0.4, 0.8], [2.0, 1.0])
    yield "F06/full-swap", baggage, dict(assignments=[
        dict(carousel=c, stations=1, start=0, depletion=0) for c in range(2)],
        indicators=[dict(carousel=0, peak=0, threshold=0)])
    yield "F06/dominated-profiles", _case("baggage"), None
    impossible = [dict(f, station_bounds=[[1, 1], None]) for f in baggage.flights]
    yield "F06/impossible-assignment", replace(baggage, flights=impossible), None
    delayed = dict(baggage.flights[0], earliest=1, latest=1)
    yield "F06/zero-storage", replace(baggage, flights=[delayed]), None
    for span in (2048, 2049):
        ordinary = _case("baggage")
        first = ordinary.flights[0]
        end = first["earliest"] + span
        flights = [dict(first, end=end), *ordinary.flights[1:]]
        yield f"F06/profile-span-{span}", replace(
            ordinary, periods=end, flights=flights, storage_capacity=[12] * end), None

    crew = _case("crew_roster")
    yield "F07/scarce", crew, None
    shared = [dict(crew.pairings[0], departure=1980, arrival=2100, flight_minutes=120,
                   uncovered_minutes=price, aircraft=i, required_visa=None,
                   cross_base=False, demand=1)
              for i, price in enumerate((300, 250, 200))]
    specialists = [dict(qualifications=qualifications, visas=[], fixed_activities=[],
                        prior_flight_minutes=0) for qualifications in ([0, 2], [0, 1], [1])]
    yield "F07/three-roster-exchange", replace(crew, pairings=shared, crew=specialists), {
        "rosters": [[0], [1], []]}
    for count in (64, 65):
        filler = dict(qualifications=[99], visas=[], fixed_activities=[], prior_flight_minutes=0)
        members = [*specialists, *[filler] * (count - len(specialists))]
        yield f"F07/members-{count}", replace(crew, crew=members, pairings=shared), {
            "rosters": [[0], [1], *[[] for _ in range(count - 2)]]}
    member = dict(crew.crew[0], fixed_activities=[
        dict(start=0, end=crew.horizon_days * 1440, kind="work")])
    yield "F07/illegal-empty", replace(crew, crew=[member]), None
    # Many legal short pairings produce a much wider prefix tree.
    pairings = [dict(crew.pairings[0], departure=1440 * (i // 5) + 180 * (i % 5) + 360,
                     arrival=1440 * (i // 5) + 180 * (i % 5) + 450,
                     flight_minutes=45, demand=4, cross_base=False, required_visa=None)
                for i in range(30)]
    yield "F07/wide-prefix", replace(crew, pairings=pairings), None

    cyclic = _case("cyclic_berth")
    yield "F08/wraparound", cyclic, None
    for periods in (128, 129):
        yield f"F08/periods-{periods}", replace(cyclic, crane_capacity=[10] * periods), None
    for count in (16, 17):
        yield f"F08/vessels-{count}", replace(
            cyclic, crane_capacity=[10] * 128, vessels=[
                dict(cyclic.vessels[i % len(cyclic.vessels)], loading=0, yard_blocks=0,
                     feasible_window=[i * 6, i * 6 + 5], expected_window=[i * 6, i * 6 + 5])
                for i in range(count)]), None
    invalid_window = dict(cyclic.vessels[0], feasible_window=[0, 0])
    yield "F08/invalid-window", replace(cyclic, vessels=[invalid_window]), None
    impossible_window = dict(cyclic.vessels[0], feasible_window=[0, 1])
    yield "F08/impossible-window", replace(cyclic, vessels=[impossible_window]), None

    gantry = _case("gantry")
    yield "F09/opposing", gantry, None
    for end in (64, 65):
        jobs = [dict(source=end - 1, earliest_finish=0, deadline=1000)]
        yield f"F09/end-{end}", Gantry(end, 1, [0, 1], [2], jobs), None
    for count in (16, 17):
        yield f"F09/seaside-{count}", Gantry(8, 1, [0, 1], [2] * count, []), None
        jobs = [dict(source=7, earliest_finish=i * 4, deadline=1000 + i)
                for i in range(count)]
        yield f"F09/landside-{count}", Gantry(8, 1, [0, 1], [2], jobs), None

    quay = _case("quay_calls")
    yield "F10/blockers-and-sailing", quay, None
    for visits in (40, 41):
        ships = [deepcopy(quay.ships[i % len(quay.ships)]) for i in range((visits + 1) // 2)]
        if visits % 2:
            ships[-1]["calls"] = ships[-1]["calls"][:1]
            ships[-1]["sailing"] = []
        yield f"F10/visits-{visits}", replace(quay, ships=ships), None
    ports = [dict(quay.ports[0], fixed=[dict(position=0, length=8, start=0, duration=30)]),
             quay.ports[1]]
    yield "F10/blocked-geometry", replace(quay, ports=ports), None

    surgery = _case("surgery")
    yield "F11/multiple-days", surgery, None
    rooms = [dict(room, hospital=0) for room in surgery.rooms]
    yield "F11/same-hospital-same-day", replace(surgery, rooms=rooms), None
    for count in (24, 25):
        patients = [*surgery.patients, *[surgery.patients[-1]] * (count - len(surgery.patients))]
        yield f"F11/patients-{count}", replace(surgery, patients=patients), None

    for count in (24, 25):
        rooms = [*surgery.rooms, *[surgery.rooms[-1]] * (count - len(surgery.rooms))]
        yield f"F11/rooms-{count}", replace(surgery, rooms=rooms), None
    for count in (64, 65):
        extra = count - len(surgery.availability)
        availability = [*surgery.availability, *[[0] * surgery.days] * extra]
        costs = [list(row) + [0] * extra for row in surgery.deployment_costs]
        patients = [dict(patient, durations=list(patient["durations"]) + [None] * extra)
                    for patient in surgery.patients]
        yield f"F11/surgeons-{count}", replace(
            surgery, availability=availability, deployment_costs=costs, patients=patients), None

    vehicle = _case("vehicle_crew")
    yield "F12/changeovers", vehicle, None
    yield "F12/no-changeovers", replace(vehicle, changeovers=False), None
    yield "F12/tiny", replace(vehicle, trips=vehicle.trips[:2]), None
    for count in (128, 129):
        trips = [dict(vehicle.trips[i % len(vehicle.trips)], start=60 + i * 30, end=72 + i * 30)
                 for i in range(count)]
        yield f"F12/trips-{count}", replace(vehicle, trips=trips), None


def _inspect(problem, solution):
    if problem.model == "personal_roster" and problem.coverage != "penalized":
        shifts, skills = solution["shifts"], solution["skills"]
        row_problem = replace(problem, coverage="penalized")
        score = sum(personal_row(row_problem, i, s, k)
                    for i, (s, k) in enumerate(zip(shifts, skills, strict=True)))
        for d, demand in enumerate(problem.demand):
            counts = Counter((s[d], k[d]) for s, k in zip(shifts, skills, strict=True))
            for j, row in enumerate(demand):
                for k, required in enumerate(row):
                    assert counts[j, k] >= required
                    if problem.coverage == "exact":
                        assert counts[j, k] == required
        return score
    if problem.model == "vehicle_crew" and not problem.changeovers:
        vehicle_for_trip = {trip: i for i, route in enumerate(solution["routes"])
                            for trip in route["trips"]}
        for duty in solution["duties"]:
            assert len({vehicle_for_trip[trip] for piece in duty["pieces"] for trip in piece}) == 1
        problem = replace(problem, changeovers=True)
    return CONTROLS[problem.model].inspect(problem, solution)


def run(action, problem, cap, initial=None):
    limits = sc.Limits(seconds=2.0, workers=1, seed=41, max_moves=cap)
    if action == "construct":
        result = sc.construct(problem, limits=limits)
    else:
        result = sc.solve(problem, limits=limits, initial=initial)
    record = dict(action=action, cap=cap, status=result.status, reason=result.stop_reason,
                  objective=result.objective, stats=asdict(result.stats))
    if result.solution is not None:
        native = sc.check(problem, result.solution)
        assert native.feasible and isclose(native.objective, result.objective, abs_tol=1e-7), native
        reference = _inspect(problem, result.solution)
        assert isclose(reference, result.objective, abs_tol=1e-7), (reference, result.objective)
        record["independent_objective"] = reference
        encoded = json.dumps(result.solution, sort_keys=True, separators=(",", ":"))
        record["solution_sha256"] = hashlib.sha256(encoded.encode()).hexdigest()
    if initial is not None:
        comparison = sc.check(problem, initial).objective
        sign = -1 if CONTROLS[problem.model].maximize else 1
        assert result.objective is not None and sign * (result.objective - comparison) <= 1e-7
    return record, result.solution


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build", required=True)
    parser.add_argument("--fixture", action="append", default=[],
                        help="Retain fixtures with a matching name prefix")
    parser.add_argument("--caps", type=int, nargs="+", default=[0, 1, 100, 10_000])
    args = parser.parse_args()
    for label, problem, initial in cases():
        if args.fixture and not any(label.startswith(prefix) for prefix in args.fixture):
            continue
        base = dict(build=args.build, name=label, model=problem.model,
                    sha256=problem_digest(problem), affinity=sorted(os.sched_getaffinity(0)) if hasattr(os, "sched_getaffinity") else None,
                    package=str(Path(sc.__file__).resolve()))
        try:
            sc.validate(problem)
        except ValueError as error:
            print(json.dumps(dict(base, validation_error=str(error))), flush=True)
            continue
        constructed, candidate = run("construct", problem, 10_000)
        print(json.dumps(dict(base, **constructed)), flush=True)
        warm = initial if initial is not None else candidate
        for cap in args.caps:
            row, _ = run("cold", problem, cap)
            print(json.dumps(dict(base, **row)), flush=True)
            if warm is not None:
                row, _ = run("warm", problem, cap, warm)
                print(json.dumps(dict(base, **row)), flush=True)


if __name__ == "__main__":
    main()
