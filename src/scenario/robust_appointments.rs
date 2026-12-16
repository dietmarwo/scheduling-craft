//! Appointment plans with explicit sparse linear robust certificates.
use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "appointment-search")]
mod separable;

const ABS_TOL: f64 = 1e-5;
const REL_TOL: f64 = 1e-7;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub horizon: f64,
    /// Rows are indexed by patient and columns by appointment position.
    pub assignment_columns: Vec<Vec<usize>>,
    pub time_columns: Vec<usize>,
    /// Optional preferred initial order, indexed by appointment position.
    #[serde(default)]
    pub initial_order: Vec<usize>,
    pub variable_lower: Vec<Option<f64>>,
    pub variable_upper: Vec<Option<f64>>,
    pub integer_columns: Vec<usize>,
    pub objective: Vec<f64>,
    pub objective_offset: f64,
    /// Constraint matrix in compressed sparse row format.
    pub row_offsets: Vec<usize>,
    pub columns: Vec<usize>,
    pub coefficients: Vec<f64>,
    pub row_lower: Vec<Option<f64>>,
    pub row_upper: Vec<Option<f64>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub sequence: Vec<usize>,
    pub schedule: Vec<f64>,
    /// Full column vector, including dual and auxiliary variables.
    pub values: Vec<f64>,
}

fn permutation(order: &[usize], n: usize) -> bool {
    let mut seen = vec![false; n];
    order.len() == n
        && order.iter().all(|&i| {
            seen.get_mut(i)
                .is_some_and(|have| !std::mem::replace(have, true))
        })
}

fn bounds_are_valid(lower: &[Option<f64>], upper: &[Option<f64>], n: usize) -> bool {
    lower.len() == n
        && upper.len() == n
        && lower.iter().zip(upper).all(|(lo, hi)| {
            lo.is_none_or(f64::is_finite)
                && hi.is_none_or(f64::is_finite)
                && lo.zip(*hi).is_none_or(|(a, b)| a <= b)
        })
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let n = p.time_columns.len();
    let cols = p.objective.len();
    let rows = p.row_lower.len();
    if n == 0
        || !p.horizon.is_finite()
        || p.horizon < 0.0
        || p.assignment_columns.len() != n
        || p.assignment_columns.iter().any(|row| row.len() != n)
        || (!p.initial_order.is_empty() && !permutation(&p.initial_order, n))
    {
        return Err("invalid appointment horizon, assignment layout, or initial order".into());
    }
    if !bounds_are_valid(&p.variable_lower, &p.variable_upper, cols)
        || !bounds_are_valid(&p.row_lower, &p.row_upper, rows)
        || p.integer_columns.iter().any(|i| *i >= cols)
        || p.columns.iter().any(|i| *i >= cols)
        || !p.objective_offset.is_finite()
        || p.objective
            .iter()
            .chain(&p.coefficients)
            .any(|v| !v.is_finite())
        || p.row_offsets.len() != rows + 1
        || p.row_offsets.first() != Some(&0)
        || p.row_offsets.last() != Some(&p.columns.len())
        || p.row_offsets.windows(2).any(|w| w[0] > w[1])
        || p.columns.len() != p.coefficients.len()
    {
        return Err("invalid sparse witness system".into());
    }
    let mut seen = vec![false; cols];
    for &i in p.assignment_columns.iter().flatten().chain(&p.time_columns) {
        if seen
            .get_mut(i)
            .is_none_or(|have| std::mem::replace(have, true))
        {
            return Err(
                "assignment and appointment time columns must be distinct and in range".into(),
            );
        }
    }
    Ok(())
}

