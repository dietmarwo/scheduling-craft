//! Optimize convex patient costs encoded as separable linear epigraphs.
use super::{check, Budget, Problem, Solution};

#[derive(Clone, Copy)]
enum Column {
    Time(usize),
    Assignment(usize, usize),
    Recourse,
}

#[derive(Default)]
struct Epigraph {
    owner: Option<usize>,
    by_position: Vec<Vec<(f64, f64)>>,
}

enum Profiles {
    Uniform(Vec<(f64, f64)>),
    ByPosition(Vec<Vec<(f64, f64)>>),
}

struct Cost {
    column: usize,
    weight: f64,
    profiles: Profiles,
}

impl Cost {
    fn value_and_slope(&self, position: usize, t: f64) -> (f64, f64) {
        let lines = match &self.profiles {
            Profiles::Uniform(lines) => lines,
            Profiles::ByPosition(lines) => &lines[position],
        };
        lines
            .iter()
            .map(|&(intercept, slope)| (intercept + slope * t, slope))
            .max_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)))
            .unwrap()
    }
}

fn recognize(p: &Problem, budget: &Budget) -> Option<Vec<Vec<Cost>>> {
    let n = p.time_columns.len();
    let mut roles = vec![Column::Recourse; p.objective.len()];
    for (position, &column) in p.time_columns.iter().enumerate() {
        if p.variable_lower[column].is_some_and(|l| l > 0.0)
            || p.variable_upper[column].is_some_and(|u| u < p.horizon)
            || p.objective[column] != 0.0
        {
            return None;
        }
        roles[column] = Column::Time(position);
    }
    for (patient, row) in p.assignment_columns.iter().enumerate() {
        if budget.interrupted() {
            return None;
        }
        for (position, &column) in row.iter().enumerate() {
            if p.variable_lower[column].is_some_and(|l| l > 0.0)
                || p.variable_upper[column].is_some_and(|u| u < 1.0)
                || p.objective[column] != 0.0
            {
                return None;
            }
            roles[column] = Column::Assignment(patient, position);
        }
    }
    if p.integer_columns
        .iter()
        .any(|&column| !matches!(roles[column], Column::Assignment(..)))
    {
        return None;
    }

    // A supported auxiliary has at least one row at each position. Reject
    // incomplete layouts before reserving an n-slot table per auxiliary.
    let auxiliaries = roles
        .iter()
        .filter(|r| matches!(r, Column::Recourse))
        .count();
    if auxiliaries.checked_mul(n)? > p.row_lower.len() {
        return None;
    }
    let mut lower_bounds = p.variable_lower.clone();
    for (row, span) in p.row_offsets.windows(2).enumerate() {
        if budget.interrupted() {
            return None;
        }
        if span[1] - span[0] == 1 {
            let k = span[0];
            let column = p.columns[k];
            let (Some(lower), None) = (p.row_lower[row], p.row_upper[row]) else {
                return None;
            };
            if !matches!(roles[column], Column::Recourse) || p.coefficients[k] <= 0.0 {
                return None;
            }
            let implied = lower / p.coefficients[k];
            if !implied.is_finite() {
                return None;
            }
            lower_bounds[column] = Some(lower_bounds[column].map_or(implied, |l| l.max(implied)));
        }
    }
    let mut epigraphs: Vec<_> = roles.iter().map(|_| Epigraph::default()).collect();
    for (row, span) in p.row_offsets.windows(2).enumerate() {
        if budget.interrupted() {
            return None;
        }
        if span[1] - span[0] == 1 {
            continue;
        }
        let (Some(lower), None) = (p.row_lower[row], p.row_upper[row]) else {
            return None;
        };
        if span[1] - span[0] != 3 {
            return None;
        }
        let mut time = None;
        let mut assignment = None;
        let mut recourse = None;
        for k in span[0]..span[1] {
            let column = p.columns[k];
            let coefficient = p.coefficients[k];
            let existed = match roles[column] {
                Column::Time(position) => time.replace((position, coefficient)).is_some(),
                Column::Assignment(patient, position) => assignment
                    .replace((patient, position, coefficient))
                    .is_some(),
                Column::Recourse => recourse.replace((column, coefficient)).is_some(),
            };
            if existed {
                return None;
            }
        }
        let (position, time_coefficient) = time?;
        let (patient, assignment_position, assignment_coefficient) = assignment?;
        let (column, recourse_coefficient) = recourse?;
        if assignment_position != position || recourse_coefficient <= 0.0 {
            return None;
        }
        // With the indicator inactive, the variable lower bound must
        // already dominate this affine row everywhere on the horizon.
        let intercept = lower / recourse_coefficient;
        let slope = -time_coefficient / recourse_coefficient;
        let active_intercept = (lower - assignment_coefficient) / recourse_coefficient;
        let span_effect = slope * p.horizon;
        let variable_lower = lower_bounds[column]?;
        if ![
            intercept,
            slope,
            active_intercept,
            span_effect,
            active_intercept + span_effect,
        ]
        .iter()
        .all(|x| x.is_finite())
            || intercept + span_effect.max(0.0) > variable_lower
        {
            return None;
        }
        let epi = &mut epigraphs[column];
        match epi.owner {
            None => {
                epi.owner = Some(patient);
                epi.by_position.resize_with(n, Vec::new);
            }
            Some(owner) if owner != patient => return None,
            Some(_) => {}
        }
        epi.by_position[position].push((active_intercept, slope));
    }

    let mut patients: Vec<Vec<Cost>> = (0..n).map(|_| Vec::new()).collect();
    for (column, epi) in epigraphs.into_iter().enumerate() {
        if !matches!(roles[column], Column::Recourse) {
            continue;
        }
        let owner = epi.owner?;
        let weight = p.objective[column];
        let lower = lower_bounds[column]?;
        if weight < 0.0 || p.variable_upper[column].is_some() {
            return None;
        }
        let mut positions = epi.by_position;
        for lines in &mut positions {
            if budget.interrupted() {
                return None;
            }
            lines.push((lower, 0.0));
            lines.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
            lines.dedup();
        }
        let profiles = if positions[1..].iter().all(|lines| lines == &positions[0]) {
            Profiles::Uniform(positions.swap_remove(0))
        } else {
            Profiles::ByPosition(positions)
        };
        patients[owner].push(Cost {
            column,
            weight,
            profiles,
        });
    }
    Some(patients)
}

