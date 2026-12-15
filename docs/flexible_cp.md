# Experimental CP-SAT control for flexible job shops

`scheduling_craft.flexible_cp.solve(problem, seconds, seed=41)` accepts a
`shop.Flexible` problem with `preemption_allowed=False`. Install the existing
`scheduling-craft[cp]` extra to use it. The control runs one OR-Tools worker
in a fresh interpreter and includes the interpreter startup and model
construction in its search deadline. It returns a checked makespan witness
or `None` if the worker has no incumbent. The general `solve` entry point
uses the native Rust solvers.

`flexible_cp.repair(problem, incumbent, released, seconds, seed=41)` takes
zero-based `(job, operation)` pairs. Operations outside that set keep their
machines and their relative order on each machine. All start times can
change. Repair retains the input schedule when its worker finds no result.

## Reproduce the comparison

Use Python 3.12 on Linux with PyJobShop 0.0.9 and OR-Tools 9.15.6755 in one
external benchmark environment. Run the old native package and the
candidate from separate installs. Pin each paired shard to the same CPU
and set the BLAS and OpenMP thread limits to one.

```sh
python benchmarks/flexible_qualification.py manifest generated.jsonl
python benchmarks/flexible_qualification.py manifest public.jsonl --public-source /path/to/fjsp-instances
taskset -c 4 old-python benchmarks/flexible_qualification.py run generated.jsonl control-0.jsonl --arms direct pyjobshop restart --seconds 3 --shard 0 --shards 4
taskset -c 4 candidate-python benchmarks/flexible_qualification.py run generated.jsonl candidate-0.jsonl --arms native --seconds 3 --shard 0 --shards 4
python benchmarks/flexible_report.py generated.jsonl 'control-*.jsonl' 'candidate-*.jsonl'
```

Run shards 1 through 3 on CPUs 5 through 7. OR-Tools imports happen before
the timed warm comparison. The timed interval includes building the model
and extracting and checking the witness. The external rows include model
sizes, conflicts, and incumbent and bound progress. The report independently
replays all witnesses. Public cases use the native zero-based machine IDs
and processing times from the pinned data archive. [SchedulingLab public
instances at ac4c340](https://github.com/SchedulingLab/fjsp-instances/tree/ac4c3402312bfbeafcf4472d78be567d4e6b46ab)
