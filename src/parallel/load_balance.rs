//! Workload balancing on identical parallel machines.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BinaryHeap};

const MAX_MACHINES: usize = 1_000_000;
const MAX_SUBSET_TARGET: usize = 262_144;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub processing_times: Vec<u64>,
    pub machines: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub assignment: Vec<Vec<usize>>,
}

fn total(p: &Problem) -> Result<u64, String> {
    if p.machines == 0 || p.machines > MAX_MACHINES {
        return Err(format!("machines must be between 1 and {MAX_MACHINES}"));
    }
    p.processing_times.iter().try_fold(0u64, |sum, &time| {
        if time == 0 {
            return Err("processing times must be positive".into());
        }
        sum.checked_add(time)
            .ok_or_else(|| "total processing time exceeds u64".into())
    })
}

pub fn validate(p: &Problem) -> Result<(), String> {
    total(p).map(|_| ())
}

fn loads(p: &Problem, s: &Solution) -> Result<Vec<u64>, String> {
    if s.assignment.len() != p.machines {
        return Err("assignment must have one row per machine".into());
    }
    let mut seen = vec![false; p.processing_times.len()];
    let mut loads = Vec::with_capacity(p.machines);
    for row in &s.assignment {
        let mut load = 0;
        for &job in row {
            let Some(seen) = seen.get_mut(job) else {
                return Err(format!("unknown job {job}"));
            };
            if std::mem::replace(seen, true) {
                return Err(format!("duplicate job {job}"));
            }
            load += p.processing_times[job];
        }
        loads.push(load);
    }
    if let Some(job) = seen.iter().position(|&seen| !seen) {
        return Err(format!("missing job {job}"));
    }
    Ok(loads)
}

fn objective(loads: &[u64], total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    // Scale the deviation by the machine count before converting to float.
    // This avoids cancellation when both a load and the mean are large.
    let machines = loads.len() as u128;
    let total = total as u128;
    loads
        .iter()
        .map(|&load| {
            let delta = (load as u128 * machines).abs_diff(total) as f64;
            (delta / total as f64).powi(2)
        })
        .sum::<f64>()
        .sqrt()
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let total = total(p)?;
    Ok(objective(&loads(p, s)?, total))
}

fn square(load: u64) -> u128 {
    (load as u128).pow(2)
}

