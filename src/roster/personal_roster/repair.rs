//! Local repair couples a coverage or preference edit with a nearby staff exchange.
use super::{check, penalty, row_cost, skill_cost, staffing, Budget, Problem, Solution};

type Assignment = (Option<usize>, Option<usize>);
const OFF: Assignment = (None, None);

struct Repair<'a> {
    p: &'a Problem,
    solution: &'a mut Solution,
    counts: Vec<Vec<Vec<usize>>>,
    costs: Vec<f64>,
    value: f64,
}

impl Repair<'_> {
    fn assignment(&self, nurse: usize, day: usize) -> Assignment {
        (
            self.solution.shifts[nurse][day],
            self.solution.skills[nurse][day],
        )
    }

    fn replace(&mut self, nurse: usize, day: usize, (shift, skill): Assignment) {
        self.solution.shifts[nurse][day] = shift;
        self.solution.skills[nurse][day] = skill;
    }

    fn row_cost(&self, nurse: usize) -> f64 {
        row_cost(
            self.p,
            &self.p.nurses[nurse],
            &self.solution.shifts[nurse],
            &self.solution.skills[nurse],
        )
    }

    fn missing(&self, day: usize, (shift, skill): Assignment, removed: bool) -> bool {
        match (shift, skill) {
            (Some(s), Some(k)) => {
                self.counts[day][s][k] - usize::from(removed) < self.p.demand[day][s][k]
            }
            _ => false,
        }
    }

    fn update_count(&mut self, day: usize, (shift, skill): Assignment, add: bool) {
        if let (Some(s), Some(k)) = (shift, skill) {
            if add {
                self.counts[day][s][k] += 1;
            } else {
                self.counts[day][s][k] -= 1;
            }
        }
    }

    fn exchange(&mut self, a: usize, b: usize, day: usize) {
        let x = self.assignment(a, day);
        let y = self.assignment(b, day);
        self.replace(a, day, y);
        self.replace(b, day, x);
    }

    fn attempt(
        &mut self,
        nurse: usize,
        day: usize,
        wanted: Assignment,
        exchange: Option<(usize, usize)>,
        tolerance: f64,
    ) -> bool {
        if let Some((other, nearby)) = exchange {
            if self.assignment(nurse, nearby) == self.assignment(other, nearby) {
                return false;
            }
            self.exchange(nurse, other, nearby);
        }
        let old = self.assignment(nurse, day);
        let coverage = if wanted == old {
            0.
        } else {
            (i8::from(self.missing(day, old, true)) - i8::from(self.missing(day, wanted, false)))
                as f64
                * self.p.demand_penalty
        };
        self.replace(nurse, day, wanted);
        let own = self.row_cost(nurse);
        let other_cost = exchange.map(|(other, _)| (other, self.row_cost(other)));
        let mut change = own - self.costs[nurse] + coverage;
        if let Some((other, cost)) = other_cost {
            change += cost - self.costs[other];
        }
        if change.is_finite() && change < tolerance {
            self.costs[nurse] = own;
            if let Some((other, cost)) = other_cost {
                self.costs[other] = cost;
            }
            self.update_count(day, old, false);
            self.update_count(day, wanted, true);
            self.value += change;
            true
        } else {
            self.replace(nurse, day, old);
            if let Some((other, nearby)) = exchange {
                self.exchange(nurse, other, nearby);
            }
            false
        }
    }

    fn targets(&self, nurse: usize, day: usize, targets: &mut Vec<Assignment>) {
        let person = &self.p.nurses[nurse];
        let current = self.assignment(nurse, day);
        targets.clear();
        if current != OFF {
            targets.push(OFF);
        }
        for shift in 0..self.p.shift_count {
            let preferred = person.preferences.iter().any(|pref| {
                pref.day == day
                    && pref.shifts.contains(&Some(shift)) == pref.want
                    && pref.shifts.contains(&current.0) != pref.want
            });
            for skill in 0..self.p.skill_count {
                let assignment = (Some(shift), Some(skill));
                if assignment != current
                    && skill_cost(self.p, person, skill).is_finite()
                    && (preferred || self.missing(day, assignment, false))
                {
                    targets.push(assignment);
                }
            }
        }
        // Keeping this assignment while exchanging a neighboring day permits
        // isolated exchanges even when every demand and preference is met.
        if current != OFF {
            targets.push(current);
        }
    }
}

pub(super) fn improve(p: &Problem, solution: &mut Solution, budget: &mut Budget) {
    let Ok(value) = check(p, solution) else {
        return;
    };
    if value <= 0. || budget.stopped() {
        return;
    }
    let mut trial = solution.clone();
    search(p, &mut trial, value, budget);
    if let Ok(score) = check(p, &trial) {
        if score < value {
            *solution = trial;
            budget.record(score);
        }
    }
    explore(p, solution, budget);
}

