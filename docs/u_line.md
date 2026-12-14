# Assembly-line balancing with directed setups

Use `project.ULine` to divide tasks across a fixed number of nonempty ordered stations and sequence each station. Task and station indices start at zero. Precedence follows station order and then position within a station. Every station consumes the processing time of its tasks, the forward changeovers between successive tasks, and the backward changeover from its last task to its first. A singleton station also uses its backward setup. The line cycle time is the largest station time. Optional lower and upper bounds apply to the computed cycle time.

The solver generates precedence-compatible task orders and uses dynamic programming to choose cuts between stations. It explores other orders by relocating tasks within their precedence limits. For short stations, a subset search can improve the order for that station's assigned set of tasks. The global search is heuristic.

See the [runnable example](../examples/u_line.py) and [Zohali et al. (2022)](https://doi.org/10.1287/ijoc.2020.1015).
