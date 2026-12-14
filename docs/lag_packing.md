# Bin packing with time lags

Use `project.LagPacking` to assign each item to a capacitated bin in one period. Periods run from 1 through the horizon. Item and bin indices start at zero. The optional bin limit applies independently in each period. The solution lists a period and bin for each item in input order.

A lag arc requires the time at its head to be at least the time at its tail plus the signed lag. A reverse arc with a negative lag can place an upper bound on separation. For `n` items the implicit nodes `n` and `n + 1` have fixed times of zero and one past the horizon. They can be referenced by arcs and do not occupy bins. The objective counts occupied bin-period pairs.

The solver propagates windows from the difference constraints. It packs items by descending weight into a best-fitting bin and tries relocating items or whole bin contents, propagating forced time changes before repacking. Finite bin limits can make a feasible assignment hard to find. The search does not certify optimality.

See the [runnable example](../examples/lag_packing.py) and [Letelier et al. (2022)](https://doi.org/10.1287/ijoc.2022.1165).
