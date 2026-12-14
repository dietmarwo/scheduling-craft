# Integrated gas and power scheduling

Use `energy.GasPower` with the optional `mip` extra. Call `problem.solve(seconds, seed=...)` to obtain a complete joint dispatch or `None`. The returned `decisions` dictionary is keyed by decision name, asset identifiers and 1-based operating period. Pre-horizon commitment and production use period 0. Pass the decisions to `problem.check` to verify the witness and recompute its weighted electricity and gas cost.

The sparse MILP joins binary unit commitment and ordered power bids with DC transmission, directed gas flows, gas supply segments and load shedding. Piecewise secants upper-bound the convex fuel and pipeline quadratics on bounded intervals. The checker evaluates the original quadratics, weighted costs and network balances. The secant restriction can miss feasible solutions near a boundary and gives an incumbent without an optimality certificate for the original problem. Zone prices can be fixed at their supplied lower bound because they affect feasibility only through the upper limit implied by selected generation bids.

The joint primal model is inspired by the network and commitment formulations in [Byeon and Van Hentenryck](https://doi.org/10.1287/ijoc.2021.1128).
