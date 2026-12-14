# Projects with partially renewable resources

`project.CalendarProject` minimizes the start of the last activity. The first and
last activities have zero duration, and the first starts at zero. A lag
`(i, j, delta)` requires `start[j] - start[i] >= delta`. For an upper
bound on that separation, provide the reverse arc with the negated bound.

Activity `i` occupies periods `start[i] + 1` through `start[i] + durations[i]`.
Each resource lists sorted distinct periods in `1..=deadline` and one demand per
activity. Its capacity limits total consumption summed over those periods.
Activities finish by `deadline` by default. Set `sink_deadline_only=True` when
the deadline applies to the last activity alone. Use explicit lags from
activities to the sink when they must finish before it.

The solver propagates temporal windows, tests interpolated schedules and repairs
resource overloads with single-activity shifts and shifts propagated through the
lag graph. Prefix counts accelerate overlap calculations, with binary search for
sparse long horizons. On short, small instances, a branching search can also
test a target using resource lower bounds grouped by consumption signature.
Search is budgeted and may return no incumbent or a suboptimal schedule.
The checker independently reconstructs consumption from the submitted starts.

[Watermeyer and Zimmermann, signed lags and partially renewable resources](https://doi.org/10.1007/s00291-020-00583-z) ·
[Partition-based search](https://doi.org/10.1007/s00291-021-00654-9) ·
[Constructive search](https://doi.org/10.1007/s10951-022-00735-9)
