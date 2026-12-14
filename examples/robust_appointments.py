"""Schedule two appointments with a complete two-regime cost witness."""

import scheduling_craft as sc


def example():
    # Columns are four assignment indicators, two times, and two regime costs.
    # Each regime cost bounds both earliness and lateness around its target.
    return sc.scenario.RobustAppointments(
        horizon=12,
        assignment_columns=[[0, 1], [2, 3]],
        time_columns=[4, 5],
        initial_order=[0, 1],
        variable_lower=[0] * 8,
        variable_upper=[1, 1, 1, 1, 12, 12, None, None],
        integer_columns=[0, 1, 2, 3],
        objective=[0, 0, 0, 0, 0, 0, 0.75, 0.25],
        objective_offset=0,
        row_offsets=[0, 2, 4, 6, 8],
        columns=[5, 6, 5, 6, 5, 7, 5, 7],
        coefficients=[-1, 1, 1, 1, -1, 1, 1, 1],
        row_lower=[-4, 7, -3, 9],
        row_upper=[None] * 4,
    )


if __name__ == "__main__":
    problem = example()
    try:
        from scheduling_craft.robust_appointments_opt import solve
    except ImportError:
        # Without the mip extra, the native constructor builds a checked witness.
        native = sc.solve(problem, limits=sc.Limits(seconds=1))
        assert native.solution is not None
        audit = sc.check(problem, native.solution)
        assert audit.feasible
        print(f"Native witness cost {audit.objective:.2f}; "
              "install scheduling-craft[mip] for the LP repair")
    else:
        result = solve(problem, seconds=3)
        assert result is not None
        solution, objective = result
        audit = sc.check(problem, solution)
        assert audit.feasible and abs(audit.objective - objective) < 1e-8
        print(f"Robust cost {audit.objective:.2f}")
