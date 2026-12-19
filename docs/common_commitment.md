# Shared unit commitment with scenario dispatch

`energy.CommonCommitment` chooses one on/off sequence per unit. The units start
offline. Startup charges depend on the consecutive offline periods observed
within the horizon, so startup in the first period has zero startup charge.
The checker accounts for fixed costs once and weights production costs by the
declared scenario probabilities. It checks production against demand as a lower
bound and capacity against demand plus reserve separately.

The constructor builds all eligible units' feasible ramp envelopes. For each
scenario, it raises production in variable-cost order while propagating each
raise to nearby periods when needed to satisfy ramp limits. Search also evaluates
alternate commitment paths by toggling contiguous operating blocks. A final
bounded repair can trim costly excess supply, propagate ramp changes and
restore supply in affected periods on other units. It keeps the commitment
fixed and checks the complete dispatch before accepting a reduction. This
dispatch and commitment search is heuristic and provides feasible upper bounds.

[On the Structure of Decision Diagram-Representable Mixed Integer Programs with Application to Unit Commitment](https://doi.org/10.1287/opre.2022.2353)