fn in_bounds(value: f64, lower: Option<f64>, upper: Option<f64>, scale: f64) -> bool {
    value.is_finite()
        && lower.is_none_or(|lo| value >= lo - ABS_TOL - REL_TOL * scale.max(lo.abs()))
        && upper.is_none_or(|hi| value <= hi + ABS_TOL + REL_TOL * scale.max(hi.abs()))
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let n = p.time_columns.len();
    if !permutation(&s.sequence, n) || s.schedule.len() != n || s.values.len() != p.objective.len()
    {
        return Err("invalid sequence, schedule, or witness dimensions".into());
    }
    if s.schedule[0].abs() > ABS_TOL
        || s.schedule
            .iter()
            .any(|&t| !in_bounds(t, Some(0.0), Some(p.horizon), 1.0))
        || s.schedule.windows(2).any(|w| w[0] > w[1] + ABS_TOL)
    {
        return Err("appointment starts must be nondecreasing from zero within the horizon".into());
    }
    for (position, &patient) in s.sequence.iter().enumerate() {
        if (s.schedule[position] - s.values[p.time_columns[position]]).abs() > 1e-6 {
            return Err(format!(
                "schedule differs from witness at position {position}"
            ));
        }
        for (i, columns) in p.assignment_columns.iter().enumerate() {
            let assigned = f64::from(i == patient);
            if (s.values[columns[position]] - assigned).abs() > 1e-6 {
                return Err(format!(
                    "assignment differs from witness at position {position}"
                ));
            }
        }
    }
    for (i, &value) in s.values.iter().enumerate() {
        if !in_bounds(value, p.variable_lower[i], p.variable_upper[i], 1.0) {
            return Err(format!("bound violated at column {i}"));
        }
    }
    if let Some(&i) = p
        .integer_columns
        .iter()
        .find(|&&i| (s.values[i] - s.values[i].round()).abs() > ABS_TOL)
    {
        return Err(format!("integrality violated at column {i}"));
    }
    for (row, pair) in p.row_offsets.windows(2).enumerate() {
        let mut activity = 0.0;
        let mut magnitude = 0.0;
        for k in pair[0]..pair[1] {
            let term = p.coefficients[k] * s.values[p.columns[k]];
            activity += term;
            magnitude += term.abs();
        }
        if !magnitude.is_finite()
            || !in_bounds(
                activity,
                p.row_lower[row],
                p.row_upper[row],
                magnitude.max(1.0),
            )
        {
            return Err(format!("robust witness row {row} violated"));
        }
    }
    let objective = p.objective_offset
        + p.objective
            .iter()
            .zip(&s.values)
            .map(|(c, x)| c * x)
            .sum::<f64>();
    if !objective.is_finite() {
        return Err("nonfinite witness objective".into());
    }
    Ok(objective)
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    #[cfg(feature = "appointment-search")]
    if !budget.construct_only() && !budget.stopped() {
        if let Some((solution, objective)) = separable::solve(p, start, budget) {
            // Keep the start or the default construction when it scores at
            // least as well; the checker's absolute tolerance can make badly
            // scaled rows slack for that witness. A construction error keeps
            // the checked separable witness.
            let incumbent = match start {
                Some(s) => Some(s.clone()),
                None => construct(p, budget).ok().flatten(),
            };
            return Ok(Some(match incumbent {
                Some(s) if check(p, &s).is_ok_and(|value| value <= objective) => s,
                _ => solution,
            }));
        }
    }
    if let Some(solution) = start {
        return Ok(Some(solution.clone()));
    }
    construct(p, budget)
}

