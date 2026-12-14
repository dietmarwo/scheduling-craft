# Project resource provision cost

`project.PeakCost` schedules activities before a deadline and pays a fixed
per-unit cost for each resource provisioned. Demand in each period is the sum
of the requirements of the activities in progress. The provision must cover
the largest of those sums, and its unit cost is charged once for the project.
The first and last activities have zero duration, and the first starts at zero.

A lag `(i, j, delta)` requires `start[j] - start[i] >= delta`.
Supply `durations[i]` as the lag for finish-to-start precedence. The solution
returns `start_times` and one `provision` amount per resource.

The solver starts with propagated temporal windows and shifts activities to
reduce the cost of paid peaks. Small instances can also be searched for schedules
under tighter provision levels using mandatory overlaps. Long horizons use
event-based profile evaluation during construction. Search is budgeted and
can return a suboptimal schedule or no incumbent. The checker rebuilds
instantaneous peaks from start and finish events and prices the submitted
provision amounts.

[Kreter et al., resource availability cost problems](https://doi.org/10.1016/j.ejor.2017.10.014)
