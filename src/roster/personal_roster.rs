#[cfg(feature = "personal-search")]
mod coordinated;
#[cfg(feature = "personal-search")]
mod repair;

use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bound {
    pub value: usize,
    /// Null makes the bound hard.
    pub penalty: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Rule {
    TotalShifts {
        /// A null entry denotes days off.
        shifts: Vec<Option<usize>>,
        minimum: Option<Bound>,
        maximum: Option<Bound>,
    },
    ShiftRun {
        shifts: Vec<Option<usize>>,
        minimum: Option<Bound>,
        maximum: Option<Bound>,
        #[serde(default)]
        short_per_unit: bool,
    },
    TotalWeekends {
        minimum: Option<Bound>,
        maximum: Option<Bound>,
    },
    WeekendRun {
        minimum: Option<Bound>,
        maximum: Option<Bound>,
        #[serde(default)]
        short_per_unit: bool,
    },
    IdenticalWeekend {
        penalty: Option<f64>,
    },
    ForbiddenPattern {
        shifts: Vec<Option<usize>>,
        penalty: Option<f64>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preference {
    pub day: usize,
    pub shifts: Vec<Option<usize>>,
    pub want: bool,
    pub penalty: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nurse {
    pub skills: Vec<usize>,
    #[serde(default)]
    pub preferences: Vec<Preference>,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coverage {
    Penalized,
    Minimum,
    Exact,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub shift_count: usize,
    pub skill_count: usize,
    pub nurses: Vec<Nurse>,
    /// Indexed by day, shift and skill.
    pub demand: Vec<Vec<Vec<usize>>>,
    /// Each record lists the day indices of a weekend in ascending order.
    #[serde(default)]
    pub weekends: Vec<Vec<usize>>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    pub skill_mismatch_penalty: Option<f64>,
    pub demand_penalty: f64,
    pub coverage: Coverage,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Both grids are indexed by nurse and day and include every day off.
    pub shifts: Vec<Vec<Option<usize>>>,
    pub skills: Vec<Vec<Option<usize>>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let days = p.demand.len();
    let s = p.shift_count;
    let k = p.skill_count;
    if !(1..=366).contains(&days)
        || !(1..=32).contains(&s)
        || !(1..=64).contains(&k)
        || !(1..=2048).contains(&p.nurses.len())
        || p.nurses.len().saturating_mul(days * s) > 2_000_000
        || p.demand
            .iter()
            .any(|d| d.len() != s || d.iter().any(|r| r.len() != k))
    {
        return Err("invalid roster or demand dimensions".into());
    }
    let penalties_ok = |v: Option<f64>| v.is_none_or(|x| (0.0..=1e100).contains(&x));
    if !penalties_ok(Some(p.demand_penalty)) || !penalties_ok(p.skill_mismatch_penalty) {
        return Err("penalties must be finite and nonnegative".into());
    }
    let mut previous = None;
    for weekend in &p.weekends {
        if weekend.is_empty() {
            return Err("weekend records must contain at least one day".into());
        }
        for &day in weekend {
            if day >= days || previous.is_some_and(|prev| day <= prev) {
                return Err("weekend days must be ordered, disjoint and in range".into());
            }
            previous = Some(day);
        }
    }
    let shifts_ok =
        |row: &[Option<usize>]| !row.is_empty() && row.iter().flatten().all(|&shift| shift < s);
    let bounds_ok = |min: Option<Bound>, max: Option<Bound>| {
        min.is_none_or(|x| penalties_ok(x.penalty))
            && max.is_none_or(|x| penalties_ok(x.penalty))
            && !matches!((min,max), (Some(a),Some(b)) if a.penalty.is_none() && b.penalty.is_none() && a.value > b.value)
    };
    for rule in p.rules.iter().chain(p.nurses.iter().flat_map(|n| &n.rules)) {
        let valid_rule = match rule {
            Rule::TotalShifts {
                shifts,
                minimum,
                maximum,
            }
            | Rule::ShiftRun {
                shifts,
                minimum,
                maximum,
                ..
            } => shifts_ok(shifts) && bounds_ok(*minimum, *maximum),
            Rule::TotalWeekends { minimum, maximum }
            | Rule::WeekendRun {
                minimum, maximum, ..
            } => bounds_ok(*minimum, *maximum),
            Rule::ForbiddenPattern { shifts, penalty } => {
                shifts_ok(shifts) && penalties_ok(*penalty)
            }
            Rule::IdenticalWeekend { penalty } => penalties_ok(*penalty),
        };
        if !valid_rule {
            return Err("invalid shift group, pattern or rule bound".into());
        }
    }
    for nurse in &p.nurses {
        if nurse.skills.iter().any(|&skill| skill >= k)
            || nurse
                .preferences
                .iter()
                .any(|r| r.day >= days || !shifts_ok(&r.shifts) || !penalties_ok(r.penalty))
        {
            return Err("invalid skill or nurse preference".into());
        }
    }
    Ok(())
}

fn penalty(cost: Option<f64>, amount: usize) -> f64 {
    if amount == 0 {
        0.
    } else {
        cost.unwrap_or(f64::INFINITY) * amount as f64
    }
}

fn bounds(min: Option<Bound>, max: Option<Bound>, value: usize, count_short: bool) -> f64 {
    min.map_or(0., |b| {
        let missing = b.value.saturating_sub(value);
        penalty(
            b.penalty,
            if count_short {
                missing
            } else {
                usize::from(missing > 0)
            },
        )
    }) + max.map_or(0., |b| penalty(b.penalty, value.saturating_sub(b.value)))
}

fn run_penalty(
    flags: impl Iterator<Item = bool>,
    minimum: Option<Bound>,
    maximum: Option<Bound>,
    short_per_unit: bool,
) -> f64 {
    let mut total = 0.;
    let mut run = 0;
    let mut interior = false;
    for active in flags {
        if active {
            run += 1;
        } else {
            if run > 0 {
                total += bounds(
                    if interior { minimum } else { None },
                    maximum,
                    run,
                    short_per_unit,
                );
                run = 0;
            }
            interior = true;
        }
    }
    if run > 0 {
        total += bounds(None, maximum, run, short_per_unit);
    }
    total
}

fn total_penalty(
    minimum: Option<Bound>,
    maximum: Option<Bound>,
    count: usize,
    remaining: usize,
) -> f64 {
    let floor = if remaining == 0 {
        minimum
    } else {
        minimum.filter(|b| b.penalty.is_none()).map(|b| Bound {
            value: b.value.saturating_sub(remaining),
            penalty: None,
        })
    };
    bounds(floor, maximum, count, true)
}

/// Scores a shift prefix. Interior runs are final as soon as they close.
fn shift_penalty(p: &Problem, nurse: &Nurse, row: &[Option<usize>]) -> f64 {
    let mut cost = 0.;
    let worked_weekends = || {
        p.weekends
            .iter()
            .take_while(|days| days[0] < row.len())
            .map(|days| {
                days.iter()
                    .any(|&d| row.get(d).is_some_and(Option::is_some))
            })
    };
    for rule in p.rules.iter().chain(&nurse.rules) {
        cost += match rule {
            Rule::TotalShifts {
                shifts,
                minimum,
                maximum,
            } => {
                let count = row.iter().filter(|s| shifts.contains(s)).count();
                total_penalty(*minimum, *maximum, count, p.demand.len() - row.len())
            }
            Rule::ShiftRun {
                shifts,
                minimum,
                maximum,
                short_per_unit,
            } => run_penalty(
                row.iter().map(|s| shifts.contains(s)),
                *minimum,
                *maximum,
                *short_per_unit,
            ),
            Rule::TotalWeekends { minimum, maximum } => {
                let count = worked_weekends().filter(|&works| works).count();
                let still_open = p
                    .weekends
                    .iter()
                    .filter(|days: &&Vec<usize>| days.last().is_some_and(|&d| d >= row.len()))
                    .filter(|days| {
                        !days
                            .iter()
                            .any(|&d| row.get(d).is_some_and(Option::is_some))
                    })
                    .count();
                total_penalty(*minimum, *maximum, count, still_open)
            }
            Rule::WeekendRun {
                minimum,
                maximum,
                short_per_unit,
            } => {
                // An unfinished weekend can still become a worked weekend. Include
                // it immediately only when the prefix already contains work.
                let known = p
                    .weekends
                    .iter()
                    .zip(worked_weekends())
                    .take_while(|(days, worked)| {
                        *worked || days.last().is_some_and(|&d| d < row.len())
                    })
                    .map(|(_, worked)| worked);
                run_penalty(known, *minimum, *maximum, *short_per_unit)
            }
            Rule::IdenticalWeekend { penalty: price } => {
                let count = p
                    .weekends
                    .iter()
                    .take_while(|days| days[0] < row.len())
                    .filter(|days| {
                        days.iter()
                            .filter_map(|&d| row.get(d))
                            .any(|s| *s != row[days[0]])
                    })
                    .count();
                penalty(*price, count)
            }
            Rule::ForbiddenPattern {
                shifts,
                penalty: price,
            } => {
                let count = row.windows(shifts.len()).filter(|w| *w == shifts).count();
                penalty(*price, count)
            }
        };
        if !cost.is_finite() {
            return cost;
        }
    }
    for preference in &nurse.preferences {
        if let Some(shift) = row.get(preference.day) {
            cost += penalty(
                preference.penalty,
                usize::from(preference.shifts.contains(shift) != preference.want),
            );
        }
    }
    cost
}

fn skill_cost(p: &Problem, nurse: &Nurse, skill: usize) -> f64 {
    penalty(
        p.skill_mismatch_penalty,
        usize::from(!nurse.skills.contains(&skill)),
    )
}

fn row_cost(p: &Problem, n: &Nurse, shifts: &[Option<usize>], skills: &[Option<usize>]) -> f64 {
    shifts
        .iter()
        .zip(skills)
        .map(|(&shift, &skill)| match (shift, skill) {
            (None, None) => 0.,
            (Some(s), Some(k)) if s < p.shift_count && k < p.skill_count => skill_cost(p, n, k),
            _ => f64::INFINITY,
        })
        .sum::<f64>()
        + shift_penalty(p, n, shifts)
}

fn staffing(p: &Problem, s: &Solution) -> Vec<Vec<Vec<usize>>> {
    let mut count = vec![vec![vec![0; p.skill_count]; p.shift_count]; p.demand.len()];
    for (shifts, skills) in s.shifts.iter().zip(&s.skills) {
        change_counts(&mut count, shifts, skills, true);
    }
    count
}

fn change_counts(
    count: &mut [Vec<Vec<usize>>],
    shifts: &[Option<usize>],
    skills: &[Option<usize>],
    insert: bool,
) {
    for ((day, shift), skill) in count.iter_mut().zip(shifts).zip(skills) {
        if let (Some(s), Some(k)) = (*shift, *skill) {
            if insert {
                day[s][k] += 1;
            } else {
                day[s][k] -= 1;
            }
        }
    }
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.shifts.len() != p.nurses.len() || s.skills.len() != p.nurses.len() {
        return Err("both grids must have a row for every nurse".into());
    }
    let days = p.demand.len();
    let mut cost = 0.;
    for (i, nurse) in p.nurses.iter().enumerate() {
        let (row, skills) = (&s.shifts[i], &s.skills[i]);
        if row.len() != days || skills.len() != days {
            return Err(format!("nurse {i} is missing a shift or skill day"));
        }
        let value = row_cost(p, nurse, row, skills);
        if !value.is_finite() {
            return Err(format!(
                "nurse {i} violates a hard assignment or roster rule"
            ));
        }
        cost += value;
    }
    for (actual, expected) in staffing(p, s)
        .iter()
        .flatten()
        .flatten()
        .zip(p.demand.iter().flatten().flatten())
    {
        let missing = expected.saturating_sub(*actual);
        match p.coverage {
            Coverage::Exact if actual != expected => {
                return Err("staffing must equal demand".into());
            }
            Coverage::Minimum if missing > 0 => {
                return Err("staffing is below the required minimum".into());
            }
            _ => cost += p.demand_penalty * missing as f64,
        }
    }
    Ok(cost)
}

#[derive(Clone)]
struct Path {
    shifts: Vec<Option<usize>>,
    cost: f64,
}

fn preference_for_pace(p: &Problem, n: &Nurse, row: &[Option<usize>], reserve: f64) -> f64 {
    if row.len() == p.demand.len() {
        return 0.;
    }
    let progress = row.len() as f64 / p.demand.len() as f64;
    p.rules
        .iter()
        .chain(&n.rules)
        .map(|rule| match rule {
            Rule::TotalShifts {
                shifts,
                minimum,
                maximum,
            } => {
                let count = row.iter().filter(|s| shifts.contains(s)).count() as f64;
                let behind = minimum.map_or(0., |b| {
                    let weight = b.penalty.unwrap_or(1. + p.demand_penalty * 0.2);
                    (b.value as f64 * progress - count).max(0.) * weight
                });
                let ahead = maximum.filter(|b| b.penalty.is_none()).map_or(0., |b| {
                    let planned = b.value as f64 * progress + 1.;
                    (count - planned).max(0.) * (1. + p.demand_penalty) * reserve
                });
                behind + ahead
            }
            _ => 0.,
        })
        .sum()
}

fn path_group(p: &Problem, row: &[Option<usize>]) -> (usize, usize, usize, Option<usize>) {
    let recent_work = row
        .iter()
        .rev()
        .take(5)
        .fold(0, |mask, shift| (mask << 1) | usize::from(shift.is_some()));
    let recent_weekends = p
        .weekends
        .iter()
        .rev()
        .filter(|days| days[0] < row.len())
        .take(3)
        .fold(0, |mask, days| {
            (mask << 1)
                | usize::from(
                    days.iter()
                        .any(|&d| row.get(d).is_some_and(Option::is_some)),
                )
        });
    let worked = row.iter().filter(|shift| shift.is_some()).count();
    (
        recent_work,
        recent_weekends,
        worked / 3,
        row.last().copied().flatten(),
    )
}

struct PricedRoster {
    shifts: Vec<Option<usize>>,
    skills: Vec<Option<usize>>,
    cost: f64,
}

fn make_path(
    p: &Problem,
    n: &Nurse,
    counts: &[Vec<Vec<usize>>],
    width: usize,
    reserve: f64,
    budget: &mut Budget,
) -> Option<PricedRoster> {
    let days = p.demand.len();
    let shifts = p.shift_count;
    let mut preferred_skills = vec![vec![(None, f64::INFINITY); shifts]; days];
    for d in 0..days {
        for s in 0..shifts {
            for (k, &count) in counts[d][s].iter().enumerate() {
                let cost = skill_cost(p, n, k)
                    - if count < p.demand[d][s][k] {
                        p.demand_penalty
                    } else {
                        0.
                    };
                if cost < preferred_skills[d][s].1 {
                    preferred_skills[d][s] = (Some(k), cost);
                }
            }
        }
    }
    let mut beam = vec![Path {
        shifts: Vec::with_capacity(days),
        cost: 0.,
    }];
    let mut next = Vec::new();
    let mut groups = HashMap::new();
    for (day, choices) in preferred_skills.iter().enumerate() {
        if !budget.tick() {
            return None;
        }
        for path in &mut beam {
            for shift in 0..=shifts {
                let assignment = (shift != shifts).then_some(shift);
                let assignment_cost = assignment.map_or(0., |s| choices[s].1);
                if !assignment_cost.is_finite() {
                    continue;
                }
                path.shifts.push(assignment);
                let cost = path.cost + assignment_cost;
                let rank = cost
                    + shift_penalty(p, n, &path.shifts)
                    + preference_for_pace(p, n, &path.shifts, reserve);
                if rank.is_finite() {
                    next.push((
                        rank,
                        Path {
                            shifts: path.shifts.clone(),
                            cost,
                        },
                    ));
                }
                path.shifts.pop();
            }
        }
        next.sort_unstable_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| a.1.shifts.cmp(&b.1.shifts))
        });
        groups.clear();
        if day + 1 < days {
            // Preserve several different recent work and weekend decisions.
            // This groups the beam heuristically and does not certify dominance.
            next.retain(|(_, path)| {
                let count = groups.entry(path_group(p, &path.shifts)).or_insert(0);
                *count += 1;
                *count <= 2
            });
        }
        next.truncate(width);
        beam.clear();
        beam.extend(next.drain(..).map(|(_, path)| path));
        if beam.is_empty() {
            return None;
        }
    }
    let best = beam.into_iter().next()?;
    let skills = best
        .shifts
        .iter()
        .enumerate()
        .map(|(d, shift)| shift.and_then(|s| preferred_skills[d][s].0))
        .collect();
    let cost = best.cost + shift_penalty(p, n, &best.shifts);
    Some(PricedRoster {
        shifts: best.shifts,
        skills,
        cost,
    })
}

/// Assigns demand slots to nurses through a day-by-day bipartite matching.
/// A slot carries both its shift and its skill, so the certificate fixes both.
fn exact_seed(p: &Problem, budget: &mut Budget) -> Option<Solution> {
    let staff = p.nurses.len();
    let mut solution = Solution {
        shifts: vec![vec![]; staff],
        skills: vec![vec![]; staff],
    };
    for (day, demand) in p.demand.iter().enumerate() {
        if !budget.tick() {
            return None;
        }
        let mut jobs = Vec::with_capacity(staff);
        for (s, needs) in demand.iter().enumerate() {
            for (k, &quantity) in needs.iter().enumerate() {
                if quantity > staff - jobs.len() {
                    return None;
                }
                jobs.extend(std::iter::repeat_n((Some(s), Some(k)), quantity));
            }
        }
        jobs.resize(staff, (None, None));
        let mut choices: Vec<Vec<usize>> = Vec::with_capacity(staff);
        // Cache choices for repeated slots on the same day.
        let mut previous = None;
        for &(shift, skill) in &jobs {
            if previous == Some((shift, skill)) {
                choices.push(choices.last()?.clone());
                continue;
            }
            let mut eligible = Vec::new();
            for (i, nurse) in p.nurses.iter().enumerate() {
                let row = &mut solution.shifts[i];
                let prior = shift_penalty(p, nurse, row);
                row.push(shift);
                let score = skill.map_or(0., |k| skill_cost(p, nurse, k))
                    + shift_penalty(p, nurse, row)
                    - prior
                    + preference_for_pace(p, nurse, row, 1.);
                row.pop();
                if score.is_finite() {
                    eligible.push((score, i));
                }
            }
            eligible.sort_unstable_by(|a, b| {
                a.0.total_cmp(&b.0)
                    .then_with(|| ((a.1 + day) % staff).cmp(&((b.1 + day) % staff)))
            });
            let preferences: Vec<_> = eligible.into_iter().map(|(_, i)| i).collect();
            choices.push(preferences);
            previous = Some((shift, skill));
        }
        let mut match_nurse = vec![None; staff];
        let mut order: Vec<_> = (0..jobs.len()).collect();
        order.sort_unstable_by_key(|&j| (choices[j].len(), j));
        for job in order {
            let mut visited = vec![false; staff];
            if !augment(job, &choices, &mut visited, &mut match_nurse) {
                return None;
            }
        }
        for (i, job) in match_nurse.into_iter().enumerate() {
            let (shift, skill) = jobs[job?];
            solution.shifts[i].push(shift);
            solution.skills[i].push(skill);
        }
    }
    Some(solution)
}

fn augment(
    job: usize,
    choices: &[Vec<usize>],
    visited: &mut [bool],
    matched: &mut [Option<usize>],
) -> bool {
    for &nurse in &choices[job] {
        if visited[nurse] {
            continue;
        }
        visited[nurse] = true;
        if matched[nurse].is_none_or(|old| augment(old, choices, visited, matched)) {
            matched[nurse] = Some(job);
            return true;
        }
    }
    false
}

fn swaps(p: &Problem, solution: &mut Solution, budget: &mut Budget) {
    let days = p.demand.len();
    let staff = p.nurses.len();
    if staff < 2 {
        return;
    }
    let mut costs: Vec<_> = p
        .nurses
        .iter()
        .enumerate()
        .map(|(i, n)| row_cost(p, n, &solution.shifts[i], &solution.skills[i]))
        .collect();
    let mut rng = budget.seed().wrapping_add(1);
    let mut sample = |size: usize| {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        ((rng >> 32) as usize) % size
    };
    let mut value = check(p, solution).unwrap_or(f64::INFINITY);
    for _ in 0..80_000 {
        if !budget.tick() {
            break;
        }
        let a = sample(staff);
        let b = sample(staff);
        if a == b {
            continue;
        }
        let (a, b) = (a.min(b), a.max(b));
        let day = sample(days);
        let width = [1, 1, 2, 3, 7][sample(5)];
        let block = day..(day + width).min(days);
        let (left, right) = solution.shifts.split_at_mut(b);
        let (x, y) = (&mut left[a], &mut right[0]);
        let (left, right) = solution.skills.split_at_mut(b);
        let (u, v) = (&mut left[a], &mut right[0]);
        if x[block.clone()] == y[block.clone()] && u[block.clone()] == v[block.clone()] {
            continue;
        }
        x[block.clone()].swap_with_slice(&mut y[block.clone()]);
        u[block.clone()].swap_with_slice(&mut v[block.clone()]);
        let c = row_cost(p, &p.nurses[a], x, u);
        let d = row_cost(p, &p.nurses[b], y, v);
        if c + d < costs[a] + costs[b] - 1e-7 {
            value += c + d - costs[a] - costs[b];
            costs[a] = c;
            costs[b] = d;
            budget.record(value);
        } else {
            x[block.clone()].swap_with_slice(&mut y[block.clone()]);
            u[block.clone()].swap_with_slice(&mut v[block]);
        }
    }
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    if p.coverage != Coverage::Penalized {
        let Some(mut solution) = start.cloned().or_else(|| exact_seed(p, budget)) else {
            return Ok(None);
        };
        let Ok(cost) = check(p, &solution) else {
            return Ok(None);
        };
        budget.record(cost);
        if !budget.construct_only() {
            swaps(p, &mut solution, budget);
        }
        return Ok(Some(solution));
    }
    let days = p.demand.len();
    let staff = p.nurses.len();
    let mut best = start.cloned();
    let mut solution = start.cloned().unwrap_or_else(|| Solution {
        shifts: vec![vec![None; days]; staff],
        skills: vec![vec![None; days]; staff],
    });
    let mut counts = staffing(p, &solution);
    for pass in 0..6 {
        let mut changed = false;
        for step in 0..staff {
            if budget.stopped() {
                return Ok(best);
            }
            let i = (step + pass + (budget.seed() % staff as u64) as usize) % staff;
            let n = &p.nurses[i];
            let (shifts, skills) = (&solution.shifts[i], &solution.skills[i]);
            change_counts(&mut counts, shifts, skills, false);
            let value = row_cost(p,n,shifts,skills) - shifts.iter().zip(skills).enumerate().filter(|&(d,(s,k))| {
                matches!((*s,*k), (Some(s),Some(k)) if counts[d][s][k] < p.demand[d][s][k])
            }).count() as f64 * p.demand_penalty;
            let path = [(8, 0.4), (32, 1.2), (128, 3.)]
                .into_iter()
                .find_map(|(w, reserve)| make_path(p, n, &counts, w, reserve, budget));
            if let Some(path) = path {
                if path.cost < value - 1e-7 {
                    solution.shifts[i] = path.shifts;
                    solution.skills[i] = path.skills;
                    changed = true;
                }
            } else if !value.is_finite() {
                return Ok(best);
            }
            change_counts(&mut counts, &solution.shifts[i], &solution.skills[i], true);
        }
        budget.record(check(p, &solution)?);
        best = Some(solution.clone());
        if budget.construct_only() || !changed {
            break;
        }
    }
    #[cfg(feature = "personal-search")]
    if !budget.construct_only() {
        coordinated::improve(p, &mut best, budget);
        if let Some(solution) = &mut best {
            repair::improve(p, solution, budget);
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(days: usize) -> Problem {
        Problem {
            shift_count: 2,
            skill_count: 2,
            nurses: vec![Nurse {
                skills: vec![0],
                preferences: vec![Preference {
                    day: 2,
                    shifts: vec![None],
                    want: true,
                    penalty: Some(11.),
                }],
                rules: vec![Rule::ForbiddenPattern {
                    shifts: vec![Some(1), Some(0)],
                    penalty: None,
                }],
            }],
            demand: vec![vec![vec![1, 0], vec![0, 1]]; days],
            weekends: (0..days / 7)
                .map(|w| vec![w * 7 + 4, w * 7 + 5, w * 7 + 6])
                .collect(),
            rules: vec![
                Rule::ShiftRun {
                    shifts: vec![Some(0), Some(1)],
                    minimum: Some(Bound {
                        value: 3,
                        penalty: Some(3.),
                    }),
                    maximum: Some(Bound {
                        value: 4,
                        penalty: Some(5.),
                    }),
                    short_per_unit: false,
                },
                Rule::TotalShifts {
                    shifts: vec![None],
                    minimum: Some(Bound {
                        value: 3,
                        penalty: Some(2.),
                    }),
                    maximum: None,
                },
                Rule::IdenticalWeekend { penalty: Some(7.) },
                Rule::WeekendRun {
                    minimum: None,
                    maximum: Some(Bound {
                        value: 1,
                        penalty: Some(19.),
                    }),
                    short_per_unit: false,
                },
            ],
            skill_mismatch_penalty: Some(13.),
            demand_penalty: 23.,
            coverage: Coverage::Penalized,
        }
    }

    fn certificate(row: Vec<Option<usize>>) -> Solution {
        Solution {
            skills: vec![row.clone()],
            shifts: vec![row],
        }
    }

    fn reference(row: &[Option<usize>]) -> Option<f64> {
        if row.windows(2).any(|w| w == [Some(1), Some(0)]) {
            return None;
        }
        let rest = row.iter().filter(|s| s.is_none()).count();
        let wrong_skill = row.iter().filter(|&&s| s == Some(1)).count();
        let excess = row
            .windows(5)
            .filter(|w| w.iter().all(Option::is_some))
            .count();
        let short = (1..=2)
            .map(|length| {
                row.windows(length + 2)
                    .filter(|w| {
                        w[0].is_none()
                            && w[length + 1].is_none()
                            && w[1..=length].iter().all(Option::is_some)
                    })
                    .count()
            })
            .sum::<usize>();
        let incomplete = row
            .chunks_exact(7)
            .filter(|w| w[4] != w[5] || w[5] != w[6])
            .count();
        let weekend_streaks = row
            .windows(14)
            .step_by(7)
            .filter(|w| {
                w[4..=6].iter().any(Option::is_some) && w[11..=13].iter().any(Option::is_some)
            })
            .count();
        Some(
            (23 * (row.len() + rest)
                + 13 * wrong_skill
                + 5 * excess
                + 3 * short
                + 2 * 3usize.saturating_sub(rest)
                + 7 * incomplete
                + 19 * weekend_streaks
                + 11 * usize::from(row[2].is_some())) as f64,
        )
    }

    fn decode(mut value: usize) -> Vec<Option<usize>> {
        (0..7)
            .map(|_| {
                let digit = value % 3;
                value /= 3;
                digit.checked_sub(1)
            })
            .collect()
    }

    #[test]
    fn exhaustive_short_rosters() {
        let p = problem(7);
        for encoded in 0..3usize.pow(7) {
            let solution = certificate(decode(encoded));
            assert_eq!(check(&p, &solution).ok(), reference(&solution.shifts[0]));
        }
    }

    #[test]
    fn changed_week_boundaries() {
        let p = problem(14);
        for encoded in 0..256 {
            let mut row = decode(encoded);
            row.extend(decode(encoded * 5 + 3));
            let mut solution = certificate(row);
            assert_eq!(check(&p, &solution).ok(), reference(&solution.shifts[0]));
            for day in 7..14 {
                solution.shifts[0][day] = decode(encoded * 7 + 1)[day - 7];
                solution.skills[0][day] = solution.shifts[0][day];
            }
            assert_eq!(check(&p, &solution).ok(), reference(&solution.shifts[0]));
        }
    }

    #[cfg(feature = "personal-search")]
    #[test]
    fn coordinated_search_reassigns_skills_and_preserves_hard_patterns() {
        let mut p = problem(2);
        p.rules.clear();
        p.nurses[0].preferences.clear();
        p.nurses.push(Nurse {
            skills: vec![0, 1],
            preferences: vec![],
            rules: p.nurses[0].rules.clone(),
        });
        p.skill_mismatch_penalty = None;
        p.demand[0] = vec![vec![1, 0], vec![0, 1]];
        p.demand[1] = vec![vec![1, 0], vec![0, 0]];
        let mut best = Some(Solution {
            shifts: vec![vec![Some(0), None], vec![Some(1), None]],
            skills: vec![vec![Some(0), None], vec![Some(1), None]],
        });
        assert_eq!(check(&p, best.as_ref().unwrap()), Ok(23.));
        let old = best.clone();
        coordinated::improve(&p, &mut best, &mut Budget::new(1., 1, 0));
        assert_eq!(best, old);
        coordinated::improve(&p, &mut best, &mut Budget::new(1., 100_000, 0));
        assert_eq!(check(&p, best.as_ref().unwrap()), Ok(0.));
    }

    #[cfg(feature = "personal-search")]
    #[test]
    fn local_repair_transfers_work_to_open_a_covered_run() {
        let mut p = problem(2);
        p.rules = vec![Rule::ShiftRun {
            shifts: vec![Some(0), Some(1)],
            minimum: None,
            maximum: Some(Bound {
                value: 1,
                penalty: None,
            }),
            short_per_unit: false,
        }];
        p.nurses[0].preferences.clear();
        p.nurses.push(Nurse {
            skills: vec![0],
            preferences: vec![Preference {
                day: 1,
                shifts: vec![None],
                want: true,
                penalty: None,
            }],
            rules: vec![],
        });
        p.skill_mismatch_penalty = None;
        p.demand = vec![vec![vec![1, 0], vec![0, 0]]; 2];
        let mut solution = Solution {
            shifts: vec![vec![Some(0), None], vec![None, None]],
            skills: vec![vec![Some(0), None], vec![None, None]],
        };
        assert_eq!(check(&p, &solution), Ok(23.));
        repair::improve(&p, &mut solution, &mut Budget::new(1., 100_000, 0));
        assert_eq!(check(&p, &solution), Ok(0.));
        assert_eq!(solution.shifts, [vec![None, Some(0)], vec![Some(0), None]]);
    }

    #[test]
    fn exact_skill_witness_and_grid_shape() {
        let mut p = problem(7);
        p.nurses[0].skills = vec![0, 1];
        p.skill_mismatch_penalty = None;
        p.coverage = Coverage::Exact;
        p.demand[0][1][1] = 0;
        for day in &mut p.demand[1..] {
            day[0][0] = 0;
        }
        assert!(validate(&p).is_ok());
        let solution = solve(&p, None, &mut Budget::new(1., 100_000, 2))
            .unwrap()
            .unwrap();
        assert!(check(&p, &solution).is_ok());
        let mut incomplete = solution.clone();
        incomplete.skills[0].pop();
        assert!(check(&p, &incomplete).is_err());
        p.nurses[0].skills = vec![0];
        assert!(check(&p, &solution).is_err());
        p.nurses[0].skills = vec![2];
        assert!(validate(&p).is_err());
    }
}
