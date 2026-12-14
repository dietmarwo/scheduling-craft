# Berth allocation with crane profiles

Vessels select a berth, start step, and crane profile. Step indices start at zero. Vessel start windows and berth availability use half-open intervals. A profile gives one crane count per successive shift. The first count applies from the chosen start through the end of that shift. Each subsequent count applies for a full shift. The berth stays occupied through the resulting service interval, and the crane pool is shared across all berths.

The constructor scans start and berth alternatives with componentwise-dominated profiles removed. Search reinserts vessels from nearby service times. The checker sorts berth intervals and sweeps crane events independently of the search's period grid. It recomputes the weighted deviations from each preferred berth and start. Search is heuristic and supplies feasible placements when it finds them.

[Xie, Wu, and Zhang, A Branch-and-Price Algorithm for the Integrated Berth Allocation and Quay Crane Assignment Problem](https://doi.org/10.1287/trsc.2019.0894)
