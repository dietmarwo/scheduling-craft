use super::{check, counts, coverage_cost, feasible_row, Budget, Problem, Solution};

const MAX_WINDOW: usize = 3;

struct Pattern {
    shifts: [usize; MAX_WINDOW],
    request: f64,
}

fn patterns(
    p: &Problem,
    solution: &Solution,
    requests: &[Vec<f64>],
    nurse: usize,
    days: &[usize],
    off: usize,
) -> Vec<Pattern> {
    let mut row = solution.assignments[nurse].clone();
    let mut options = Vec::new();
    for mut code in 0..(off + 1).pow(days.len() as u32) {
        let mut shifts = [off; MAX_WINDOW];
        let mut request = 0.;
        for (&day, shift) in days.iter().zip(&mut shifts) {
            *shift = code % (off + 1);
            code /= off + 1;
            row[day] = (*shift != off).then_some(*shift);
            request += requests[day][*shift];
        }
        if feasible_row(p, nurse, &row) {
            options.push(Pattern { shifts, request });
        }
    }
    options
}

pub(super) fn improve(
    p: &Problem,
    requests: &[Vec<Vec<f64>>],
    solution: &mut Solution,
    budget: &mut Budget,
) -> Result<(), String> {
    sweep(p, requests, solution, budget)?;
    let mut state = (budget.seed() ^ 0x9e3779b97f4a7c15).max(1);
    // A neutral transfer may make another nurse eligible for a later repair.
    // Explore equal-cost schedules on a copy and publish only checked improvements.
    let mut candidate = solution.clone();
    let mut best = check(p, solution)?;
    for _ in 0..12 {
        if best == 0. || requests.len() < 3 || budget.stopped() {
            break;
        }
        drift(p, requests, &mut candidate, &mut state, budget);
        sweep(p, requests, &mut candidate, budget)?;
        let value = check(p, &candidate)?;
        if value < best {
            best = value;
            *solution = candidate.clone();
        } else if value > best {
            candidate = solution.clone();
        }
    }
    Ok(())
}

// Exchanging the same days preserves each day's staffing.
fn drift(
    p: &Problem,
    requests: &[Vec<Vec<f64>>],
    solution: &mut Solution,
    state: &mut u64,
    budget: &mut Budget,
) {
    let days = p.coverage.len();
    let nurses = requests.len();
    let off = p.shift_minutes.len();
    let mut index = |n: usize| {
        *state ^= *state >> 12;
        *state ^= *state << 25;
        *state ^= *state >> 27;
        (state.wrapping_mul(0x2545f4914f6cdd1d) >> 32) as usize % n
    };
    for _ in 0..days * nurses.min(32) {
        if !budget.tick() {
            return;
        }
        let i = index(nurses);
        let j = index(nurses);
        if i == j {
            continue;
        }
        let len = 1 + index(days.min(3));
        let start = index(days + 1 - len);
        let span = start..start + len;
        let (i, j) = (i.min(j), i.max(j));
        let (left, right) = solution.assignments.split_at_mut(j);
        let (a, b) = (&mut left[i], &mut right[0]);
        let mut delta = 0.;
        let mut different = false;
        for d in span.clone() {
            let x = a[d].unwrap_or(off);
            let y = b[d].unwrap_or(off);
            different |= x != y;
            delta += requests[i][d][y] - requests[i][d][x] + requests[j][d][x] - requests[j][d][y];
        }
        if different && delta == 0. {
            a[span.clone()].swap_with_slice(&mut b[span.clone()]);
            if !feasible_row(p, i, a) || !feasible_row(p, j, b) {
                a[span.clone()].swap_with_slice(&mut b[span]);
            }
        }
    }
}

