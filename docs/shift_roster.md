# Shift roster

`roster.ShiftRoster` assigns each nurse one shift or a day off. The horizon
starts on Monday and complete Saturday–Sunday pairs count as weekends.
Minutes, shift-type caps, unavailable days, forbidden successions, work and
rest runs, and weekend caps are hard constraints. Minimum run lengths apply
to runs surrounded by the opposite assignment status inside the horizon.
The objective sums request penalties and separate staffing costs for
shortfalls and excesses. All shift, nurse and day indices start at zero.

Construction uses a bounded beam of single-nurse paths with resources for
shift counts, minutes, consecutive days and weekends. It prices each path
against staffing from the other nurses, then considers single-day and
multi-day exchanges that preserve coverage. The checker independently
recounts each contract, request and staffing contribution. The bounded
search can miss a feasible roster and does not certify optimality.

Run `python examples/shift_roster.py` for a three-nurse example.
The exchange neighborhoods are related to [A hybrid integer programming and
variable neighbourhood search algorithm to solve nurse rostering problems](https://doi.org/10.1016/j.ejor.2016.09.030).

## Optional mixed-integer repair

From the source checkout, import `repair` from `benchmarks.shift_repair` to
benchmark a SciPy/HiGHS repair of a checked roster. Pass the problem, incumbent
solution, selected nurse indices, zero-based start day, and exclusive stop
day. The default limit is two seconds. The subproblem fixes all other
assignments and includes full-horizon contract totals, weekend counts and
run or succession constraints that cross either edge. It minimizes the
selected window's request and staffing costs. The result keeps the original
roster unless the native checker accepts a strictly better candidate.
This optional helper requires SciPy and a solved window certifies only that
neighborhood.