fn score(loads: &[u64]) -> u128 {
    loads.iter().map(|&load| square(load)).sum()
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

fn list_schedule(p: &Problem, order: &[usize]) -> (Solution, Vec<u64>) {
    let active = p.machines.min(order.len());
    let mut queue = BinaryHeap::from_iter((0..active).map(|m| Reverse((0u64, m))));
    let mut assignment = vec![Vec::new(); p.machines];
    let mut loads = vec![0; p.machines];
    for &job in order {
        let Reverse((load, machine)) = queue.pop().unwrap();
        assignment[machine].push(job);
        let load = load + p.processing_times[job];
        loads[machine] = load;
        queue.push(Reverse((load, machine)));
    }
    (Solution { assignment }, loads)
}

// Find an exact split of a pair by difference to half its combined load.
// Updating words high to low means a job cannot reach a sum twice.
fn subset_split(
    times: &[u64],
    jobs: &[usize],
    combined: u64,
    budget: &mut Budget,
) -> Option<(Vec<usize>, Vec<usize>, u64)> {
    let factor = jobs.iter().fold(0, |d, &job| gcd(d, times[job]));
    if factor == 0 {
        return None;
    }
    let half = combined / factor / 2;
    if half > MAX_SUBSET_TARGET as u64 {
        return None;
    }
    let target = half as usize;
    let last = target / 64;
    let tail = u64::MAX >> (63 - target % 64);
    let mut reached = vec![0u64; last + 1];
    reached[0] = 1;
    let mut predecessor = vec![0; target + 1];
    let mut active = 0;

    for (index, &job) in jobs.iter().enumerate() {
        if !budget.tick() {
            return None;
        }
        let length = times[job] / factor;
        if length > half {
            continue;
        }
        let length = length as usize;
        let (whole, part) = (length / 64, length % 64);
        active = target.min(active + length);
        let upper = active / 64;
        for dest in (whole..=upper).rev() {
            let source = dest - whole;
            let mut shift = reached[source] << part;
            if part != 0 && source > 0 {
                shift |= reached[source - 1] >> (64 - part);
            }
            if dest == last {
                shift &= tail;
            }
            let mut fresh = shift & !reached[dest];
            reached[dest] |= shift;
            while fresh != 0 {
                predecessor[64 * dest + fresh.trailing_zeros() as usize] = index;
                fresh &= fresh - 1;
            }
        }
        if reached[last] & (1u64 << (target % 64)) != 0 {
            break;
        }
    }

    let word_index = reached.iter().rposition(|&word| word != 0).unwrap();
    let mut sum = 64 * word_index + 63 - reached[word_index].leading_zeros() as usize;
    let load = sum as u64 * factor;
    let mut left = vec![false; jobs.len()];
    while sum != 0 {
        let index = predecessor[sum];
        left[index] = true;
        sum -= (times[jobs[index]] / factor) as usize;
    }
    let (left, right) = jobs
        .iter()
        .copied()
        .enumerate()
        .partition::<Vec<_>, _>(|(index, _)| left[*index]);
    Some((
        left.into_iter().map(|(_, job)| job).collect(),
        right.into_iter().map(|(_, job)| job).collect(),
        load,
    ))
}

fn improve_pair(
    p: &Problem,
    assignment: &mut [Vec<usize>],
    loads: &mut [u64],
    (a, b): (usize, usize),
    budget: &mut Budget,
) -> bool {
    let (low, high) = (loads[a], loads[b]);
    let combined = low + high;
    let delta = high - low;
    if delta <= 1 {
        return false;
    }
    let jobs: Vec<_> = assignment[a]
        .iter()
        .chain(&assignment[b])
        .copied()
        .collect();
    if let Some((left, right, load)) = subset_split(&p.processing_times, &jobs, combined, budget) {
        if load <= low {
            return false;
        }
        (assignment[a], assignment[b]) = (left, right);
        (loads[a], loads[b]) = (load, combined - load);
        return true;
    }

    // For large load values try a move or a swap without allocating a table.
    let mut best = None;
    let mut best_gap = delta;
    for (index, &job) in assignment[b].iter().enumerate() {
        if !budget.tick() {
            break;
        }
        let duration = p.processing_times[job];
        let gap = (delta as i128 - 2 * duration as i128).unsigned_abs();
        if gap < best_gap as u128 {
            best = Some((index, None, duration));
            best_gap = gap as u64;
        }
        for (other_index, &other_job) in assignment[a].iter().enumerate() {
            if !budget.tick() {
                break;
            }
            let other_duration = p.processing_times[other_job];
            if duration <= other_duration {
                continue;
            }
            let transfer = duration - other_duration;
            let gap = (delta as i128 - 2 * transfer as i128).unsigned_abs();
            if gap < best_gap as u128 {
                best = Some((index, Some(other_index), transfer));
                best_gap = gap as u64;
            }
        }
        if budget.stopped() || best_gap <= 1 {
            break;
        }
    }
    if let Some((index, other_index, transfer)) = best {
        let job = assignment[b].swap_remove(index);
        if let Some(other_index) = other_index {
            let other_job = std::mem::replace(&mut assignment[a][other_index], job);
            assignment[b].push(other_job);
        } else {
            assignment[a].push(job);
        }
        (loads[a], loads[b]) = (low + transfer, high - transfer);
        return true;
    }
    false
}

struct Incumbent {
    solution: Solution,
    score: u128,
}

impl Incumbent {
    fn consider(
        &mut self,
        assignment: &[Vec<usize>],
        loads: &[u64],
        total: u64,
        budget: &mut Budget,
    ) {
        let new_score = score(loads);
        if new_score < self.score {
            self.solution.assignment.clone_from_slice(assignment);
            self.score = new_score;
            budget.record(objective(loads, total));
        }
    }
}

struct Enumeration<'a> {
    p: &'a Problem,
    order: &'a [usize],
    total: u64,
    bound: u128,
}