fn sweep(
    p: &Problem,
    requests: &[Vec<Vec<f64>>],
    solution: &mut Solution,
    budget: &mut Budget,
) -> Result<(), String> {
    let days = p.coverage.len();
    let off = p.shift_minutes.len();
    let width = (1..=days.min(MAX_WINDOW))
        .rev()
        .find(|&width| (off + 1).pow(width as u32) <= 64)
        .unwrap_or(1);
    let kinds = off + 1;
    let table_size = kinds * kinds;
    let mut staffing = counts(p, solution);
    let mut objective = check(p, solution)?;
    let contiguous: Vec<_> = (0..=days - width)
        .map(|first| std::array::from_fn(|k| first + k))
        .collect::<Vec<[usize; MAX_WINDOW]>>();
    let mut separated = Vec::new();
    if width >= 2 {
        for first in 0..days {
            for second in first + width..days {
                separated.push([first, second, 0]);
            }
        }
    }
    for (neighborhood, width, passes) in [(&contiguous, width, 8), (&separated, 2, 2)] {
        for pass in 0..passes {
            let mut changed = false;
            for window in 0..neighborhood.len() {
                if objective == 0. || !budget.tick() {
                    return Ok(());
                }
                let index = if pass % 2 == 0 {
                    window
                } else {
                    neighborhood.len() - 1 - window
                };
                let selected = &neighborhood[index][..width];
                let staffing_cost: f64 = selected
                    .iter()
                    .map(|&d| {
                        p.coverage[d]
                            .iter()
                            .zip(&staffing[d])
                            .map(|(&c, &n)| coverage_cost(c, n))
                            .sum::<f64>()
                    })
                    .sum();
                if staffing_cost == 0.
                    && !selected.iter().any(|&d| {
                        solution
                            .assignments
                            .iter()
                            .zip(requests)
                            .any(|(row, costs)| costs[d][row[d].unwrap_or(off)] > 0.)
                    })
                {
                    continue;
                }
                let mut options = Vec::new();
                for (nurse, request) in requests.iter().enumerate() {
                    if !budget.tick() {
                        return Ok(());
                    }
                    options.push(patterns(p, solution, request, nurse, selected, off));
                }
                let mut table = vec![0.; width * table_size];
                let mut best = None;
                let mut best_delta = -1e-7;
                for (i, a) in options.iter().enumerate() {
                    for (j, b) in options.iter().enumerate().skip(i + 1) {
                        if !budget.tick() {
                            return Ok(());
                        }
                        let mut previous = staffing_cost;
                        for (k, &d) in selected.iter().enumerate() {
                            let x = solution.assignments[i][d].unwrap_or(off);
                            let y = solution.assignments[j][d].unwrap_or(off);
                            previous += requests[i][d][x] + requests[j][d][y];
                            let mut base = 0.;
                            let mut first_add = [0.; super::MAX_SHIFTS + 1];
                            let mut second_add = first_add;
                            for (s, &c) in p.coverage[d].iter().enumerate() {
                                let n = staffing[d][s] - usize::from(x == s) - usize::from(y == s);
                                base += coverage_cost(c, n);
                                first_add[s] = if n < c.preferred { -c.under } else { c.over };
                                second_add[s] = if n.saturating_add(1) < c.preferred {
                                    -c.under
                                } else {
                                    c.over
                                };
                            }
                            for u in 0..kinds {
                                for v in 0..kinds {
                                    table[k * table_size + u * kinds + v] = base
                                        + first_add[u]
                                        + if u == v { second_add[v] } else { first_add[v] };
                                }
                            }
                        }
                        for x in a {
                            for y in b {
                                let cost = x.request
                                    + y.request
                                    + (0..width)
                                        .map(|k| {
                                            table
                                                [k * table_size + x.shifts[k] * kinds + y.shifts[k]]
                                        })
                                        .sum::<f64>();
                                let delta = cost - previous;
                                if delta < best_delta {
                                    best_delta = delta;
                                    best = Some((i, j, x.shifts, y.shifts));
                                }
                            }
                        }
                    }
                }
                let Some((i, j, x, y)) = best else { continue };
                let mut prior = [[None; MAX_WINDOW]; 2];
                for (k, &d) in selected.iter().enumerate() {
                    prior[0][k] = solution.assignments[i][d];
                    prior[1][k] = solution.assignments[j][d];
                    solution.assignments[i][d] = (x[k] != off).then_some(x[k]);
                    solution.assignments[j][d] = (y[k] != off).then_some(y[k]);
                }
                let value = check(p, solution)?;
                if value < objective {
                    staffing = counts(p, solution);
                    objective = value;
                    budget.record(value);
                    changed = true;
                } else {
                    for (k, &d) in selected.iter().enumerate() {
                        solution.assignments[i][d] = prior[0][k];
                        solution.assignments[j][d] = prior[1][k];
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::shift_roster::{Coverage, Nurse};

    #[test]
    fn two_rows_cooperate_to_move_excess_staffing() {
        let nurse = Nurse {
            max_shifts: vec![1],
            min_minutes: 1,
            max_minutes: 1,
            min_work_run: 1,
            max_work_run: 1,
            min_rest_run: 1,
            max_weekends: 0,
            unavailable: vec![],
        };
        let mut p = Problem {
            shift_minutes: vec![1],
            nurses: vec![nurse.clone(), nurse],
            coverage: [0, 1, 1]
                .into_iter()
                .map(|preferred| {
                    vec![Coverage {
                        preferred,
                        under: 5.,
                        over: 3.,
                    }]
                })
                .collect(),
            forbidden_successions: vec![],
            requests: vec![],
        };
        p.nurses[0].unavailable = vec![2];
        let mut solution = Solution {
            assignments: vec![vec![Some(0), None, None], vec![None, Some(0), None]],
        };
        let original = solution.clone();
        let requests = vec![vec![vec![0.; 2]; 3]; 2];
        improve(&p, &requests, &mut solution, &mut Budget::new(1., 0, 0)).unwrap();
        assert_eq!(solution, original);
        assert_eq!(check(&p, &solution), Ok(8.));

        improve(&p, &requests, &mut solution, &mut Budget::new(1., 1000, 0)).unwrap();
        assert_eq!(check(&p, &solution), Ok(0.));
        assert_eq!(
            solution.assignments,
            vec![vec![None, Some(0), None], vec![None, None, Some(0)]]
        );
    }

    #[test]
    fn neutral_transfer_unlocks_request_repair() {
        let nurse = Nurse {
            max_shifts: vec![1],
            min_minutes: 1,
            max_minutes: 1,
            min_work_run: 1,
            max_work_run: 1,
            min_rest_run: 1,
            max_weekends: 0,
            unavailable: vec![],
        };
        let mut p = Problem {
            shift_minutes: vec![1],
            nurses: vec![nurse.clone(), nurse.clone(), nurse],
            coverage: vec![
                vec![Coverage {
                    preferred: 1,
                    under: 5.,
                    over: 5.
                }];
                3
            ],
            forbidden_successions: vec![],
            requests: vec![super::super::Request {
                nurse: 0,
                day: 0,
                shift: 0,
                want: true,
                penalty: 2.,
            }],
        };
        p.nurses[0].unavailable = vec![2];
        p.nurses[2].unavailable = vec![1];
        let mut solution = Solution {
            assignments: vec![
                vec![None, Some(0), None],
                vec![None, None, Some(0)],
                vec![Some(0), None, None],
            ],
        };
        let mut requests = vec![vec![vec![0.; 2]; 3]; 3];
        requests[0][0][1] = 2.;
        sweep(&p, &requests, &mut solution, &mut Budget::new(1., 1000, 0)).unwrap();
        assert_eq!(check(&p, &solution), Ok(2.));

        let mut repeated = solution.clone();
        let mut cap = Budget::new(1., 1, 0);
        improve(&p, &requests, &mut solution, &mut cap).unwrap();
        assert_eq!(cap.moves(), 1);
        assert_eq!(solution, repeated);

        let mut budget = Budget::new(1., 1000, 0);
        let mut replay = Budget::new(1., 1000, 0);
        improve(&p, &requests, &mut solution, &mut budget).unwrap();
        improve(&p, &requests, &mut repeated, &mut replay).unwrap();
        assert_eq!(check(&p, &solution), Ok(0.));
        assert_eq!(solution, repeated);
        assert_eq!(budget.moves(), replay.moves());
        assert_eq!(budget.trace_hash(), replay.trace_hash());
    }
}
