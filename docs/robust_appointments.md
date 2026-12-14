# Robust appointment schedules with linear witnesses

`scenario.RobustAppointments` takes a complete sparse linear formulation of
the robustness certificate. The problem identifies patient-position assignment
columns and appointment time columns. Provide the remaining variable bounds,
integer columns, objective coefficients, and compressed sparse row matrix from
your robust counterpart. A solution contains an appointment order, its
nondecreasing times, and every witness column. The Rust checker verifies both
links to the appointment plan, all bounds and rows, and the objective. Forming
the robust counterpart from distributional inputs is a separate modeling step.

The optional `scheduling_craft.robust_appointments_opt.solve` function requires
NumPy and SciPy with HiGHS. It fixes the current assignment, solves a linear
program for the remaining continuous witness and times, and tries adjacent
swaps under a deadline. The result certifies the submitted witness. The native
constructor uses zero times and intersects the bounds of independent recourse columns. Coupled auxiliary decisions may require the LP backend.
Native checking and incumbent retention work with any declared witness that
satisfies the model.

[A Distributionally Robust Optimization Approach for Outpatient Colonoscopy Scheduling](https://doi.org/10.1016/j.ejor.2019.11.039)
