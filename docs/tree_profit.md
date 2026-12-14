# Generator profit on a scenario tree

`energy.TreeProfit` maximizes expected revenue less convex fuel, fixed operating,
startup, and shutdown costs. The root is node zero and has no incoming transition.
Every other node references an earlier parent. Probabilities are unconditional
reach probabilities. The children of every internal node must partition its
probability. The sparse decision maps use zero-based node indices and optional
default values.

The search evaluates stationary feasible policies, then applies backward dynamic
programming over commitment lock duration and a finite generation grid. A node
inherits one state from its parent and chooses its own successor state. Ramp
limits restrict grid transitions between consecutive on states. The method is
exact on the declared search grid when its backward pass completes. Continuous
generation is discretized and large state spaces may retain the stationary
incumbent. The checker accepts continuous generation satisfying the original
limits.

[Strong Formulations for the Multistage Stochastic Self-Scheduling Unit Commitment](https://doi.org/10.1287/opre.2016.1520)
