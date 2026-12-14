# Shared flight slots under uncertain airport capacity

[Air traffic scheduling and operations](https://doi.org/10.1287/opre.2020.1985) motivates a two-stage heuristic. Run [the example](../examples/air_traffic.py) to see the second departure delayed in only one weather state.

Use zero-based periods, flight indices and airports. Each flight has a requested departure, a fixed planned duration, a range of actual durations and two delay limits and prices in departure, arrival order. Each connection is a predecessor, successor and minimum time. Scenarios share planned aircraft and passenger connections. Only aircraft connections constrain actual times. Each airport and weather index selects rows of the form a departures + b arrivals ≤ capacity in that period.

The constructor propagates connection bounds and books operations in planned order, retrying earlier shared slots. The objective weights absolute departure displacement by rho and expected positive delay cost by 1 − rho. Early arrival earns no credit. The greedy order can miss feasible coordinated changes. A missing incumbent provides no infeasibility certificate.
