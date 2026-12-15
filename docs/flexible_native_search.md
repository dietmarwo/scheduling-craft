# Native flexible job-shop search

The nonpreemptive makespan solver starts with the existing contiguous construction. After construction it alternates fresh priority decodes with search from the best machine orders. A fixed work limit bounds candidates across all restarts. Each fresh decode, sampled relocation, paired move and repeated evaluation of a selected candidate consumes one move. A paired move changes two operations in one candidate. The search also stops on cancellation, on the time limit, or when the best schedule reaches a valid lower bound.

The search represents each schedule by a directed graph of job and machine precedences. It computes earliest completions and latest starts for the selected durations. Critical operations and nearby operation windows guide assignment changes and insertion positions. Contiguous critical machine operations also supply moves across the ends of a block. After consecutive batches without strict descent, the search samples moves for two consecutive operations in a critical machine block. Operations outside the selected pair keep their assignments and relative machine order.

Relocations recompute the completion times of tasks reachable from the edited arcs. A candidate is discarded if topological traversal of this region finds a cycle. Every incumbent from a relocation is fully decoded and checked against the problem before publication. The existing fragment repair continues to serve the preemptive path.

## Native development measurements

In this section, V1 is the search described above, the version that ships. The variants are experiments that were not adopted.

The development comparison used every fourth instance in the 96-case generator with namespace `602000`, separate from the qualification namespace `610000`. Both methods used one pinned CPU, seed 41, and a 0.22-second wall allowance per case. The original solver was restarted with successive seeds within the allowance. All reported objectives were checked through the native CLI.

| Machines | Cases | Wins / ties / losses against original restarts | Mean makespan change | Candidate median moves | Original median moves |
| --- | ---: | ---: | ---: | ---: | ---: |
| 4 | 8 | 6 / 2 / 0 | −4.50% | 117,652 | 37,871 |
| 6 | 8 | 7 / 1 / 0 | −6.17% | 59,045 | 15,007 |
| 8 | 8 | 7 / 1 / 0 | −5.35% | 47,021 | 9,305 |
| Pooled | 24 | 20 / 4 / 0 | −5.34% | 53,449 | 15,007 |

The solver's median time to first feasible schedule was 109 µs for the candidate and 100 µs for the original across this pilot. The first-solution construction is shared. Recorded first-feasible times include request parsing, validation and construction before the first incumbent.

An ablation on the same development cases replaced each elite restart with a fresh priority decode. With a single 0.22-second solve per arm, the mixed restart strategy won 14, tied six, and lost four, with a mean makespan reduction of 1.51%. The four-machine group favored fresh-only by 0.11% on average, while the six- and eight-machine groups favored mixed restarts by 3.05% and 1.59%.

The native tests exercise 20,017 charged moves with deterministic trace and witness replay. They cover repeated machine visits and equal-duration alternatives, compare single and paired relocations with full decoding, and check that cancellation and cyclic candidates preserve solver state. Problem validation rejects out-of-range and duplicate alternatives.

On ten fresh five-machine cases of 12 jobs with five operations each, every V1 run reached the default one-million-move cap in 1.75–3.26 seconds of the available 9.5 seconds. Raising the work cap to 20 million exposed the full 9.5-second budget. Four schedules improved and six tied, for a mean makespan reduction of 0.72%. This used the existing explicit work limit.

A separate elite restart experiment perturbed two to seven bottleneck or critical operations before decoding. It won 11, tied nine, and lost four against V1 on 24 other five-machine development cases at 0.65 seconds, for a mean makespan reduction of 0.71%. At 9.5 seconds and a 20-million-move cap on the ten five-machine cases above, the experiment won four, tied three, and lost three, with a mean reduction of 0.42%. The default native search uses the qualified V1 restart policy.

Another experiment restricted tabu to an operation's previous machine and insertion anchor and more often tried adjacent swaps at critical-block boundaries. On the same 24 short-budget development cases it improved mean makespan by 0.04%. Across eight archived five-machine cases at 9.5 seconds and a 20-million-move cap, its mean loss was 0.88% against V1 and 2.43% against PyJobShop. The one-sided 95% upper loss versus PyJobShop was 3.66%.

## Matched two-operation repair

The `flexible_region` Rust example is a diagnostic for the same caller-specified two-operation release supported by the optional CP-SAT repair. Both methods fix the machine assignments and relative machine order of all other operations. Start times may change. The native diagnostic enumerates eligible assignments and insertion positions, with job and machine processing bounds to skip combinations that cannot improve the incumbent. The main native solver continues to sample insertion positions and linked pairs.

On 12 regions around the middle of the most heavily loaded machine, both methods returned the same checked makespan for every region with a 0.10-second allowance. Three regions improved the starting schedule. Across all 12, the mean reduction from the starting makespan was 0.64%. CP-SAT proved optimality on 11 regions and returned the checked incumbent on the remaining region after its search returned `UNKNOWN`. The native diagnostic finished enumeration on all 12. Median elapsed time was 10.94 ms for native including its subprocess startup, and 15.14 ms for the warm in-process CP-SAT arm. These results cover only two released operations.
