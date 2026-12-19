// Two-phase simplex for the bounded continuous subproblems in lot sizing.
// The last two rows are the objective and the feasibility objective. The
// last two columns are the artificial variable and the right-hand side.
use super::StartFailure;
use crate::Budget;

const TOLERANCE: f64 = 1e-10;
const PIVOT_LIMIT: usize = 2048;

pub(super) fn solve(
    constraints: Vec<(Vec<f64>, f64)>,
    objective: &[f64],
    optimize: bool,
    budget: &mut Budget,
) -> Result<Vec<f64>, StartFailure> {
    let rows = constraints.len();
    let columns = objective.len();
    budget.decision(24, rows as u64, columns as u64);
    let rhs = columns + 1;
    let auxiliary = columns + rows;
    let mut basic: Vec<_> = (columns..auxiliary).collect();
    let mut nonbasic: Vec<_> = (0..columns).chain([auxiliary]).collect();
    let mut tableau = Vec::with_capacity(rows + 2);
    for (coefficients, bound) in &constraints {
        // Normalize for the pivot tolerance, without changing the feasible set.
        if !bound.is_finite() || coefficients.iter().any(|value| !value.is_finite()) {
            return Err(StartFailure::Numerical);
        }
        let scale = coefficients.iter().fold(0.0_f64, |a, b| a.max(b.abs()));
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let mut row: Vec<_> = coefficients.iter().map(|value| value / scale).collect();
        let bound = *bound / scale;
        if !bound.is_finite() {
            return Err(StartFailure::Numerical);
        }
        row.extend([-1.0, bound]);
        tableau.push(row);
    }
    let scale = objective.iter().fold(1.0_f64, |a, b| a.max(b.abs()));
    if !scale.is_finite() {
        return Err(StartFailure::Numerical);
    }
    tableau.push(
        objective
            .iter()
            .map(|cost| -cost / scale)
            .chain([0.0, 0.0])
            .collect(),
    );
    tableau.push(vec![0.0; rhs + 1]);
    tableau[rows + 1][columns] = 1.0;
    let mut lp = Tableau {
        values: tableau,
        basic: &mut basic,
        nonbasic: &mut nonbasic,
        pivots: [0, 0],
        phase: 0,
        budget,
    };
    let lowest_rhs = (0..rows)
        .min_by(|&i, &j| lp.values[i][rhs].total_cmp(&lp.values[j][rhs]))
        .ok_or(StartFailure::Numerical)?;
    if lp.values[lowest_rhs][rhs] < -TOLERANCE {
        lp.pivot(lowest_rhs, columns)?;
        lp.optimize(rows + 1, None)?;
        if lp.values.iter().flatten().any(|value| !value.is_finite()) {
            return Err(StartFailure::Numerical);
        }
        if lp.values[rows + 1][rhs] < -TOLERANCE {
            return Err(StartFailure::QuantityInfeasible);
        }
        if let Some(row) = lp.basic.iter().position(|&variable| variable == auxiliary) {
            if let Some(column) = (0..=columns)
                .filter(|&column| lp.values[row][column].abs() > TOLERANCE)
                .min_by_key(|&column| lp.nonbasic[column])
            {
                lp.pivot(row, column)?;
            }
        }
    }
    if optimize {
        lp.phase = 1;
        lp.optimize(rows, Some(auxiliary))?;
    }
    let mut solution = vec![0.0; columns];
    for (row, &variable) in lp.basic.iter().enumerate() {
        if variable < columns {
            solution[variable] = lp.values[row][rhs].max(0.0);
        }
    }
    if lp.values.iter().flatten().any(|value| !value.is_finite()) {
        return Err(StartFailure::Numerical);
    }
    Ok(solution)
}

struct Tableau<'a> {
    values: Vec<Vec<f64>>,
    basic: &'a mut [usize],
    nonbasic: &'a mut [usize],
    pivots: [usize; 2],
    phase: usize,
    budget: &'a mut Budget,
}

