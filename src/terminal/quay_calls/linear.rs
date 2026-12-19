// The root uses two-phase simplex. Adding a disjunction preserves dual
// feasibility, so child nodes restore primal feasibility with dual simplex.
use crate::Budget;

const EPS: f64 = 1e-10;
const PIVOT_LIMIT: usize = 4096;

pub(super) type Row = (Vec<(usize, f64)>, f64);

#[derive(Clone)]
pub(super) struct Tableau {
    rows: Vec<Vec<f64>>,
    objective: Vec<f64>,
    basic: Vec<usize>,
    nonbasic: Vec<usize>,
    columns: usize,
    next_slack: usize,
}

impl Tableau {
    pub(super) fn new(constraints: Vec<Row>, objective: &[f64], budget: &Budget) -> Option<Self> {
        let columns = objective.len();
        let auxiliary = columns;
        let mut result = Self {
            rows: constraints
                .iter()
                .map(|(terms, bound)| {
                    let mut row = vec![0.; columns + 2];
                    for &(variable, coefficient) in terms {
                        row[variable] += coefficient;
                    }
                    row[columns] = -1.;
                    row[columns + 1] = *bound;
                    row
                })
                .collect(),
            objective: objective.iter().map(|x| -*x).chain([0., 0.]).collect(),
            basic: (columns + 1..columns + 1 + constraints.len()).collect(),
            nonbasic: (0..=columns).collect(),
            columns,
            next_slack: columns + 1 + constraints.len(),
        };
        let rhs = columns + 1;
        let lowest = (0..result.rows.len())
            .min_by(|&a, &b| result.rows[a][rhs].total_cmp(&result.rows[b][rhs]))?;
        if result.rows[lowest][rhs] < -EPS {
            let mut phase = vec![0.; rhs + 1];
            phase[columns] = 1.;
            result.pivot(lowest, columns, Some(&mut phase));
            result.primal(Some(&mut phase), budget)?;
            if phase[rhs] < -EPS {
                return None;
            }
            if let Some(row) = result.basic.iter().position(|&v| v == auxiliary) {
                // A redundant equality may leave the artificial variable basic.
                if let Some(column) = (0..=columns)
                    .filter(|&i| result.rows[row][i].abs() > EPS)
                    .min_by_key(|&i| result.nonbasic[i])
                {
                    result.pivot(row, column, None);
                } else {
                    result.rows.swap_remove(row);
                    result.basic.swap_remove(row);
                    result.primal(None, budget)?;
                    return Some(result);
                }
            }
        }
        let artificial = result.nonbasic.iter().position(|&v| v == auxiliary)?;
        result.nonbasic.swap_remove(artificial);
        // Move the replacement column into the slot before truncation, leaving RHS last.
        result.objective.swap(artificial, result.nonbasic.len());
        result.objective.remove(result.nonbasic.len());
        for row in &mut result.rows {
            row.swap(artificial, result.nonbasic.len());
            row.remove(result.nonbasic.len());
        }
        result.primal(None, budget)?;
        Some(result)
    }

    fn pivot(&mut self, leaving: usize, entering: usize, phase: Option<&mut Vec<f64>>) {
        let (before, rest) = self.rows.split_at_mut(leaving);
        let (pivot, after) = rest.split_first_mut().unwrap();
        let inverse = 1. / pivot[entering];
        for row in before
            .iter_mut()
            .chain(after)
            .chain([&mut self.objective])
            .chain(phase)
        {
            let factor = row[entering] * inverse;
            if factor != 0. {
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
    }

    fn primal(&mut self, mut phase: Option<&mut Vec<f64>>, budget: &Budget) -> Option<()> {
        let rhs = self.nonbasic.len();
        for pivot in 0..PIVOT_LIMIT {
            if pivot.is_multiple_of(16) && budget.interrupted() {
                return None;
            }
            let objective = phase.as_deref().unwrap_or(&self.objective);
            let candidate = (0..rhs).filter(|&i| objective[i] < -EPS).min_by(|&a, &b| {
                objective[a]
                    .total_cmp(&objective[b])
                    .then_with(|| self.nonbasic[a].cmp(&self.nonbasic[b]))
            });
            let Some(column) = candidate else {
                return Some(());
            };
            let row = (0..self.basic.len())
                .filter(|&i| self.rows[i][column] > EPS)
                .min_by(|&a, &b| {
                    let ratio = |i: usize| self.rows[i][rhs].max(0.) / self.rows[i][column];
                    ratio(a)
                        .total_cmp(&ratio(b))
                        .then_with(|| self.basic[a].cmp(&self.basic[b]))
                })?;
            self.pivot(row, column, phase.as_deref_mut());
        }
        None
    }

    pub(super) fn constrain(
        &mut self,
        (terms, bound): &Row,
        cutoff: f64,
        budget: &Budget,
    ) -> Option<()> {
        let rhs = self.nonbasic.len();
        let mut row = vec![0.; rhs + 1];
        row[rhs] = *bound;
        for &(variable, coefficient) in terms {
            if let Some(column) = self.nonbasic.iter().position(|&v| v == variable) {
                row[column] += coefficient;
            } else if let Some(index) = self.basic.iter().position(|&v| v == variable) {
                for (value, &source) in row.iter_mut().zip(&self.rows[index]) {
                    *value -= coefficient * source;
                }
            }
        }
        self.rows.push(row);
        self.basic.push(self.next_slack);
        self.next_slack += 1;
        for pivot in 0..PIVOT_LIMIT {
            if self.objective[rhs] <= cutoff || (pivot.is_multiple_of(16) && budget.interrupted()) {
                return None;
            }
            let leaving = (0..self.basic.len())
                .filter(|&i| self.rows[i][rhs] < -EPS)
                .min_by(|&a, &b| {
                    self.rows[a][rhs]
                        .total_cmp(&self.rows[b][rhs])
                        .then_with(|| self.basic[a].cmp(&self.basic[b]))
                });
            let Some(index) = leaving else {
                return Some(());
            };
            let column = (0..rhs)
                .filter(|&i| self.rows[index][i] < -EPS)
                .min_by(|&a, &b| {
                    let ratio = |i: usize| self.objective[i].max(0.) / -self.rows[index][i];
                    ratio(a)
                        .total_cmp(&ratio(b))
                        .then_with(|| self.nonbasic[a].cmp(&self.nonbasic[b]))
                })?;
            self.pivot(index, column, None);
        }
        None
    }

    pub(super) fn memory_at_depth(&self, depth: usize) -> usize {
        let row =
            std::mem::size_of::<Vec<f64>>() + self.objective.len() * std::mem::size_of::<f64>();
        (self.rows.len() + depth + 1) * (row + std::mem::size_of::<usize>())
            + self.nonbasic.len() * std::mem::size_of::<usize>()
    }

    pub(super) fn bound(&self) -> f64 {
        self.objective[self.nonbasic.len()]
    }

    pub(super) fn values(&self) -> Vec<f64> {
        let mut values = vec![0.; self.columns];
        for (row, &variable) in self.rows.iter().zip(&self.basic) {
            if variable < self.columns {
                values[variable] = row[self.nonbasic.len()].max(0.);
            }
        }
        values
    }
}
