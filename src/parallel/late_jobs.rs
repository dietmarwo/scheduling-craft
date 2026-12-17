//! Parallel-machine scheduling with a total weight of late jobs objective.
use super::weighted_completion::{duration, mark_job, random, validate_machine_data};
use crate::Budget;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub machines: usize,
    pub processing_times: Vec<Vec<f64>>,
    pub weights: Vec<f64>,
    pub due_dates: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub schedule: Vec<Vec<usize>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    validate_machine_data(p.machines, &p.processing_times, &p.weights)?;
    if p.due_dates.len() != p.weights.len() {
        return Err("due_dates and weights must describe the same jobs".into());
    }
    if p.due_dates
        .iter()
        .any(|&date| !date.is_finite() || date < 0.0)
    {
        return Err("due dates must be finite and nonnegative".into());
    }
    Ok(())
}

fn on_time(finish: f64, due: f64) -> bool {
    finish <= due || finish - due <= 8.0 * f64::EPSILON * finish
}

fn unserved_weight(p: &Problem, seen: &[bool]) -> f64 {
    0.0 + p
        .weights
        .iter()
        .zip(seen)
        .filter(|(_, &served)| !served)
        .map(|(&weight, _)| weight)
        .sum::<f64>()
}

fn membership(n: usize, s: &Solution) -> Vec<bool> {
    let mut seen = vec![false; n];
    for &job in s.schedule.iter().flatten() {
        seen[job] = true;
    }
    seen
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.schedule.len() != p.machines {
        return Err("schedule must have one row per machine".into());
    }
    let mut seen = vec![false; p.weights.len()];
    for (machine, row) in s.schedule.iter().enumerate() {
        let mut finish = 0.0;
        for &job in row {
            mark_job(&mut seen, job)?;
            finish += duration(&p.processing_times, job, machine);
            if !on_time(finish, p.due_dates[job]) {
                return Err(format!(
                    "job {job} finishes at {finish}, after due date {}",
                    p.due_dates[job]
                ));
            }
        }
    }
    Ok(unserved_weight(p, &seen))
}

fn due_order(p: &Problem) -> Vec<usize> {
    let mut order: Vec<_> = (0..p.weights.len()).collect();
    order.sort_unstable_by(|&a, &b| p.due_dates[a].total_cmp(&p.due_dates[b]).then(a.cmp(&b)));
    order
}

fn greedy(p: &Problem, order: &[usize]) -> Solution {
    let mut schedule = vec![Vec::new(); p.machines];
    let mut loads = vec![0.0; p.machines];
    for &job in order {
        let machine = (0..p.machines)
            .map(|machine| {
                (
                    loads[machine] + duration(&p.processing_times, job, machine),
                    machine,
                )
            })
            .filter(|&(finish, _)| on_time(finish, p.due_dates[job]))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        if let Some((finish, machine)) = machine {
            loads[machine] = finish;
            schedule[machine].push(job);
        }
    }
    Solution { schedule }
}

#[derive(Clone, Copy)]
struct State {
    finish: f64,
    weight: f64,
    predecessor: Option<usize>,
}

fn state_order(a: &State, b: &State) -> std::cmp::Ordering {
    a.finish
        .total_cmp(&b.finish)
        .then(b.weight.total_cmp(&a.weight))
        .then(a.predecessor.cmp(&b.predecessor))
}

