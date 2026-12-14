# Scenario facility assignment

Assign every job to one facility before processing durations are known. Each scenario has its own start-time vector and uses the same assignment vector. Durations and demands are indexed by facility, then job. Release times and starts are nonnegative integer ticks. Scenario probabilities sum to one.

The solver builds load-aware assignments and schedules each facility with an earliest-feasible cumulative calendar. It tries several ordering rules, then searches single-job reassignments. The checker sweeps capacity events in every scenario and recomputes the probability-weighted makespan. The search is heuristic and supplies no optimality certificate.

[Stochastic Planning and Scheduling with Logic-Based Benders Decomposition](https://doi.org/10.1287/ijoc.2022.1184)
