# Collaborative surgery planning

Each room is a single session with a hospital, day, regular duration, overtime limit and opening costs. Patients declare a due day, room eligibility, preparation and cleaning times, and a procedure duration for each qualified surgeon. A case's incision time determines its room and surgeon intervals. Open rooms, surgeon deployments and minimum overtime follow from these intervals. The objective sums their costs and deducts optional patient rewards.

The solver builds room and surgeon calendars jointly. It gives priority to cases with few feasible placements, tests weighted surgeon workload and surgeon span, and varies its insertion order and priority across restarts. The checker reconstructs both calendars independently. The heuristic can miss feasible schedules and supplies no optimality certificate.

[Collaborative Operating Room Planning and Scheduling](https://doi.org/10.1287/ijoc.2017.0745)
