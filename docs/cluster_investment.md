# Cluster investment

`scheduling_craft.grid_opt.ClusterInvestment` uses the grid investment model with an explicit physical unit size for each clustered thermal resource. The investment increment belongs to the capacity record. These quantities can differ. Specify a separate capacity record for storage energy and a duration interval in hours. Store operating profiles in horizon order and use period weights to set the annualization.

The optional `mip` extra supplies the sparse solver. Commitment can be fractional or integer as selected by the model. Starts, shutdowns, and minimum up and down times follow the cyclic hourly index. Reservoirs may spill inflow and batteries maintain charge and discharge headroom. `grid_opt.check` audits all dispatch decisions and computes annualized investment, operating, and policy cost.

The first feasible plan uses a restricted operating policy. Later sparse LP or MIP passes can improve it within the budget. Restricted operation can be infeasible where the full hourly model admits a solution, and finding the global optimum is outside the solver contract.

See [Cluster investment example](../examples/cluster_investment.py), [Grid investment](grid_investment.md), and [the planning formulation](https://doi.org/10.1287/ijoo.2023.0005).
