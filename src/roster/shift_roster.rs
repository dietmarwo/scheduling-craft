use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[cfg(feature = "shift-search")]
mod patterns;
#[cfg(feature = "shift-search")]
mod windows;

const MAX_SHIFTS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nurse {
    pub max_shifts: Vec<usize>,
    pub min_minutes: u64,
    pub max_minutes: u64,
    pub min_work_run: usize,
    pub max_work_run: usize,
    pub min_rest_run: usize,
    pub max_weekends: usize,
    #[serde(default)]
    pub unavailable: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub nurse: usize,
    pub day: usize,
    pub shift: usize,
    pub want: bool,
    pub penalty: f64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Coverage {
    pub preferred: usize,
    pub under: f64,
    pub over: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub shift_minutes: Vec<u32>,
    pub nurses: Vec<Nurse>,
    /// Indexed by day and shift. Day zero is Monday.
    pub coverage: Vec<Vec<Coverage>>,
    #[serde(default)]
    pub forbidden_successions: Vec<[usize; 2]>,
    #[serde(default)]
    pub requests: Vec<Request>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Indexed by nurse and day. Null means off.
    pub assignments: Vec<Vec<Option<usize>>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let shifts = p.shift_minutes.len();
    let days = p.coverage.len();
    if !(1..=MAX_SHIFTS).contains(&shifts)
        || !(1..=366).contains(&days)
        || p.nurses.is_empty()
        || p.nurses.len().saturating_mul(days * shifts) > 2_000_000
        || p.shift_minutes.contains(&0)
    {
        return Err("invalid dimensions or shift duration".into());
    }
    let cost_ok = |x: f64| (0.0..=1e100).contains(&x);
    if p.coverage
        .iter()
        .any(|row| row.len() != shifts || row.iter().any(|c| !cost_ok(c.under) || !cost_ok(c.over)))
        || p.forbidden_successions
            .iter()
            .any(|&[a, b]| a >= shifts || b >= shifts)
        || p.requests.iter().any(|r| {
            r.nurse >= p.nurses.len() || r.day >= days || r.shift >= shifts || !cost_ok(r.penalty)
        })
    {
        return Err("invalid coverage, forbidden succession or request".into());
    }
    for (i, n) in p.nurses.iter().enumerate() {
        if n.max_shifts.len() != shifts
            || n.min_minutes > n.max_minutes
            || n.min_work_run > n.max_work_run
            || n.unavailable.iter().any(|&d| d >= days)
        {
            return Err(format!("invalid bounds or unavailable day for nurse {i}"));
        }
    }
    Ok(())
}

fn coverage_cost(requirement: Coverage, count: usize) -> f64 {
    requirement.under * requirement.preferred.saturating_sub(count) as f64
        + requirement.over * count.saturating_sub(requirement.preferred) as f64
}

fn feasible_row(p: &Problem, i: usize, row: &[Option<usize>]) -> bool {
    let n = &p.nurses[i];
    let days = p.coverage.len();
    if row.len() != days || row.iter().flatten().any(|&s| s >= p.shift_minutes.len()) {
        return false;
    }
    if n.unavailable.iter().any(|&d| row[d].is_some()) {
        return false;
    }
    let mut minutes = 0;
    let mut counts = [0; MAX_SHIFTS];
    for &shift in row.iter().flatten() {
        minutes += u64::from(p.shift_minutes[shift]);
        counts[shift] += 1;
    }
    if !(n.min_minutes..=n.max_minutes).contains(&minutes)
        || counts
            .iter()
            .zip(&n.max_shifts)
            .any(|(count, cap)| count > cap)
        || row.windows(2).any(|w| match (w[0], w[1]) {
            (Some(a), Some(b)) => p.forbidden_successions.contains(&[a, b]),
            _ => false,
        })
    {
        return false;
    }
    let weekends = row
        .chunks_exact(7)
        .filter(|w| w[5].is_some() || w[6].is_some())
        .count();
    if weekends > n.max_weekends {
        return false;
    }
    let mut start = 0;
    while start < days {
        let works = row[start].is_some();
        let end = start
            + row[start..]
                .iter()
                .take_while(|s| s.is_some() == works)
                .count();
        let minimum = if works {
            n.min_work_run
        } else {
            n.min_rest_run
        };
        if (works && end - start > n.max_work_run)
            || (start > 0 && end < days && end - start < minimum)
        {
            return false;
        }
        start = end;
    }
    true
}

fn counts(p: &Problem, s: &Solution) -> Vec<Vec<usize>> {
    let mut result = vec![vec![0; p.shift_minutes.len()]; p.coverage.len()];
    for row in &s.assignments {
        adjust(&mut result, row, true);
    }
    result
}

fn adjust(counts: &mut [Vec<usize>], row: &[Option<usize>], insert: bool) {
    for (d, s) in row.iter().enumerate() {
        if let Some(s) = s {
            if insert {
                counts[d][*s] += 1;
            } else {
                counts[d][*s] -= 1;
            }
        }
    }
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.assignments.len() != p.nurses.len() {
        return Err("every nurse must have a row".into());
    }
    for (i, row) in s.assignments.iter().enumerate() {
        if !feasible_row(p, i, row) {
            return Err(format!("nurse {i} violates a shift or contract constraint"));
        }
    }
    let request_cost: f64 = p
        .requests
        .iter()
        .filter(|r| (s.assignments[r.nurse][r.day] == Some(r.shift)) != r.want)
        .map(|r| r.penalty)
        .sum();
    let staffing_cost: f64 = p
        .coverage
        .iter()
        .zip(counts(p, s))
        .flat_map(|(row, count)| row.iter().zip(count).map(|(&r, c)| coverage_cost(r, c)))
        .sum();
    Ok(request_cost + staffing_cost)
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct State {
    counts: [u16; MAX_SHIFTS],
    minutes: u64,
    weekends: usize,
    last: usize,
    run: usize,
    first_run: bool,
}

#[derive(Clone, Copy)]
struct Label {
    state: State,
    cost: f64,
    rank: f64,
    parent: usize,
}

fn price(
    p: &Problem,
    i: usize,
    costs: &[Vec<f64>],
    width: usize,
    pace: f64,
    budget: &mut Budget,
) -> Option<Vec<Option<usize>>> {
    let days = p.coverage.len();
    let off = p.shift_minutes.len();
    let n = &p.nurses[i];
    let mut unavailable = vec![false; days];
    for &d in &n.unavailable {
        unavailable[d] = true;
    }
    let max_duration = n
        .max_shifts
        .iter()
        .zip(&p.shift_minutes)
        .filter(|(c, _)| **c > 0)
        .map(|(_, &m)| u64::from(m))
        .max()
        .unwrap_or(0);
    let mut future_capacity = vec![0; days + 1];
    let mut available_run = vec![0; days + 1];
    let mut next_absence = vec![days; days + 1];
    for day in (0..days).rev() {
        future_capacity[day] =
            future_capacity[day + 1] + if unavailable[day] { 0 } else { max_duration };
        if unavailable[day] {
            next_absence[day] = day;
        } else {
            available_run[day] = 1 + available_run[day + 1];
            next_absence[day] = next_absence[day + 1];
        }
    }
    if future_capacity[0] < n.min_minutes {
        return None;
    }
    let penalty_scale = costs
        .iter()
        .flat_map(|c| c.iter())
        .map(|x| x.abs().min(5000.))
        .sum::<f64>()
        / (days * (off + 1)) as f64
        + 1.;
    let state = State {
        counts: [0; MAX_SHIFTS],
        minutes: 0,
        weekends: 0,
        last: off,
        run: 0,
        first_run: true,
    };
    let mut layers = vec![vec![Label {
        state,
        cost: 0.,
        rank: 0.,
        parent: 0,
    }]];
    let mut candidates = Vec::new();
    let mut seen = HashSet::new();
    let mut groups = HashMap::new();
    for day in 0..days {
        if !budget.tick() {
            return None;
        }
        let previous = layers.last()?;
        candidates.clear();
        let progress = (day + 1) as f64 / days as f64;
        for (parent, label) in previous.iter().enumerate() {
            for (shift, &cost) in costs[day].iter().enumerate() {
                let working = shift != off;
                let worked = label.state.last != off;
                let mut state = label.state;
                if working != worked {
                    let minimum = if worked {
                        n.min_work_run
                    } else {
                        n.min_rest_run
                    };
                    if !state.first_run && state.run < minimum {
                        continue;
                    }
                    state.first_run = day == 0;
                    state.run = 0;
                }
                state.run += 1;
                if working {
                    if unavailable[day]
                        || state.run > n.max_work_run
                        || usize::from(state.counts[shift]) >= n.max_shifts[shift]
                        || (worked && p.forbidden_successions.contains(&[state.last, shift]))
                    {
                        continue;
                    }
                    state.minutes += u64::from(p.shift_minutes[shift]);
                    state.counts[shift] += 1;
                    let weekend = day / 7 < days / 7 && (day % 7 == 5 || (day % 7 == 6 && !worked));
                    state.weekends += usize::from(weekend);
                    if !state.first_run && state.run < n.min_work_run {
                        let required = n.min_work_run.saturating_sub(state.run);
                        if next_absence[day + 1] < days && available_run[day + 1] < required {
                            continue;
                        }
                        let end = day.saturating_add(required).min(days - 1);
                        let new_weekends = (day + 1..=end)
                            .filter(|&d| d / 7 < days / 7 && d % 7 == 5)
                            .count();
                        if state.weekends.saturating_add(new_weekends) > n.max_weekends {
                            continue;
                        }
                    }
                }
                state.last = shift;
                if state.weekends > n.max_weekends
                    || state.minutes > n.max_minutes
                    || state.minutes + future_capacity[day + 1] < n.min_minutes
                {
                    continue;
                }
                let gradual_min = n.min_minutes as f64 * progress * pace;
                let ahead = (state.minutes as f64 - n.max_minutes as f64 * progress).max(0.);
                let behind = (gradual_min - state.minutes as f64).max(0.);
                let rank_adjustment = if day + 1 == days {
                    0.
                } else {
                    let weekend_ahead =
                        (state.weekends as f64 - n.max_weekends as f64 * progress).max(0.);
                    let shift_ahead: f64 = state
                        .counts
                        .iter()
                        .zip(&n.max_shifts)
                        .map(|(&count, &limit)| {
                            (f64::from(count) - limit as f64 * progress).max(0.)
                        })
                        .sum();
                    ((ahead + behind) / max_duration.max(1) as f64
                        + 2. * weekend_ahead
                        + 0.5 * shift_ahead)
                        * penalty_scale
                };
                let cost = label.cost + cost;
                candidates.push(Label {
                    state,
                    cost,
                    rank: cost + rank_adjustment,
                    parent,
                });
            }
        }
        candidates.sort_unstable_by(|a, b| {
            a.rank
                .total_cmp(&b.rank)
                .then_with(|| a.cost.total_cmp(&b.cost))
                .then_with(|| a.parent.cmp(&b.parent))
                .then_with(|| a.state.last.cmp(&b.state.last))
        });
        seen.clear();
        groups.clear();
        let layer: Vec<_> = candidates
            .iter()
            .filter(|label| seen.insert(label.state))
            .filter(|label| {
                if day + 1 == days {
                    return true;
                }
                let s = label.state;
                let key = (
                    s.last,
                    s.run,
                    s.weekends,
                    s.minutes / (5 * max_duration.max(1)),
                );
                let count = groups.entry(key).or_insert(0);
                *count += 1;
                *count <= 4
            })
            .take(width)
            .copied()
            .collect();
        if layer.is_empty() {
            return None;
        }
        layers.push(layer);
    }
    let mut row = vec![None; days];
    let mut index = 0;
    for day in (0..days).rev() {
        let label = layers[day + 1][index];
        row[day] = (label.state.last != off).then_some(label.state.last);
        index = label.parent;
    }
    Some(row)
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let days = p.coverage.len();
    let shifts = p.shift_minutes.len();
    let mut request_costs = vec![vec![vec![0.; shifts + 1]; days]; p.nurses.len()];
    for r in &p.requests {
        for (s, cost) in request_costs[r.nurse][r.day].iter_mut().enumerate() {
            if (s == r.shift) != r.want {
                *cost += r.penalty;
            }
        }
    }
    let mut schedule = start.cloned().unwrap_or_else(|| Solution {
        assignments: vec![vec![None; days]; p.nurses.len()],
    });
    let mut staffing = counts(p, &schedule);
    let mut best = start.cloned();
    for pass in 0..8 {
        let mut changed = false;
        for step in 0..p.nurses.len() {
            if budget.stopped() {
                return Ok(best);
            }
            let i =
                (step + pass + (budget.seed() % p.nurses.len() as u64) as usize) % p.nurses.len();
            let row = &schedule.assignments[i];
            adjust(&mut staffing, row, false);
            let mut costs = request_costs[i].clone();
            for d in 0..days {
                for (s, &count) in staffing[d].iter().enumerate() {
                    let req = p.coverage[d][s];
                    costs[d][s] += if count < req.preferred {
                        -req.under
                    } else {
                        req.over
                    };
                }
            }
            let score = |assignments: &[Option<usize>]| -> f64 {
                assignments
                    .iter()
                    .enumerate()
                    .map(|(d, s)| costs[d][s.unwrap_or(shifts)])
                    .sum()
            };
            let current = feasible_row(p, i, row);
            let new = [(48, 1.05), (128, 1.25), (256, 1.65)]
                .into_iter()
                .find_map(|(width, pace)| price(p, i, &costs, width, pace, budget));
            if let Some(new) = new {
                debug_assert!(feasible_row(p, i, &new));
                if !current || score(&new) < score(row) - 1e-7 {
                    schedule.assignments[i] = new;
                    changed = true;
                }
            } else if !current {
                #[cfg(feature = "shift-search")]
                if !budget.construct_only() && !budget.stopped() {
                    return Ok(patterns::improve(p, &request_costs, best.as_ref(), budget).or(best));
                }
                return Ok(best);
            }
            adjust(&mut staffing, &schedule.assignments[i], true);
        }
        let value = check(p, &schedule)?;
        budget.record(value);
        best = Some(schedule.clone());
        if budget.construct_only() || !changed {
            break;
        }
        if exchange(p, &request_costs, &mut schedule, budget) {
            staffing = counts(p, &schedule);
            budget.record(check(p, &schedule)?);
            best = Some(schedule.clone());
        }
    }
    #[cfg(feature = "shift-search")]
    if !budget.construct_only() && !budget.stopped() {
        best = patterns::improve(p, &request_costs, best.as_ref(), budget).or(best);
        if let Some(incumbent) = &mut best {
            windows::improve(p, &request_costs, incumbent, budget)?;
        }
    }
    Ok(best)
}

/// Same-day segments conserve the entire coverage vector.
fn exchange(
    p: &Problem,
    requests: &[Vec<Vec<f64>>],
    solution: &mut Solution,
    budget: &mut Budget,
) -> bool {
    let days = p.coverage.len();
    let off = p.shift_minutes.len();
    let mut changed = false;
    for i in 0..p.nurses.len() {
        for j in i + 1..p.nurses.len() {
            for len in [1, 3, 7] {
                if len > days {
                    continue;
                }
                for start in (0..=days - len).step_by(len) {
                    if !budget.tick() {
                        return changed;
                    }
                    let (left, right) = solution.assignments.split_at_mut(j);
                    let (a, b) = (&mut left[i], &mut right[0]);
                    let block = start..start + len;
                    let delta: f64 = block
                        .clone()
                        .map(|d| {
                            let (x, y) = (a[d].unwrap_or(off), b[d].unwrap_or(off));
                            requests[i][d][y] - requests[i][d][x] + requests[j][d][x]
                                - requests[j][d][y]
                        })
                        .sum();
                    if delta < -1e-7 {
                        a[block.clone()].swap_with_slice(&mut b[block.clone()]);
                        if feasible_row(p, i, a) && feasible_row(p, j, b) {
                            changed = true;
                        } else {
                            a[block.clone()].swap_with_slice(&mut b[block]);
                        }
                    }
                }
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(days: usize) -> Problem {
        let nurse = Nurse {
            max_shifts: vec![4, 6],
            min_minutes: 0,
            max_minutes: 60,
            min_work_run: 2,
            max_work_run: 4,
            min_rest_run: 2,
            max_weekends: 1,
            unavailable: vec![3],
        };
        Problem {
            shift_minutes: vec![5, 7],
            nurses: vec![nurse.clone(), nurse],
            coverage: vec![
                vec![
                    Coverage {
                        preferred: 1,
                        under: 7.,
                        over: 2.
                    },
                    Coverage {
                        preferred: 1,
                        under: 3.,
                        over: 11.
                    },
                ];
                days
            ],
            forbidden_successions: vec![[1, 0]],
            requests: vec![
                Request {
                    nurse: 0,
                    day: 4,
                    shift: 1,
                    want: true,
                    penalty: 31.,
                },
                Request {
                    nurse: 1,
                    day: 6,
                    shift: 0,
                    want: false,
                    penalty: 17.,
                },
            ],
        }
    }

    fn reference(p: &Problem, s: &Solution) -> Option<f64> {
        for (row, n) in s.assignments.iter().zip(&p.nurses) {
            let works = |d: usize| row[d].is_some();
            let minutes: u64 = row
                .iter()
                .flatten()
                .map(|&shift| u64::from(p.shift_minutes[shift]))
                .sum();
            if minutes < n.min_minutes
                || minutes > n.max_minutes
                || n.unavailable.iter().any(|&d| works(d))
                || row
                    .windows(n.max_work_run + 1)
                    .any(|w| w.iter().all(Option::is_some))
                || row.windows(2).any(|w| w == [Some(1), Some(0)])
                || row
                    .iter()
                    .enumerate()
                    .filter(|&(d, _)| d % 7 == 5 && (works(d) || works(d + 1)))
                    .count()
                    > n.max_weekends
            {
                return None;
            }
            for (i, maximum) in n.max_shifts.iter().enumerate() {
                if row.iter().filter(|&&s| s == Some(i)).count() > *maximum {
                    return None;
                }
            }
            for (inside, min) in [(true, n.min_work_run), (false, n.min_rest_run)] {
                for length in 1..min {
                    if row.windows(length + 2).any(|w| {
                        w[0].is_some() != inside
                            && w[length + 1].is_some() != inside
                            && w[1..=length].iter().all(|s| s.is_some() == inside)
                    }) {
                        return None;
                    }
                }
            }
        }
        let mut cost: f64 = p
            .requests
            .iter()
            .map(|r| {
                if (s.assignments[r.nurse][r.day] == Some(r.shift)) == r.want {
                    0.
                } else {
                    r.penalty
                }
            })
            .sum();
        for (day, requirements) in p.coverage.iter().enumerate() {
            for (shift, req) in requirements.iter().enumerate() {
                let actual = s
                    .assignments
                    .iter()
                    .filter(|n| n[day] == Some(shift))
                    .count();
                let deviation = actual as i64 - req.preferred as i64;
                cost += if deviation < 0 {
                    -deviation as f64 * req.under
                } else {
                    deviation as f64 * req.over
                };
            }
        }
        Some(cost)
    }

    fn decode(mut value: usize, days: usize) -> Vec<Option<usize>> {
        (0..days)
            .map(|_| {
                let digit = value % 3;
                value /= 3;
                digit.checked_sub(1)
            })
            .collect()
    }

    #[test]
    fn independent_windows_and_single_shift_deltas() {
        let p = problem(7);
        for encoded in 0..3usize.pow(7) {
            let mut solution = Solution {
                assignments: vec![
                    decode(encoded, 7),
                    vec![Some(0), Some(0), None, None, Some(1), Some(1), None],
                ],
            };
            let actual = check(&p, &solution).ok();
            assert_eq!(actual, reference(&p, &solution));
            let Some(old_cost) = actual else { continue };
            let day = encoded % 7;
            let old = solution.assignments[0][day];
            let new = match old {
                None => Some(0),
                Some(0) => Some(1),
                _ => None,
            };
            let mut staffing = counts(&p, &solution);
            solution.assignments[0][day] = new;
            if let Ok(value) = check(&p, &solution) {
                let mut delta = 0.;
                for (s, increment) in [(old, false), (new, true)] {
                    if let Some(s) = s {
                        let count = &mut staffing[day][s];
                        let before = coverage_cost(p.coverage[day][s], *count);
                        if increment {
                            *count += 1;
                        } else {
                            *count -= 1;
                        }
                        delta += coverage_cost(p.coverage[day][s], *count) - before;
                    }
                }
                for r in p.requests.iter().filter(|r| r.nurse == 0 && r.day == day) {
                    delta += r.penalty
                        * (i32::from((new == Some(r.shift)) != r.want)
                            - i32::from((old == Some(r.shift)) != r.want))
                            as f64;
                }
                assert_eq!(value, old_cost + delta);
            }
        }
    }

    #[test]
    fn changed_week_boundaries() {
        let mut p = problem(14);
        for n in &mut p.nurses {
            n.max_minutes = 100;
            n.max_shifts = vec![14; 2];
            n.max_weekends = 2;
        }
        let mut comparisons = 0;
        for encoded in 0..3usize.pow(7) {
            let mut row = vec![Some(0), Some(0), None, None, Some(1), Some(1), None];
            row.extend(decode(encoded, 7));
            let mut solution = Solution {
                assignments: vec![row, vec![None; 14]],
            };
            assert_eq!(check(&p, &solution).ok(), reference(&p, &solution));
            solution.assignments[0][..7].copy_from_slice(&[
                None,
                None,
                None,
                None,
                None,
                Some(0),
                Some(0),
            ]);
            assert_eq!(check(&p, &solution).ok(), reference(&p, &solution));
            comparisons += 1;
        }
        assert!(comparisons >= 100);
    }

    #[cfg(feature = "shift-search")]
    #[test]
    fn complete_patterns_exchange_work_across_disjoint_days() {
        let nurse = Nurse {
            max_shifts: vec![1],
            min_minutes: 1,
            max_minutes: 1,
            min_work_run: 1,
            max_work_run: 1,
            min_rest_run: 1,
            max_weekends: 0,
            unavailable: vec![1, 2],
        };
        let p = Problem {
            shift_minutes: vec![1],
            nurses: vec![nurse.clone(), nurse],
            coverage: [1, 0, 0, 1]
                .into_iter()
                .map(|preferred| {
                    vec![Coverage {
                        preferred,
                        under: 20.,
                        over: 20.,
                    }]
                })
                .collect(),
            forbidden_successions: vec![],
            requests: vec![
                Request {
                    nurse: 0,
                    day: 3,
                    shift: 0,
                    want: true,
                    penalty: 3.,
                },
                Request {
                    nurse: 1,
                    day: 0,
                    shift: 0,
                    want: true,
                    penalty: 4.,
                },
            ],
        };
        let initial = Solution {
            assignments: vec![
                vec![Some(0), None, None, None],
                vec![None, None, None, Some(0)],
            ],
        };
        assert_eq!(check(&p, &initial), Ok(7.));
        let mut construction = Budget::new(1., 1000, 0).construction();
        assert_eq!(
            solve(&p, Some(&initial), &mut construction).unwrap(),
            Some(initial.clone())
        );
        let mut search = Budget::new(1., 1000, 0);
        let result = solve(&p, Some(&initial), &mut search).unwrap().unwrap();
        assert_eq!(check(&p, &result), Ok(0.));
    }

    #[test]
    fn solves_with_unavailability_and_rejects_missing_day() {
        let mut p = problem(14);
        p.nurses[0].min_minutes = 20;
        p.nurses[1].min_minutes = 25;
        p.nurses[0].unavailable = vec![3, 7, 10];
        assert!(validate(&p).is_ok());
        let mut solution = solve(&p, None, &mut Budget::new(1., 100_000, 1))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &solution).ok(), reference(&p, &solution));
        solution.assignments[0].pop();
        assert!(check(&p, &solution).is_err());
        p.nurses[0].max_shifts.clear();
        assert!(validate(&p).is_err());
    }
}
