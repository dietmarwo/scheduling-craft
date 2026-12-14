# Depot routes

`transit.DepotRoutes` covers every fixed-time trip with a vehicle route that starts and ends at the same depot. Depot capacities limit active vehicles. The objective sums directional pull-out, compatible connection, and directional pull-in costs. A null endpoint cost disables that endpoint. Connections list the compatible ordered trip pairs. An arrival at the next trip's start time is allowed. Trip, depot, and connection indices are zero-based.

The solver uses a sparse bipartite path cover to construct routes, then assigns whole routes to capacity-constrained depot slots. It uses an endpoint-cost relaxation to propose a second cover and exchanges route tails to reduce the checked cost. For up to eight trips, it enumerates depot-consistent routes and partitions while budget remains. The path covers can miss feasible depot assignments when endpoint arcs are sparse. The large-instance search makes no optimality claim.

Model references are [Ribeiro and Soumis](https://doi.org/10.1287/opre.42.1.41) and [Hadjar, Marcotte, and Soumis](https://doi.org/10.1287/opre.1050.0240).
