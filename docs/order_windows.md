# Order windows

`project.OrderWindows` schedules work orders on a shared workforce with
unlimited overtime. Each order specifies `work`, `release`, `due`,
`tardiness_cost`, `min_intensity`, and `max_intensity`. The horizon is
the length of `capacities`. Periods are zero-based and the finish period
is inclusive. A solution supplies a `start` and consecutive
`intensities` for every order, in input order. Intensities sum to one per
order. The checker calculates overtime from the period loads.

An earliest minimum-length window gives a feasible starting schedule.
Window moves use incremental period loads and evaluate all windows for
the selected order against the current loads. A max-flow residual step
assigns as much work to regular capacity as possible for each fixed set
of windows. Randomized removal and reinsertion diversify the search.
The discrete window search is heuristic. Max flow minimizes overtime
for its given windows.

Reference: [Polyhedral Results and Branch-and-Cut for the Resource Loading Problem](https://doi.org/10.1287/ijoc.2020.0957).
