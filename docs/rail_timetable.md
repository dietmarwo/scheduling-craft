# Passenger waiting under capacity constraints

[Run the example](../examples/rail_timetable.py). The rate vector supplies consecutive, equal-length demand periods. Times and headway bounds share a unit. The fixed service count and capacity govern boarding. Each service takes the smaller of its capacity and the passengers waiting. Headway bounds apply only between consecutive trains. Departures start at or after zero and must precede the end of the last period.

The cost for each interval is its length times the initial queue plus half the arrivals, with the length multiplying both terms. Include the initial and final intervals. A change in demand inside an interval changes the arrival count through its piecewise integral. This is a trapezoidal estimate of waiting across the interval.

[Hassannayebi and Zegordi](https://doi.org/10.1016/j.cor.2015.12.011) study variable and adaptive neighborhoods. Here each neighborhood varies multiple departures at once on shrinking grids. At the same departure time and service number, a label with no greater waiting cost and no larger remaining queue dominates another because the boarding recursion is monotone. Cross-time dominance is unsafe. The algorithm limits large frontiers and caps stored states at one million, so the final result is a feasible approximation. Tests compare small grids with enumeration and check queue carryover.
