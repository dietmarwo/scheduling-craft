//! Local repair couples a coverage or preference edit with a nearby staff exchange.
use super::{check, row_cost, skill_cost, staffing, Budget, Problem, Solution};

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
        if change < -1e-7 {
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
                    if repair.attempt(nurse, day, wanted, None) {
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
                            if repair.attempt(nurse, day, wanted, Some((other, nearby))) {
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
