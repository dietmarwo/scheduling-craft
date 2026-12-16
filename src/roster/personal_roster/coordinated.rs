//! Joint day search with independent bounds on daily staffing and personal rows.
use super::{check, shift_penalty, skill_cost, Budget, Problem, Solution};
use std::collections::HashMap;

struct Choice {
    shifts: Vec<usize>,
    skills: Vec<usize>,
    cost: f64,
}

struct DayBuilder<'a> {
    jobs: Vec<Vec<(usize, usize, f64)>>,
    demand: Vec<usize>,
    options: HashMap<Vec<usize>, Choice>,
    penalty: f64,
    skill_count: usize,
    budget: &'a mut Budget,
}

impl DayBuilder<'_> {
    fn enumerate(
        &mut self,
        shifts: &mut [usize],
        skills: &mut [usize],
        nurse: usize,
        skill_cost: f64,
        missing: u128,
    ) -> Option<()> {
        if nurse == self.jobs.len() {
            if !self.budget.tick() {
                return None;
            }
            let cost = skill_cost + missing as f64 * self.penalty;
            let option = self
                .options
                .entry(shifts.to_vec())
                .or_insert_with(|| Choice {
                    shifts: shifts.to_vec(),
                    skills: skills.to_vec(),
                    cost,
                });
            if cost < option.cost {
                option.cost = cost;
                option.skills.copy_from_slice(skills);
            }
            return Some(());
        }
        for choice in 0..self.jobs[nurse].len() {
            let (shift, skill, price) = self.jobs[nurse][choice];
            shifts[nurse] = shift;
            skills[nurse] = skill;
            // Shift zero denotes a day off in the search tables.
            let cell = shift.saturating_sub(1) * self.skill_count + skill;
            let needed = shift != 0 && self.demand[cell] != 0;
            if needed {
                self.demand[cell] -= 1;
            }
            self.enumerate(
                shifts,
                skills,
                nurse + 1,
                skill_cost + price,
                missing - u128::from(needed),
            )?;
            if needed {
                self.demand[cell] += 1;
            }
        }
        Some(())
    }
}

fn day_options(p: &Problem, day: usize, budget: &mut Budget) -> Option<Vec<Choice>> {
    let staff = p.nurses.len();
    let mut jobs = Vec::with_capacity(staff);
    let mut combinations = 1usize;
    for n in &p.nurses {
        let mut choices = vec![(0, 0, 0.)];
        let cheapest = (0..p.skill_count)
            .map(|skill| (skill, skill_cost(p, n, skill)))
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        for shift in 0..p.shift_count {
            for skill in 0..p.skill_count {
                if skill != cheapest.0 && p.demand[day][shift][skill] == 0 {
                    continue;
                }
                let cost = skill_cost(p, n, skill);
                if cost.is_finite() {
                    choices.push((shift + 1, skill, cost));
                }
            }
        }
        combinations = combinations.checked_mul(choices.len())?;
        if combinations > 30_000 {
            return None;
        }
        jobs.push(choices);
    }
    let demand: Vec<_> = p.demand[day].iter().flatten().copied().collect();
    let missing = demand.iter().map(|&quantity| quantity as u128).sum();
    let mut builder = DayBuilder {
        jobs,
        demand,
        options: HashMap::new(),
        penalty: p.demand_penalty,
        skill_count: p.skill_count,
        budget,
    };
    builder.enumerate(&mut vec![0; staff], &mut vec![0; staff], 0, 0., missing)?;
    let mut options: Vec<_> = builder.options.into_values().collect();
    options.sort_unstable_by(|a, b| a.cost.total_cmp(&b.cost).then(a.shifts.cmp(&b.shifts)));
    Some(options)
}