fn construct(p: &Problem, budget: &mut Budget) -> Result<Option<Solution>, String> {
    if !budget.tick() {
        return Ok(None);
    }
    let sequence = if p.initial_order.is_empty() {
        (0..p.time_columns.len()).collect::<Vec<_>>()
    } else {
        p.initial_order.clone()
    };
    let mut solution = Solution {
        schedule: vec![0.0; sequence.len()],
        sequence,
        values: vec![0.0; p.objective.len()],
    };
    for (position, &patient) in solution.sequence.iter().enumerate() {
        solution.values[p.assignment_columns[patient][position]] = 1.0;
    }
    if check(p, &solution).is_ok() {
        return Ok(Some(solution));
    }
    // Keep the primary order and times fixed. For separable recourse rows,
    // intersect the implied column intervals before choosing witness values.
    let n = p.objective.len();
    let mut fixed = vec![false; n];
    for &j in p.assignment_columns.iter().flatten().chain(&p.time_columns) {
        fixed[j] = true;
    }
    let mut lo: Vec<_> = p
        .variable_lower
        .iter()
        .map(|v| v.unwrap_or(f64::NEG_INFINITY))
        .collect();
    let mut hi: Vec<_> = p
        .variable_upper
        .iter()
        .map(|v| v.unwrap_or(f64::INFINITY))
        .collect();
    for (r, span) in p.row_offsets.windows(2).enumerate() {
        if !budget.tick() {
            return Ok(None);
        }
        let mut known = 0.0;
        let mut term = None;
        for k in span[0]..span[1] {
            let j = p.columns[k];
            let a = p.coefficients[k];
            if fixed[j] {
                known += a * solution.values[j];
            } else if a != 0.0 && term.replace((j, a)).is_some() {
                // A coupled row needs the optional LP optimizer.
                return Ok(None);
            }
        }
        if let Some((j, a)) = term {
            let x = (p.row_lower[r].unwrap_or(f64::NEG_INFINITY) - known) / a;
            let y = (p.row_upper[r].unwrap_or(f64::INFINITY) - known) / a;
            lo[j] = lo[j].max(x.min(y));
            hi[j] = hi[j].min(x.max(y));
        }
    }
    for &j in &p.integer_columns {
        lo[j] = lo[j].ceil();
        hi[j] = hi[j].floor();
    }
    for j in 0..n {
        if !fixed[j] {
            if lo[j] > hi[j] {
                return Ok(None);
            }
            solution.values[j] = 0.0_f64.max(lo[j]).min(hi[j]);
        }
    }
    Ok(check(p, &solution).is_ok().then_some(solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem() -> Problem {
        Problem {
            horizon: 8.0,
            assignment_columns: vec![vec![0]],
            time_columns: vec![1],
            initial_order: vec![0],
            objective: vec![0.0, 0.0, 2.0],
            objective_offset: 1.0,
            variable_lower: vec![Some(0.0); 3],
            variable_upper: vec![Some(1.0), Some(8.0), None],
            integer_columns: vec![0],
            row_offsets: vec![0, 2],
            columns: vec![1, 2],
            coefficients: vec![1.0, 1.0],
            row_lower: vec![Some(3.0)],
            row_upper: vec![None],
        }
    }

    #[test]
    fn checks_auxiliary_rows_and_links() {
        let p = problem();
        validate(&p).unwrap();
        let mut s = Solution {
            sequence: vec![0],
            schedule: vec![0.0],
            values: vec![1.0, 0.0, 3.0],
        };
        assert_eq!(check(&p, &s).unwrap(), 7.0);
        s.values[0] = 0.0;
        assert!(check(&p, &s).unwrap_err().contains("assignment"));
        s.values = vec![1.0, 1.0, 3.0];
        assert!(check(&p, &s).unwrap_err().contains("schedule"));
        s.values = vec![1.0, 0.0, 2.9];
        assert!(check(&p, &s).unwrap_err().contains("witness row"));
        let mut budget = Budget::new(3.0, 100, 41);
        let repaired = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &repaired), Ok(7.0));
        let mut impossible = p.clone();
        impossible.variable_upper[2] = Some(1.0);
        assert!(solve(&impossible, None, &mut budget).unwrap().is_none());
    }

    #[test]
    fn constructs_and_checks_a_zero_recourse_witness() {
        let mut p = problem();
        p.row_lower[0] = Some(0.0);
        let mut budget = Budget::new(3.0, 100, 41);
        let solution = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 1.0);
        assert_eq!(solution.values, vec![1.0, 0.0, 0.0]);
    }

    #[test]
    fn rejects_malformed_sparse_layout() {
        let mut p = problem();
        p.row_offsets[1] = 100;
        assert!(validate(&p).is_err());
    }
}