// Relax the single-machine subset problem by capping its Pareto frontier.
// For small frontiers this is exact. Time remains fractional throughout.
fn knapsack(
    p: &Problem,
    jobs: &[usize],
    machine: usize,
    budget: &mut Budget,
) -> Option<Vec<usize>> {
    const MAX_STATES: usize = 128;
    let mut frontier = vec![State {
        finish: 0.0,
        weight: 0.0,
        predecessor: None,
    }];
    let mut paths = Vec::new();
    let mut shifted = Vec::new();
    let mut merged = Vec::new();

    for &job in jobs {
        if !budget.tick() {
            return None;
        }
        let length = duration(&p.processing_times, job, machine);
        shifted.clear();
        for state in &frontier {
            let finish = state.finish + length;
            if on_time(finish, p.due_dates[job]) {
                let predecessor = Some(paths.len());
                paths.push((job, state.predecessor));
                shifted.push(State {
                    finish,
                    weight: state.weight + p.weights[job],
                    predecessor,
                });
            }
        }
        // Rounding can give distinct original finishes the same shifted finish.
        for run in shifted.chunk_by_mut(|a, b| a.finish.total_cmp(&b.finish).is_eq()) {
            if run.len() > 1 {
                run.sort_unstable_by(state_order);
            }
        }
        merged.clear();
        let (mut left, mut right) = (0, 0);
        let mut weight = -1.0;
        while left < frontier.len() || right < shifted.len() {
            let state = if right == shifted.len()
                || (left < frontier.len() && state_order(&frontier[left], &shifted[right]).is_le())
            {
                let state = frontier[left];
                left += 1;
                state
            } else {
                let state = shifted[right];
                right += 1;
                state
            };
            if state.weight > weight {
                weight = state.weight;
                merged.push(state);
            }
        }
        std::mem::swap(&mut frontier, &mut merged);
        // Keep the lightest and heaviest states along with evenly spaced
        // alternatives in the order of increasing finish and saved weight.
        if frontier.len() > MAX_STATES {
            let last = frontier.len() - 1;
            let step = MAX_STATES - 1;
            frontier = (0..MAX_STATES)
                .map(|index| frontier[index * last / step])
                .collect();
        }
    }
    let mut row = Vec::new();
    let mut link = frontier.last().unwrap().predecessor;
    while let Some(index) = link {
        let (job, previous) = paths[index];
        row.push(job);
        link = previous;
    }
    row.reverse();
    Some(row)
}

fn consider(
    p: &Problem,
    current: &Solution,
    best: &mut Solution,
    score: &mut f64,
    budget: &mut Budget,
) {
    let value = unserved_weight(p, &membership(p.weights.len(), current));
    if value < *score {
        *score = value;
        best.clone_from(current);
        budget.record(value);
    }
}

struct TinySearch<'a> {
    p: &'a Problem,
    order: &'a [usize],
    identical: bool,
    best: &'a mut Solution,
    score: &'a mut f64,
    budget: &'a mut Budget,
}