impl Enumeration<'_> {
    fn visit(
        &self,
        depth: usize,
        rows: &mut [Vec<usize>],
        loads: &mut [u64],
        best: &mut Incumbent,
        budget: &mut Budget,
    ) {
        if best.score == self.bound || !budget.tick() || score(loads) >= best.score {
            return;
        }
        if depth == self.order.len() {
            best.consider(rows, loads, self.total, budget);
            return;
        }
        let job = self.order[depth];
        for machine in 0..rows.len() {
            let old_load = loads[machine];
            if loads[..machine].contains(&old_load) {
                continue;
            }
            budget.decision(4, job as u64, machine as u64);
            rows[machine].push(job);
            loads[machine] += self.p.processing_times[job];
            self.visit(depth + 1, rows, loads, best, budget);
            loads[machine] = old_load;
            rows[machine].pop();
            if best.score == self.bound || budget.stopped() || old_load == 0 {
                return;
            }
        }
    }
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d049bb133111eb);
    mixed ^ (mixed >> 31)
}

// Perturb at most three machines, preserving every job and leaving the
// incumbent untouched. Repair the result with the same two-machine search.
fn perturb(p: &Problem, rows: &mut [Vec<usize>], loads: &mut [u64], state: &mut u64) {
    let mut selected = Vec::new();
    let first = random(state) as usize % rows.len();
    selected.push(first);
    for offset in 1..rows.len().min(3) {
        let mut machine = random(state) as usize % (rows.len() - offset);
        selected.sort_unstable();
        for &used in &selected {
            if machine >= used {
                machine += 1;
            }
        }
        selected.push(machine);
    }
    let mut jobs = Vec::new();
    for &machine in &selected {
        jobs.append(&mut rows[machine]);
        loads[machine] = 0;
    }
    // Mostly keep LPT order while changing the outcome for nearly equal jobs.
    let spread = jobs
        .iter()
        .map(|&job| p.processing_times[job])
        .max()
        .unwrap_or(1)
        / 8
        + 1;
    let mut keys: Vec<_> = jobs
        .into_iter()
        .map(|job| {
            (
                p.processing_times[job] as u128 + (random(state) % spread) as u128,
                job,
            )
        })
        .collect();
    keys.sort_unstable_by_key(|&(key, job)| (Reverse(key), job));
    for (_, job) in keys {
        let machine = *selected
            .iter()
            .min_by_key(|&&machine| loads[machine])
            .unwrap();
        rows[machine].push(job);
        loads[machine] += p.processing_times[job];
    }
}