fn minimum(horizon: f64, right_slope: impl Fn(f64) -> f64, budget: &Budget) -> Option<f64> {
    if budget.interrupted() {
        return None;
    }
    if right_slope(0.0) >= 0.0 {
        return Some(0.0);
    }
    if right_slope(horizon) < 0.0 {
        return Some(horizon);
    }
    // The right derivative increases monotonically. Select the first
    // minimum, including when the cost is flat over an interval.
    let mut lo = 0.0;
    let mut hi = horizon;
    for _ in 0..f64::MANTISSA_DIGITS {
        if budget.interrupted() {
            return None;
        }
        let mid = lo + (hi - lo) / 2.0;
        if mid == lo || mid == hi {
            break;
        }
        if right_slope(mid) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(hi)
}

fn slope(costs: &[Cost], position: usize, t: f64) -> f64 {
    costs
        .iter()
        .map(|c| c.weight * c.value_and_slope(position, t).1)
        .sum()
}

fn independent_order(
    p: &Problem,
    patients: &[Vec<Cost>],
    budget: &Budget,
) -> Option<(Vec<usize>, Vec<f64>)> {
    let mut times = Vec::with_capacity(patients.len());
    let mut first = (0, f64::INFINITY);
    for (patient, costs) in patients.iter().enumerate() {
        let t = minimum(p.horizon, |t| slope(costs, 0, t), budget)?;
        let cost_at = |t| {
            costs
                .iter()
                .map(|c| c.weight * c.value_and_slope(0, t).0)
                .sum::<f64>()
        };
        let penalty = cost_at(0.0) - cost_at(t);
        if !penalty.is_finite() {
            return None;
        }
        if penalty < first.1 {
            first = (patient, penalty);
        }
        times.push(t);
    }

    // Any first patient can take time zero. Sorting everyone else by their
    // individually optimal times imposes no extra cost.
    let mut sequence: Vec<_> = (0..patients.len()).collect();
    times[first.0] = 0.0;
    sequence.sort_unstable_by(|&a, &b| {
        (a != first.0)
            .cmp(&(b != first.0))
            .then_with(|| times[a].total_cmp(&times[b]))
            .then_with(|| a.cmp(&b))
    });
    let schedule = sequence.iter().map(|&patient| times[patient]).collect();
    Some((sequence, schedule))
}

fn isotonic_schedule(
    horizon: f64,
    patients: &[Vec<Cost>],
    sequence: &[usize],
    budget: &Budget,
) -> Option<Vec<f64>> {
    let mut blocks: Vec<(std::ops::Range<usize>, f64)> = Vec::new();
    // Position zero is fixed at zero. The rest are bounded below by zero
    // and can be pooled whenever consecutive block minimizers decrease.
    for position in 1..sequence.len() {
        let mut block = position..position + 1;
        loop {
            let time = minimum(
                horizon,
                |t| {
                    block
                        .clone()
                        .map(|d| slope(&patients[sequence[d]], d, t))
                        .sum()
                },
                budget,
            )?;
            match blocks.last() {
                Some((left, previous)) if *previous > time => {
                    block.start = left.start;
                    blocks.pop();
                }
                _ => {
                    blocks.push((block, time));
                    break;
                }
            }
        }
    }
    let mut schedule = vec![0.0; sequence.len()];
    for (block, time) in blocks {
        schedule[block].fill(time);
    }
    Some(schedule)
}

pub(super) fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Option<(Solution, f64)> {
    let patients = recognize(p, budget)?;
    if !budget.tick() {
        return None;
    }
    let (sequence, schedule) = if patients
        .iter()
        .flatten()
        .all(|cost| matches!(cost.profiles, Profiles::Uniform(_)))
    {
        independent_order(p, &patients, budget)?
    } else {
        let sequence = if let Some(start) =
            start.filter(|s| super::permutation(&s.sequence, patients.len()))
        {
            start.sequence.clone()
        } else if p.initial_order.is_empty() {
            (0..patients.len()).collect()
        } else {
            p.initial_order.clone()
        };
        let schedule = isotonic_schedule(p.horizon, &patients, &sequence, budget)?;
        (sequence, schedule)
    };
    let mut values = vec![0.0; p.objective.len()];
    for (position, &patient) in sequence.iter().enumerate() {
        values[p.assignment_columns[patient][position]] = 1.0;
        values[p.time_columns[position]] = schedule[position];
        for cost in &patients[patient] {
            values[cost.column] = cost.value_and_slope(position, schedule[position]).0;
        }
    }
    let solution = Solution {
        sequence,
        schedule,
        values,
    };
    let objective = check(p, &solution).ok()?;
    Some((solution, objective))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Each patient has a weighted asymmetric deviation cost. The horizon
    // implies an inactive bound of at most zero for either side of the cost.
    fn deviation_problem() -> Problem {
        let mut p = Problem {
            horizon: 10.0,
            assignment_columns: vec![vec![0, 1], vec![2, 3]],
            time_columns: vec![4, 5],
            initial_order: vec![0, 1],
            objective: vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.5, 0.5],
            objective_offset: 2.0,
            variable_lower: vec![Some(0.0); 8],
            variable_upper: vec![
                Some(1.0),
                Some(1.0),
                Some(1.0),
                Some(1.0),
                Some(10.0),
                Some(10.0),
                None,
                None,
            ],
            integer_columns: vec![0, 1, 2, 3],
            row_offsets: vec![0],
            columns: Vec::new(),
            coefficients: Vec::new(),
            row_lower: Vec::new(),
            row_upper: Vec::new(),
        };
        for (patient, target) in [5.0, 3.5].into_iter().enumerate() {
            for position in 0..2 {
                for slope in [2.0, -1.0] {
                    // Permute column order and apply a common row scaling.
                    p.columns.extend([
                        p.time_columns[position],
                        6 + patient,
                        p.assignment_columns[patient][position],
                    ]);
                    p.coefficients.extend([-2.0 * slope, 2.0, -50.0]);
                    p.row_lower.push(Some(-2.0 * slope * target - 50.0));
                    p.row_upper.push(None);
                    p.row_offsets.push(p.columns.len());
                }
            }
        }
        p
    }

    #[test]
    fn improves_checked_start_by_reordering_and_optimizing_times() {
        let p = deviation_problem();
        super::super::validate(&p).unwrap();
        let start = Solution {
            sequence: vec![0, 1],
            schedule: vec![0.0, 3.5],
            values: vec![1.0, 0.0, 0.0, 1.0, 0.0, 3.5, 5.0, 0.0],
        };
        assert_eq!(check(&p, &start), Ok(9.5));
        let mut budget = Budget::new(3.0, 1, 41);
        let s = super::super::solve(&p, Some(&start), &mut budget)
            .unwrap()
            .unwrap();
        assert_eq!(s.sequence, vec![1, 0]);
        assert_eq!(s.schedule[0], 0.0);
        assert!((s.schedule[1] - 5.0).abs() < 1e-12);
        assert!((check(&p, &s).unwrap() - 3.75).abs() < 1e-12);
        assert_eq!(budget.moves(), 1);
        let mut stopped = Budget::new(3.0, 0, 41);
        let s = super::super::solve(&p, Some(&start), &mut stopped)
            .unwrap()
            .unwrap();
        assert_eq!(s.values, start.values);
        let mut construction = Budget::new(3.0, 100, 41).construction();
        let s = super::super::solve(&p, None, &mut construction)
            .unwrap()
            .unwrap();
        assert_eq!(s.sequence, p.initial_order);
        assert_eq!(s.schedule, vec![0.0, 0.0]);
    }

    #[test]
    fn optimizes_position_dependent_costs_in_the_supplied_order() {
        let mut p = deviation_problem();
        // Give patient 1 a different target in position 1, plus a lower
        // bound on the epigraph expressed as a one-column row.
        p.row_lower[6] = Some(-38.0);
        p.coefficients[p.row_offsets[6] + 2] = -22.0;
        p.row_lower[7] = Some(-42.0);
        p.columns.push(7);
        p.coefficients.push(2.0);
        p.row_lower.push(Some(2.0));
        p.row_upper.push(None);
        p.row_offsets.push(p.columns.len());
        let mut budget = Budget::new(3.0, 1, 41);
        let s = super::super::solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(s.sequence, p.initial_order);
        assert!((s.schedule[1] - 3.0).abs() < 1e-12);
        assert!((check(&p, &s).unwrap() - 10.0).abs() < 1e-12);
    }

    #[test]
    fn pools_decreasing_block_minima() {
        let targets = [1.0, 8.0, 2.0, 6.0];
        let patients: Vec<_> = targets
            .iter()
            .map(|&target| {
                vec![Cost {
                    column: 0,
                    weight: 1.0,
                    profiles: Profiles::Uniform(vec![(target, -1.0), (-2.0 * target, 2.0)]),
                }]
            })
            .collect();
        let budget = Budget::new(3.0, 1, 41);
        let schedule = isotonic_schedule(10.0, &patients, &[0, 1, 2, 3], &budget).unwrap();
        for (t, expected) in schedule.iter().zip([0.0, 2.0, 2.0, 6.0]) {
            assert!((t - expected).abs() < 1e-12);
        }
    }

    #[test]
    fn keeps_construction_when_tolerance_makes_scaled_rows_slack() {
        let mut p = deviation_problem();
        for value in p
            .coefficients
            .iter_mut()
            .chain(p.row_lower.iter_mut().flatten())
        {
            *value *= 1e-8;
        }
        let (_, searched) = solve(&p, None, &mut Budget::new(3.0, 100, 41)).unwrap();
        assert!(searched > 2.0);
        let mut budget = Budget::new(3.0, 100, 41);
        let s = super::super::solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &s), Ok(2.0));
    }

    #[test]
    fn falls_back_when_a_row_has_an_upper_bound() {
        let mut p = deviation_problem();
        p.row_upper[2] = Some(100.0);
        let mut budget = Budget::new(3.0, 100, 41);
        assert!(recognize(&p, &budget).is_none());
        let s = super::super::solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(s.sequence, p.initial_order);
        assert_eq!(s.schedule, vec![0.0, 0.0]);
        assert_eq!(check(&p, &s), Ok(11.25));
    }
}
