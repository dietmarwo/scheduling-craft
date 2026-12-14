# Scenario tree expansion planning

Use `energy.ExpansionTree` with the optional `mip` extra. The model takes tree nodes in parent-first order, with their unconditional probabilities, demand factors and capital factors. Representative days contain demand and optional generation profiles for each sample. Nodes carry shared investments and each scenario-day block has its own commitment, dispatch, reserves, flows and storage schedule.

The capacity master minimizes investment cost subject to derated adequacy and inherited builds. Dispatch starts with local generation when possible and improves it through reusable sparse linear programs with fixed commitment. Small cases can evaluate single-asset additions and reoptimize commitments with a MILP. The method returns a feasible incumbent when available. It does not perform a joint optimization over the full investment tree. Budget and sampled blocks can limit the operating cost improvements.

The solution contains one build vector per asset family and node, plus dense NumPy arrays indexed by hour and asset within each block. `witness_entries()` estimates the size before solving, and `check(solution)` independently verifies the chronology, nodal balances, limits and expected cost.

The scenario-tree structure follows the multiscale planning model of [Tanınmış et al.](https://doi.org/10.1287/ijoc.2022.1177).