/// Exact, transactionally applied neighborhood for small triples. The untouched
/// machines contribute a constant to the squared objective.
fn optimize_triple(
    p: &Problem,
    rows: &mut [Vec<usize>],
    loads: &mut [u64],
    indices: [usize; 3],
    budget: &mut Budget,
) -> bool {
    let n: usize = indices.iter().map(|&i| rows[i].len()).sum();
    if !(3..=12).contains(&n) {
        return false;
    }
    let mut jobs: Vec<_> = indices
        .iter()
        .flat_map(|&i| rows[i].iter().copied())
        .collect();
    jobs.sort_unstable_by_key(|&j| (Reverse(p.processing_times[j]), j));
    let total = indices.iter().map(|&i| loads[i]).sum::<u64>();
    let mean = total / 3;
    let bound = square(mean) * (3 - total % 3) as u128 + square(mean + 1) * (total % 3) as u128;
    let old = indices.iter().map(|&i| square(loads[i])).sum::<u128>();
    if bound == old {
        return false;
    }
    // Keep trial incumbents local so their objectives never enter the full trace.
    struct Triple<'a> {
        p: &'a Problem,
        jobs: &'a [usize],
        bound: u128,
        best: u128,
        chosen: [usize; 12],
        current: [usize; 12],
        loads: [u64; 3],
    }
    impl Triple<'_> {
        fn visit(&mut self, k: usize, b: &mut Budget) {
            if !b.tick() {
                return;
            }
            let value = score(&self.loads);
            if value >= self.best {
                return;
            }
            if k == self.jobs.len() {
                self.chosen = self.current;
                self.best = value;
                return;
            }
            let len = self.p.processing_times[self.jobs[k]];
            for i in 0..3 {
                if self.loads[..i].contains(&self.loads[i]) {
                    continue;
                }
                self.loads[i] += len;
                self.current[k] = i;
                self.visit(k + 1, b);
                self.loads[i] -= len;
                if self.best == self.bound || b.stopped() {
                    return;
                }
            }
        }
    }
    let mut search = Triple {
        p,
        jobs: &jobs,
        bound,
        best: old,
        chosen: [0; 12],
        current: [0; 12],
        loads: [0; 3],
    };
    search.visit(0, budget);
    if search.best >= old {
        return false;
    }
    for i in indices {
        rows[i].clear();
        loads[i] = 0;
    }
    for (k, &j) in jobs.iter().enumerate() {
        let m = indices[search.chosen[k]];
        rows[m].push(j);
        loads[m] += p.processing_times[j];
        budget.decision(5, j as u64, m as u64);
    }
    true
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let total = total(p)?;
    let mut best = if let Some(s) = initial {
        let loads = loads(p, s)?;
        budget.record(objective(&loads, total));
        Some(Incumbent {
            solution: s.clone(),
            score: score(&loads),
        })
    } else {
        None
    };
    if !budget.tick() || (best.is_some() && budget.construct_only()) {
        return Ok(best.map(|best| best.solution));
    }

    let mut order: Vec<_> = (0..p.processing_times.len()).collect();
    order.sort_unstable_by_key(|&job| (Reverse(p.processing_times[job]), job));
    let (solution, greedy_loads) = list_schedule(p, &order);
    for (machine, jobs) in solution.assignment.iter().enumerate() {
        for &job in jobs {
            budget.decision(1, job as u64, machine as u64);
        }
    }
    if best
        .as_ref()
        .is_none_or(|best| score(&greedy_loads) < best.score)
    {
        budget.record(objective(&greedy_loads, total));
        best = Some(Incumbent {
            solution,
            score: score(&greedy_loads),
        });
    }
    let mut best = best.unwrap();
    if budget.construct_only() || p.machines == 1 || p.machines >= order.len() {
        return Ok(Some(best.solution));
    }

    let factor = p.processing_times.iter().copied().fold(0, gcd);
    let units = total / factor;
    let remainder = units % p.machines as u64;
    let floor = units / p.machines as u64 * factor;
    let ceiling_score = if remainder == 0 {
        0
    } else {
        square(floor + factor)
    };
    let bound =
        square(floor) * (p.machines as u64 - remainder) as u128 + ceiling_score * remainder as u128;
    if best.score == bound {
        return Ok(Some(best.solution));
    }

    if order.len() <= 10 && p.machines > 2 {
        let task = Enumeration {
            p,
            order: &order,
            total,
            bound,
        };
        task.visit(
            0,
            &mut vec![Vec::new(); p.machines],
            &mut vec![0; p.machines],
            &mut best,
            budget,
        );
        return Ok(Some(best.solution));
    }

    let mut state = budget.seed();
    let mut rows = best.solution.assignment.clone();
    let mut machine_loads = loads(p, &best.solution)?;
    let rounds = match p.machines {
        2 if units / 2 > MAX_SUBSET_TARGET as u64 && (11..=128).contains(&order.len()) => 9,
        2 => 1,
        _ => 65,
    };
    for round in 0..rounds {
        if budget.stopped() || best.score == bound {
            break;
        }
        if round > 0 {
            if p.machines == 2 && !budget.tick() {
                break;
            }
            rows.clone_from_slice(&best.solution.assignment);
            machine_loads = loads(p, &best.solution)?;
            perturb(p, &mut rows, &mut machine_loads, &mut state);
        }
        for _ in 0..64 {
            let mut ranking: Vec<_> = (0..p.machines).collect();
            ranking.sort_unstable_by_key(|&machine| (machine_loads[machine], machine));
            let mut improved = false;
            // Choose the widest load gaps first, then update the ranking.
            'pairs: for offset in (1..ranking.len()).rev() {
                for i in 0..ranking.len() - offset {
                    if !budget.tick() {
                        break 'pairs;
                    }
                    let pair = (ranking[i], ranking[i + offset]);
                    let changed = improve_pair(p, &mut rows, &mut machine_loads, pair, budget);
                    budget.decision(if changed { 3 } else { 2 }, pair.0 as u64, pair.1 as u64);
                    if changed {
                        improved = true;
                        best.consider(&rows, &machine_loads, total, budget);
                        break 'pairs;
                    }
                }
            }
            if !improved && p.machines >= 3 && round < 4 && !budget.stopped() {
                let middle = 1 + round % (p.machines - 2);
                if optimize_triple(
                    p,
                    &mut rows,
                    &mut machine_loads,
                    [ranking[0], ranking[middle], ranking[p.machines - 1]],
                    budget,
                ) {
                    best.consider(&rows, &machine_loads, total, budget);
                    improved = true;
                }
            }
            if !improved || best.score == bound || budget.stopped() {
                break;
            }
        }
    }
    Ok(Some(best.solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_words_preserve_subset_traceback_across_boundaries() {
        let times = [1, 63, 64, 65, 43, 131, 17];
        let jobs: Vec<_> = (0..times.len()).collect();
        for rotation in 0..jobs.len() {
            let mut jobs = jobs.clone();
            jobs.rotate_left(rotation);
            let total: u64 = times.iter().sum();
            let half = total as usize / 2;
            let mut traces = vec![None; half + 1];
            traces[0] = Some(Vec::new());
            // Snapshot each prefix and retain the first witness to hit a sum.
            for &job in &jobs {
                for (sum, path) in traces.clone().into_iter().enumerate() {
                    let destination = sum + times[job] as usize;
                    if destination <= half && traces[destination].is_none() {
                        if let Some(mut path) = path {
                            path.push(job);
                            traces[destination] = Some(path);
                        }
                    }
                }
                if traces[half].is_some() {
                    break;
                }
            }
            let (load, expected) = traces
                .into_iter()
                .enumerate()
                .rev()
                .find_map(|(load, path)| path.map(|path| (load, path)))
                .unwrap();
            let mut budget = Budget::new(5., 100, 17);
            let (left, right, actual) = subset_split(&times, &jobs, total, &mut budget).unwrap();
            assert_eq!(actual, load as u64);
            assert_eq!(left, expected);
            assert_eq!(left.len() + right.len(), jobs.len());
        }
    }

    #[test]
    fn fixed_outside_machine_and_interrupted_triple() {
        let p = Problem {
            processing_times: vec![8, 7, 6, 5, 4, 3, 3, 2, 1, 8, 9],
            machines: 4,
        };
        let mut rows = vec![vec![0, 1, 2, 3, 4, 5, 6, 7, 8], vec![], vec![], vec![9, 10]];
        let mut values = vec![39, 0, 0, 17];
        let original = rows.clone();
        assert!(!optimize_triple(
            &p,
            &mut rows,
            &mut values,
            [0, 1, 2],
            &mut Budget::new(2., 2, 41)
        ));
        assert_eq!(rows, original);
        assert!(optimize_triple(
            &p,
            &mut rows,
            &mut values,
            [0, 1, 2],
            &mut Budget::new(2., 100000, 41)
        ));
        assert_eq!(values, vec![13, 13, 13, 17]);
        assert_eq!(rows[3], original[3]);
        assert!(check(&p, &Solution { assignment: rows }).is_ok());
    }

    #[test]
    fn subset_table_matches_exhaustive_masks() {
        let durations = [17, 37, 64, 65, 121, 121, 256, 260];
        for n in 1..=durations.len() {
            let times = &durations[..n];
            let total: u64 = times.iter().sum();
            let jobs: Vec<_> = (0..n).collect();
            let mut budget = Budget::new(2.0, 2_000, 4);
            let (left, right, found) = subset_split(times, &jobs, total, &mut budget).unwrap();
            let mut recovered = [left.clone(), right].concat();
            recovered.sort_unstable();
            assert_eq!(recovered, jobs);
            assert_eq!(left.iter().map(|&j| times[j]).sum::<u64>(), found);
            let oracle = (0..(1usize << n))
                .map(|mask| {
                    (0..n)
                        .filter(|j| mask & (1 << j) != 0)
                        .map(|j| times[j])
                        .sum::<u64>()
                })
                .filter(|sum| *sum <= total / 2)
                .max()
                .unwrap();
            assert_eq!(found, oracle);
        }
    }

    #[test]
    fn tiny_three_machines_matches_assignments() {
        let p = Problem {
            processing_times: vec![24, 18, 15, 14, 10, 9, 2],
            machines: 3,
        };
        let total = p.processing_times.iter().sum::<u64>();
        let oracle = (0..3usize.pow(p.processing_times.len() as u32))
            .map(|mut id| {
                let mut loads = [0, 0, 0];
                for &time in &p.processing_times {
                    loads[id % 3] += time;
                    id /= 3;
                }
                let mean = total as f64 / 3.0;
                loads
                    .iter()
                    .map(|&load| (load as f64 - mean).powi(2))
                    .sum::<f64>()
                    .sqrt()
                    / mean
            })
            .reduce(f64::min)
            .unwrap();
        let mut budget = Budget::new(2.0, 10_000, 0);
        let solution = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!((check(&p, &solution).unwrap() - oracle).abs() < 1e-14);
    }

    #[test]
    fn exact_pair_improves_lpt() {
        let p = Problem {
            processing_times: vec![8, 7, 6, 5, 4],
            machines: 2,
        };
        let mut budget = Budget::new(2.0, 10_000, 0).construction();
        let lpt = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &lpt).unwrap() > 0.0);
        let mut budget = Budget::new(2.0, 10_000, 0);
        let solution = solve(&p, Some(&lpt), &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &solution), Ok(0.0));
    }

    #[test]
    fn rejects_bad_certificate_and_retains_warm_start_when_stopped() {
        let p = Problem {
            processing_times: vec![3, 3, 8],
            machines: 3,
        };
        let good = Solution {
            assignment: vec![vec![2], vec![], vec![1, 0]],
        };
        let bad = Solution {
            assignment: vec![vec![2], vec![1], vec![1]],
        };
        let mut budget = Budget::new(2.0, 0, 0);
        assert!(check(&p, &good).is_ok());
        assert!(check(&p, &bad).is_err());
        assert!(solve(&p, Some(&bad), &mut budget).is_err());
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
        let retained = solve(&p, Some(&good), &mut budget).unwrap().unwrap();
        assert_eq!(retained.assignment, good.assignment);
        assert!(validate(&Problem {
            processing_times: vec![u64::MAX, 1],
            machines: 2
        })
        .is_err());
    }
}