/// Each table gives the minimum cost of a complete personal row for each
/// prefix. Skill and coverage costs are accounted for in the daily options.
fn row_floors(p: &Problem, budget: &mut Budget) -> Option<Vec<Vec<Vec<f64>>>> {
    let days = p.demand.len();
    let radix = p.shift_count + 1;
    let rows = radix.checked_pow(days as u32)?;
    if rows.checked_mul(p.nurses.len())? > 60_000 {
        return None;
    }
    let mut floors = Vec::new();
    for nurse in &p.nurses {
        let mut full = Vec::with_capacity(rows);
        let mut row = vec![None; days];
        for code in 0..rows {
            if !budget.tick() {
                return None;
            }
            let mut digits = code;
            for shift in row.iter_mut().rev() {
                *shift = (digits % radix).checked_sub(1);
                digits /= radix;
            }
            full.push(shift_penalty(p, nurse, &row));
        }
        let mut levels = vec![full];
        while levels.len() <= days {
            levels.push(
                levels
                    .last()?
                    .chunks_exact(radix)
                    .map(|children| children.iter().copied().fold(f64::INFINITY, f64::min))
                    .collect(),
            );
        }
        levels.reverse();
        floors.push(levels);
    }
    Some(floors)
}

struct Search<'a> {
    p: &'a Problem,
    days: Vec<Vec<Choice>>,
    floors: Vec<Vec<Vec<f64>>>,
    suffix: Vec<f64>,
    best: &'a mut Option<Solution>,
    cost: f64,
    budget: &'a mut Budget,
}

impl Search<'_> {
    fn visit(&mut self, day: usize, cost: f64, prefixes: &[usize], path: &mut Vec<usize>) {
        let radix = self.p.shift_count + 1;
        let mut next = vec![0; prefixes.len()];
        let mut promising = Vec::new();
        for (index, option) in self.days[day].iter().enumerate() {
            if !self.budget.tick() {
                return;
            }
            let independent = cost + option.cost + self.suffix[day + 1];
            if independent >= self.cost {
                break;
            }
            let personal: f64 = self
                .floors
                .iter()
                .zip(prefixes)
                .zip(&option.shifts)
                .map(|((table, prefix), shift)| table[day + 1][prefix * radix + shift])
                .sum();
            let lower = independent + personal;
            if lower < self.cost {
                promising.push((lower, index));
            }
        }
        promising.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        for (lower, index) in promising {
            if lower >= self.cost || self.budget.stopped() {
                break;
            }
            path.push(index);
            let option = &self.days[day][index];
            if day + 1 == self.days.len() {
                let solution = self.decode(path);
                if let Ok(value) = check(self.p, &solution) {
                    if value < self.cost {
                        self.cost = value;
                        self.budget.record(value);
                        *self.best = Some(solution);
                    }
                }
            } else {
                for ((new, &old), &shift) in next.iter_mut().zip(prefixes).zip(&option.shifts) {
                    *new = old * radix + shift;
                }
                self.visit(day + 1, cost + option.cost, &next, path);
            }
            path.pop();
        }
    }

    fn decode(&self, path: &[usize]) -> Solution {
        let staff = self.p.nurses.len();
        let mut solution = Solution {
            shifts: vec![Vec::new(); staff],
            skills: vec![Vec::new(); staff],
        };
        for (day, &index) in path.iter().enumerate() {
            let option = &self.days[day][index];
            for nurse in 0..staff {
                let shift = option.shifts[nurse].checked_sub(1);
                solution.shifts[nurse].push(shift);
                solution.skills[nurse].push(shift.map(|_| option.skills[nurse]));
            }
        }
        solution
    }
}

pub(super) fn improve(p: &Problem, best: &mut Option<Solution>, budget: &mut Budget) {
    if p.nurses.len() > 10 || p.demand.len() > 16 || budget.stopped() {
        return;
    }
    let cost = best
        .as_ref()
        .and_then(|s| check(p, s).ok())
        .unwrap_or(f64::INFINITY);
    if cost <= 0. {
        return;
    }
    let Some(floors) = row_floors(p, budget) else {
        return;
    };
    let Some(days) = (0..p.demand.len())
        .map(|day| day_options(p, day, budget))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let mut suffix = vec![0.; days.len() + 1];
    for day in (0..days.len()).rev() {
        suffix[day] = suffix[day + 1] + days[day][0].cost;
    }
    Search {
        p,
        days,
        floors,
        suffix,
        best,
        cost,
        budget,
    }
    .visit(0, 0., &vec![0; p.nurses.len()], &mut Vec::new());
}
