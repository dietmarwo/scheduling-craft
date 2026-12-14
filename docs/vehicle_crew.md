# Vehicle and crew scheduling

`transit.VehicleCrew` minimizes the combined number of vehicles and crew duties. A timed trip sequence belongs to one home depot. A compatible connection whose gap accommodates a return to that depot splits the vehicle block into two crew pieces. The crew schedule covers every resulting piece exactly once, with the same depot as the vehicle. One- and two-piece duty types constrain piece duration, break duration, duty span, working time, and start and end windows. Depot sign-on and sign-off count toward duty span and working time.

The solver merges compatible short connections into pieces, then covers the pieces with vehicle blocks using a bipartite path cover on long connections. It compares several merge orders and depot assignments and packs the pieces into crew duties. It enumerates complete vehicle partitions for up to six trips while budget remains. The model assumes unlimited vehicles and depot-to-depot pieces with driver changes at the home depot. The heuristic search can miss feasible schedules and may leave duties unpaired.

The model follows the integrated setting of [Huisman, Freling, and Wagelmans](https://doi.org/10.1287/trsc.1040.0104).
