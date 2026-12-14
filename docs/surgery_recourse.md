# Surgery planning with cancellation recourse

One set of suite openings, room openings and patient assignments applies across all scenarios. Each scenario marks which assigned patients undergo surgery. The checker sums first-stage opening, scheduling and postponement costs, then adds the uniformly averaged penalties for assigned cases that are cancelled. Suite order defines the flat room indices, with each suite's rooms listed consecutively. A problem holds at most 1,000,000 rooms in total.

The solver searches the shared assignments by relocating and reinserting cases. For each evaluated room and scenario, a Pareto-frontier knapsack selects the feasible subset with the highest retained cancellation penalty. The search caches room recourse costs by capacity and exact patient set. The shared assignment search is heuristic. Knapsacks with exceptionally large frontiers are skipped to bound memory, so the solver can return no incumbent for difficult inputs.

[Logic-based Benders Decomposition and Binary Decision Diagram Based Approaches for Stochastic Distributed Operating Room Scheduling](https://doi.org/10.1287/ijoc.2020.1036)