fn search(p: &Problem, solution: &mut Solution, value: f64, budget: &mut Budget) {
    let days = p.demand.len();
    let staff = p.nurses.len();
    let mut repair = Repair {
        p,
        counts: staffing(p, solution),
        costs: p
            .nurses
            .iter()
            .enumerate()
            .map(|(n, nurse)| row_cost(p, nurse, &solution.shifts[n], &solution.skills[n]))
            .collect(),
        solution,
        value,
    };
    let mut targets = Vec::new();
    for pass in 0..4 {
        let mut changed = false;
        for i in 0..staff {
            let nurse = (i + pass) % staff;
            for step in 0..days {
                if !budget.tick() {
                    return;
                }
                let day = if pass % 2 == 0 { step } else { days - 1 - step };
                repair.targets(nurse, day, &mut targets);
                'target: for &wanted in &targets {
                    if !budget.tick() {
                        return;
                    }
                    if repair.attempt(nurse, day, wanted, None, -1e-7) {
                        changed = true;
                        continue;
                    }
                    // Exchange one day in a short window, while evaluating
                    // both affected nurses on their full scheduling horizon.
                    for offset in [0, -1, 1, -2, 2, -3, 3] {
                        let Some(nearby) = day.checked_add_signed(offset).filter(|&d| d < days)
                        else {
                            continue;
                        };
                        for j in 1..staff {
                            if !budget.tick() {
                                return;
                            }
                            let other = (nurse + j) % staff;
                            if repair.attempt(nurse, day, wanted, Some((other, nearby)), -1e-7) {
                                changed = true;
                                continue 'target;
                            }
                        }
                    }
                }
            }
        }
        if !changed || repair.value <= 0. {
            break;
        }
    }
}

// Even without coverage or sequencing constraints, overlapping preferences can
// disagree. This independent bound avoids exploring an already optimal roster.
fn preference_floor(p: &Problem, budget: &mut Budget) -> f64 {
    let mut floor = 0.;
    for nurse in &p.nurses {
        if budget.stopped() {
            break;
        }
        let mut preferences: Vec<_> = nurse.preferences.iter().collect();
        preferences.sort_unstable_by_key(|pref| pref.day);
        for group in preferences.chunk_by(|a, b| a.day == b.day) {
            if group.len() < 2 {
                continue;
            }
            let mut minimum = f64::INFINITY;
            for assignment in (0..p.shift_count).map(Some).chain([None]) {
                if !budget.tick() {
                    return floor;
                }
                let cost = group
                    .iter()
                    .map(|pref| {
                        penalty(
                            pref.penalty,
                            usize::from(pref.shifts.contains(&assignment) != pref.want),
                        )
                    })
                    .sum::<f64>();
                minimum = minimum.min(cost);
            }
            floor += minimum;
        }
    }
    floor
}

