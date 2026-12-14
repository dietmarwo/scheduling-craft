# Continuous quay calls

Each visit selects a leftmost quay coordinate and berthing start. Handling duration grows with distance from the ideal position. Two vessels at the same port may touch in space or time. Occupation rectangles also include fixed vessels. The first arrival is freely timed and the model uses its berthing start. Later arrivals follow the preceding completion and the selected leg's travel duration. Each sailing option includes its fuel cost.

The constructor considers the ideal position, quay edges, and edges of existing occupations. A bounded beam retains alternative partial routes and sailing options while propagating arrivals. Search removes linked calls together, then reinserts complete routes or interleaves calls by readiness. Neighborhoods grow after unsuccessful attempts. The event sweep audits overlaps at each port, and objective recomputation includes waiting, handling, finish penalties, and sailing costs. Candidate coordinates and beam width restrict search coverage.

[An adaptive large neighborhood search heuristic for the multi-port continuous berth allocation problem](https://doi.org/10.1016/j.ejor.2024.02.003)
