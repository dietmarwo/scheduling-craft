# Workload smoothing on assembly lines

Use `project.LineBalance` to distribute tasks across a fixed number of ordered stations with a common cycle time. Tasks and stations use zero-based indices. Optional station windows give inclusive earliest and latest stations for each task. Each precedence pair requires the predecessor's station to be at or before the successor's station.

Station loads cannot exceed the cycle time. The objective subtracts the smallest load from the cycle time, which gives the largest idle time across the line. Empty stations have zero load.

The solver fills stations in both directions with precedence-compatible tasks. It varies task priorities and searches alternate combinations against progressively tighter minimum workloads. Branching is restricted by instance size and the search budget, so the solver may leave a better balance or a feasible assignment undiscovered.

See the [runnable example](../examples/line_balance.py) and [Pinnoi and Wilhelm (1997)](https://doi.org/10.1287/ijoc.9.4.335).