/// Uses feasible uphill moves to cross plateaus between local repairs.
fn explore(p: &Problem, best: &mut Solution, budget: &mut Budget) {
    // Every walk can scan a touched nurse's preferences, and focused restarts
    // inspect all preferences. Leave the checked incumbent in place when those
    // scans are too large to fit a bounded local-search move.
    const MAX_ROW_PREFERENCES: usize = 4_096;
    const MAX_PREFERENCES: usize = 65_536;
    let mut preferences = 0;
    for nurse in &p.nurses {
        let count = nurse.preferences.len();
        if count > MAX_ROW_PREFERENCES || count > MAX_PREFERENCES - preferences {
            return;
        }
        preferences += count;
    }
    let Ok(mut best_cost) = check(p, best) else {
        return;
    };
    let days = p.demand.len();
    let staff = p.nurses.len();
    let mut trial = best.clone();
    let mut state = budget.seed() ^ 0x9e3779b97f4a7c15;
    let mut random = || {
        state = state.wrapping_add(0x9e3779b97f4a7c15);
        let mut bits = state;
        bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
        bits ^ (bits >> 31)
    };
    let mut options = Vec::new();
    let floor = preference_floor(p, budget);
    for cycle in 0..12 {
        if best_cost <= floor || budget.stopped() {
            break;
        }
        let mut focus = Vec::new();
        if cycle >= 8 {
            for (n, nurse) in p.nurses.iter().enumerate() {
                for pref in &nurse.preferences {
                    if pref.shifts.contains(&best.shifts[n][pref.day]) != pref.want {
                        focus.push((n, pref.day));
                    }
                }
            }
        }
        trial.clone_from(best);
        let mut repair = Repair {
            p,
            counts: staffing(p, &trial),
            costs: p
                .nurses
                .iter()
                .enumerate()
                .map(|(i, n)| row_cost(p, n, &trial.shifts[i], &trial.skills[i]))
                .collect(),
            solution: &mut trial,
            value: best_cost,
        };
        let moves = days
            .saturating_mul(staff)
            .saturating_mul(48)
            .clamp(2048, 40_000);
        for step in 0..moves {
            if !budget.tick() || best_cost <= floor {
                return;
            }
            let mut a = random() as usize % staff;
            let b = random() as usize % staff;
            let mut day = random() as usize % days;
            if !focus.is_empty() && random() % 2 == 0 {
                let (n, d) = focus[random() as usize % focus.len()];
                a = n;
                day = if random() % 3 == 0 {
                    (d as isize + (random() % 7) as isize - 3).clamp(0, days as isize - 1) as usize
                } else {
                    d
                };
            }
            let temp = [1.6, 0.9, 2.5, 1.2][cycle % 4] * (1. - step as f64 / moves as f64) + 0.05;
            let tolerance = -temp * (((random() >> 11) + 1) as f64 / ((1u64 << 53) as f64)).ln();
            if random() % 3 == 0 {
                repair.targets(a, day, &mut options);
                if options.is_empty() {
                    continue;
                }
                let wanted = options[random() as usize % options.len()];
                let nearby = (day as isize + (random() % 7) as isize - 3)
                    .clamp(0, days as isize - 1) as usize;
                let exchange = (a != b && random() % 2 == 0).then_some((b, nearby));
                if !repair.attempt(a, day, wanted, exchange, tolerance) {
                    continue;
                }
            } else {
                if a == b {
                    continue;
                }
                let width = [1, 1, 1, 2, 3, 5, 7][random() as usize % 7];
                let block = day..day.saturating_add(width).min(days);
                let c = random() as usize % staff;
                let group = [a, b, c];
                let group = &group[..if c != a && c != b && random() % 4 == 0 {
                    3
                } else {
                    2
                }];
                if block.clone().all(|d| {
                    group[1..]
                        .iter()
                        .all(|&n| repair.assignment(n, d) == repair.assignment(a, d))
                }) {
                    continue;
                }
                for d in block.clone() {
                    for pair in group.windows(2) {
                        repair.exchange(pair[0], pair[1], d);
                    }
                }
                let mut costs = [0.; 3];
                let mut delta = 0.;
                for (&n, cost) in group.iter().zip(&mut costs) {
                    *cost = repair.row_cost(n);
                    delta += *cost - repair.costs[n];
                }
                if delta > tolerance || !delta.is_finite() {
                    for d in block {
                        for pair in group.windows(2).rev() {
                            repair.exchange(pair[0], pair[1], d);
                        }
                    }
                    continue;
                }
                for (&n, cost) in group.iter().zip(costs) {
                    repair.costs[n] = cost;
                }
                repair.value += delta;
            }
            if repair.value < best_cost - 1e-7 {
                if let Ok(score) = check(p, repair.solution) {
                    if score < best_cost {
                        best_cost = score;
                        best.clone_from(repair.solution);
                        budget.record(score);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::personal_roster::{Coverage, Nurse, Preference};

    #[test]
    fn feasible_cycle_exchanges_three_assignments_and_replays() {
        let mut p = Problem {
            shift_count: 3,
            skill_count: 3,
            nurses: (0..3)
                .map(|n| Nurse {
                    skills: vec![n, (n + 1) % 3],
                    preferences: vec![Preference {
                        day: 0,
                        shifts: vec![Some((n + 1) % 3)],
                        want: true,
                        penalty: Some(1.),
                    }],
                    rules: Vec::new(),
                })
                .collect(),
            demand: vec![vec![vec![1, 0, 0], vec![0, 1, 0], vec![0, 0, 1]]],
            weekends: Vec::new(),
            rules: Vec::new(),
            skill_mismatch_penalty: None,
            coverage: Coverage::Penalized,
            demand_penalty: 23.,
        };
        let rows: Vec<_> = (0..3).map(|n| vec![Some(n)]).collect();
        let seed = Solution {
            shifts: rows.clone(),
            skills: rows,
        };
        assert_eq!(check(&p, &seed), Ok(3.));
        let mut stopped = seed.clone();
        explore(&p, &mut stopped, &mut Budget::new(10., 0, 0));
        assert_eq!(stopped, seed);
        let run = || {
            let mut best = seed.clone();
            let mut budget = Budget::new(10., 10_000, 0);
            explore(&p, &mut best, &mut budget);
            (best, budget.moves(), budget.trace_hash())
        };
        let result = run();
        assert_eq!(check(&p, &result.0), Ok(0.));
        assert_eq!(run(), result);

        let preference = p.nurses[0].preferences[0].clone();
        p.nurses[0].preferences.resize(4_097, preference);
        let mut best = seed.clone();
        let mut budget = Budget::new(10., 10_000, 0);
        explore(&p, &mut best, &mut budget);
        assert_eq!(best, seed);
        assert_eq!(budget.moves(), 0);
    }
}