impl Drop for Tableau<'_> {
    fn drop(&mut self) {
        self.budget
            .decision(25, self.pivots[0] as u64, self.pivots[1] as u64);
    }
}

impl Tableau<'_> {
    fn pivot(&mut self, leaving: usize, entering: usize) -> Result<(), StartFailure> {
        if let Some(reason) = StartFailure::limit(self.budget) {
            return Err(reason);
        }
        if self.pivots.iter().sum::<usize>() == PIVOT_LIMIT {
            return Err(StartFailure::Numerical);
        }
        if !self.budget.tick() {
            return Err(StartFailure::limit(self.budget).unwrap_or(StartFailure::Interrupted));
        }
        self.pivots[self.phase] += 1;
        let (before, rest) = self.values.split_at_mut(leaving);
        let (pivot, after) = rest.split_first_mut().ok_or(StartFailure::Numerical)?;
        let inverse = 1.0 / pivot[entering];
        for row in before.iter_mut().chain(after) {
            let factor = row[entering] * inverse;
            if factor != 0.0 {
                for (value, &source) in row.iter_mut().zip(pivot.iter()) {
                    *value -= source * factor;
                }
                row[entering] = -factor;
            }
        }
        for value in pivot.iter_mut() {
            *value *= inverse;
        }
        pivot[entering] = inverse;
        std::mem::swap(&mut self.basic[leaving], &mut self.nonbasic[entering]);
        Ok(())
    }

    fn optimize(&mut self, objective: usize, excluded: Option<usize>) -> Result<(), StartFailure> {
        let rhs = self.nonbasic.len();
        loop {
            if self.budget.interrupted() {
                return Err(StartFailure::limit(self.budget).unwrap_or(StartFailure::Interrupted));
            }
            // Bland's rule makes degenerate choices deterministic and avoids cycling.
            let entering = self
                .nonbasic
                .iter()
                .enumerate()
                .filter(|&(column, &variable)| {
                    Some(variable) != excluded && self.values[objective][column] < -TOLERANCE
                })
                .min_by_key(|&(_, variable)| variable)
                .map(|(column, _)| column);
            let Some(column) = entering else {
                return Ok(());
            };
            let leaving = (0..self.basic.len())
                .filter(|&row| self.values[row][column] > TOLERANCE)
                .min_by(|&i, &j| {
                    let ratio = |row: usize| self.values[row][rhs] / self.values[row][column];
                    ratio(i)
                        .total_cmp(&ratio(j))
                        .then_with(|| self.basic[i].cmp(&self.basic[j]))
                })
                .ok_or(StartFailure::Numerical)?;
            self.pivot(leaving, column)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplex_cannot_pivot_after_scoped_work_is_spent() {
        let mut budget = Budget::new(60.0, 8, 0);
        let result = budget.within_share(8, |local| {
            solve(vec![(vec![-1.0], -1.0)], &[0.0], true, local)
        });
        assert_eq!(result, Err(StartFailure::WorkLimit));
        assert_eq!(budget.moves(), 1);
        assert!(budget.tick());
    }

    #[test]
    fn feasibility_can_skip_the_holding_cost_pivots() {
        let constraints = vec![(vec![-1.0, -1.0], -1.0), (vec![1.0, 1.0], 1.0)];
        let mut feasible_budget = Budget::new(60.0, 8, 0);
        let mut optimal_budget = Budget::new(60.0, 8, 0);
        let feasible = solve(
            constraints.clone(),
            &[-1.0, 0.0],
            false,
            &mut feasible_budget,
        );
        let optimal = solve(constraints, &[-1.0, 0.0], true, &mut optimal_budget);
        assert_eq!(feasible.unwrap(), vec![1.0, 0.0]);
        assert_eq!(optimal.unwrap(), vec![0.0, 1.0]);
        assert!(feasible_budget.moves() < optimal_budget.moves());
    }
}