impl TinySearch<'_> {
    fn visit(&mut self, depth: usize, late: f64, loads: &mut [f64], current: &mut Solution) {
        if late >= *self.score || !self.budget.tick() {
            return;
        }
        let Some(&job) = self.order.get(depth) else {
            consider(self.p, current, self.best, self.score, self.budget);
            return;
        };
        for machine in 0..self.p.machines {
            let previous = loads[machine];
            if self.identical && loads[..machine].contains(&previous) {
                continue;
            }
            let finish = previous + duration(&self.p.processing_times, job, machine);
            if !on_time(finish, self.p.due_dates[job]) {
                continue;
            }
            loads[machine] = finish;
            current.schedule[machine].push(job);
            self.visit(depth + 1, late, loads, current);
            loads[machine] = previous;
            current.schedule[machine].pop();
            if self.budget.stopped() || *self.score == 0.0 {
                return;
            }
        }
        self.visit(depth + 1, late + self.p.weights[job], loads, current);
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let initial_value = initial.map(|s| check(p, s)).transpose()?;
    if let Some(value) = initial_value {
        budget.record(value);
    }
    if !budget.tick() || (initial.is_some() && budget.construct_only()) {
        return Ok(initial.cloned());
    }

    let order = due_order(p);
    let baseline = greedy(p, &order);
    let baseline_value = unserved_weight(p, &membership(p.weights.len(), &baseline));
    let (mut best, mut score) = match initial.zip(initial_value) {
        Some((start, value)) if value <= baseline_value => (start.clone(), value),
        _ => {
            budget.record(baseline_value);
            (baseline, baseline_value)
        }
    };
    if budget.construct_only() || score == 0.0 {
        return Ok(Some(best));
    }
    if p.weights.len() <= 11 && p.machines <= 6 {
        let mut task = TinySearch {
            p,
            order: &order,
            identical: p.processing_times.iter().all(|row| row.len() == 1),
            best: &mut best,
            score: &mut score,
            budget,
        };
        task.visit(
            0,
            0.0,
            &mut vec![0.0; p.machines],
            &mut Solution {
                schedule: vec![Vec::new(); p.machines],
            },
        );
        return Ok(Some(best));
    }

    let mut current = best.clone();
    let mut seed = budget.seed();
    let mut rank = vec![0; p.weights.len()];
    for (index, &job) in order.iter().enumerate() {
        rank[job] = index;
    }
    // EDD is a feasible canonical order for any on-time subset. Normalize
    // warm-start rows only where the floating-point completion check allows it.
    for (machine, row) in current.schedule.iter_mut().enumerate() {
        let mut sorted = row.clone();
        sorted.sort_unstable_by_key(|&job| rank[job]);
        let mut finish = 0.0;
        if sorted.iter().all(|&job| {
            finish += duration(&p.processing_times, job, machine);
            on_time(finish, p.due_dates[job])
        }) {
            *row = sorted;
        }
    }
    for round in 0..96 {
        if budget.stopped() || score == 0.0 {
            break;
        }
        let mut owner = vec![None; p.weights.len()];
        let offset = if round == 0 {
            0
        } else {
            random(&mut seed) as usize % p.machines
        };
        if round > 0 {
            current.clone_from(&best);
            // Reopen a small set of machines so that a displaced job can move
            // to another row during the same rebuild.
            let reopened = 1 + random(&mut seed) as usize % p.machines.min(3);
            for i in 0..reopened {
                current.schedule[(offset + i) % p.machines].clear();
            }
        }
        for (machine, row) in current.schedule.iter().enumerate() {
            for &job in row {
                owner[job] = Some(machine);
            }
        }
        for index in 0..p.machines {
            let machine = (offset + index) % p.machines;
            // Limit new candidates on very large cases while preserving all
            // jobs already assigned to the row as repair options.
            let added: Vec<_> = order
                .iter()
                .copied()
                .filter(|&job| owner[job].is_none())
                .take(512)
                .collect();
            if added.is_empty() || !budget.tick() {
                break;
            }
            let mut candidates = [current.schedule[machine].as_slice(), &added].concat();
            if candidates.len() > 2_048 {
                continue;
            }
            candidates.sort_unstable_by_key(|&job| rank[job]);
            let Some(row) = knapsack(p, &candidates, machine, budget) else {
                break;
            };
            let old: f64 = current.schedule[machine]
                .iter()
                .map(|&job| p.weights[job])
                .sum();
            let new: f64 = row.iter().map(|&job| p.weights[job]).sum();
            if new > old {
                for &job in &current.schedule[machine] {
                    owner[job] = None;
                }
                for &job in &row {
                    owner[job] = Some(machine);
                }
                current.schedule[machine] = row;
                consider(p, &current, &mut best, &mut score, budget);
            }
            if score == 0.0 {
                break;
            }
        }
        if p.machines == 1 {
            break;
        }
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_frontier_obeys_large_rounded_finish_ties() {
        let p = Problem {
            machines: 1,
            processing_times: vec![vec![0.25], vec![0.5], vec![2.0_f64.powi(52)]],
            weights: vec![1., 2., 5.],
            due_dates: vec![0.5, 0.5, 2.0_f64.powi(52)],
        };
        let mut budget = Budget::new(5., 10, 17);
        assert_eq!(knapsack(&p, &[0, 1, 2], 0, &mut budget), Some(vec![1, 2]));
    }

    fn brute_force(p: &Problem) -> f64 {
        fn visit(p: &Problem, prefix: &mut Vec<usize>, used: u32, best: &mut f64) {
            let n = p.weights.len();
            if prefix.len() < n {
                for job in 0..n {
                    if used & (1 << job) == 0 {
                        prefix.push(job);
                        visit(p, prefix, used | (1 << job), best);
                        prefix.pop();
                    }
                }
                return;
            }
            let choices = p.machines + 1;
            'assignment: for mut assignment in 0..choices.pow(n as u32) {
                let mut loads = vec![0.0; p.machines];
                let mut cost = 0.0;
                for &job in prefix.iter() {
                    let machine = assignment % choices;
                    assignment /= choices;
                    if machine == p.machines {
                        cost += p.weights[job];
                        continue;
                    }
                    let row = &p.processing_times[job];
                    loads[machine] += if row.len() == 1 { row[0] } else { row[machine] };
                    if loads[machine] > p.due_dates[job] {
                        continue 'assignment;
                    }
                }
                *best = best.min(cost);
            }
        }
        let mut best = f64::INFINITY;
        visit(p, &mut Vec::new(), 0, &mut best);
        best
    }

    #[test]
    fn machine_environments_match_permutation_oracle() {
        for processing_times in [
            vec![vec![3.0], vec![5.0], vec![3.0], vec![2.0], vec![0.0]],
            [3.0, 5.0, 3.0, 2.0, 0.0]
                .map(|work| vec![work, work / 2.0])
                .to_vec(),
            vec![
                vec![2.0, 0.5],
                vec![4.0, 2.5],
                vec![1.0, 6.0],
                vec![5.0, 2.0],
                vec![0.0, 0.0],
            ],
        ] {
            let p = Problem {
                machines: 2,
                processing_times,
                weights: vec![5.0, 8.0, 2.0, 4.0, 0.0],
                due_dates: vec![2.0, 3.0, 3.0, 2.0, 0.0],
            };
            let result = solve(&p, None, &mut Budget::new(2.0, 100_000, 41))
                .unwrap()
                .unwrap();
            assert_eq!(check(&p, &result), Ok(brute_force(&p)));
        }
    }

    #[test]
    fn knapsack_replaces_early_light_jobs() {
        let mut durations = vec![vec![1.0]; 12];
        durations[1] = vec![2.0];
        let mut weights = vec![0.0; 12];
        weights[..2].copy_from_slice(&[2.0, 9.0]);
        let mut due_dates = vec![0.0; 12];
        due_dates[..2].copy_from_slice(&[1.0, 2.0]);
        let p = Problem {
            machines: 1,
            processing_times: durations,
            weights,
            due_dates,
        };
        let constructed = greedy(&p, &due_order(&p));
        assert_eq!(check(&p, &constructed), Ok(9.0));
        let result = solve(&p, None, &mut Budget::new(2.0, 100_000, 41))
            .unwrap()
            .unwrap();
        assert_eq!(result.schedule, vec![vec![1]]);
        assert_eq!(check(&p, &result), Ok(2.0));
    }

    #[test]
    fn only_on_time_jobs_may_be_scheduled_and_valid_starts_survive_stops() {
        let p = Problem {
            machines: 2,
            processing_times: vec![vec![0.1], vec![0.2], vec![0.4]],
            weights: vec![2.0, 4.0, 8.0],
            due_dates: vec![0.1, 0.3, 0.39],
        };
        let start = Solution {
            schedule: vec![vec![0, 1], vec![]],
        };
        assert_eq!(check(&p, &start), Ok(8.0));
        let bad = Solution {
            schedule: vec![vec![0, 1], vec![2]],
        };
        assert!(check(&p, &bad).is_err());
        let mut budget = Budget::new(2.0, 0, 0);
        assert!(solve(&p, Some(&bad), &mut budget).is_err());
        let solution = solve(&p, Some(&start), &mut budget).unwrap().unwrap();
        assert_eq!(solution.schedule, start.schedule);
        let bad = Solution {
            schedule: vec![vec![0], vec![0]],
        };
        assert!(check(&p, &bad).is_err());
        let mut malformed = p.clone();
        malformed.due_dates[0] = -1.0;
        assert!(validate(&malformed).is_err());
    }
}
