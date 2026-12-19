//! Parallel-machine scheduling with a total weighted completion-time objective.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

const EXACT_PAIR_JOBS: usize = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub machines: usize,
    pub processing_times: Vec<Vec<f64>>,
    pub weights: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub schedule: Vec<Vec<usize>>,
}

pub(super) fn validate_machine_data(
    machines: usize,
    times: &[Vec<f64>],
    weights: &[f64],
) -> Result<(f64, f64), String> {
    if machines == 0 || machines > 100_000 {
        return Err("machines must be between 1 and 100000".into());
    }
    if times.len() != weights.len() {
        return Err("processing_times and weights must describe the same jobs".into());
    }
    if times.len() > 100_000 || times.len().saturating_mul(machines) > 10_000_000 {
        return Err("too many jobs or machine-job combinations".into());
    }
    let mut total_time = 0.0;
    let mut total_weight = 0.0;
    for (job, (durations, &weight)) in times.iter().zip(weights).enumerate() {
        if durations.len() != 1 && durations.len() != machines {
            return Err(format!("job {job} needs one duration or one per machine"));
        }
        let mut longest = 0.0_f64;
        for &duration in durations {
            if !duration.is_finite() || duration < 0.0 {
                return Err(format!(
                    "processing times for job {job} must be finite and nonnegative"
                ));
            }
            longest = longest.max(duration);
        }
        if !weight.is_finite() || weight < 0.0 {
            return Err(format!(
                "weight for job {job} must be finite and nonnegative"
            ));
        }
        total_time += longest;
        total_weight += weight;
    }
    if !total_time.is_finite() || !total_weight.is_finite() {
        return Err("total processing time or weight exceeds the numeric range".into());
    }
    Ok((total_time, total_weight))
}

pub(super) fn duration(times: &[Vec<f64>], job: usize, machine: usize) -> f64 {
    let row = &times[job];
    row[if row.len() == 1 { 0 } else { machine }]
}

pub(super) fn mark_job(seen: &mut [bool], job: usize) -> Result<(), String> {
    let used = seen
        .get_mut(job)
        .ok_or_else(|| format!("unknown job {job}"))?;
    if std::mem::replace(used, true) {
        return Err(format!("duplicate job {job}"));
    }
    Ok(())
}

pub(super) fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut mixed = *state;
    mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d049bb133111eb);
    mixed ^ (mixed >> 31)
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let (time, weight) = validate_machine_data(p.machines, &p.processing_times, &p.weights)?;
    if !(time * weight).is_finite() {
        return Err("weighted completion time may exceed the numeric range".into());
    }
    Ok(())
}

fn row_cost(p: &Problem, row: &[usize], machine: usize) -> f64 {
    let mut time = 0.0;
    row.iter()
        .map(|&job| {
            time += duration(&p.processing_times, job, machine);
            p.weights[job] * time
        })
        .sum()
}

fn objective(p: &Problem, s: &Solution) -> f64 {
    0.0 + s
        .schedule
        .iter()
        .enumerate()
        .map(|(machine, row)| row_cost(p, row, machine))
        .sum::<f64>()
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.schedule.len() != p.machines {
        return Err("schedule must have one row per machine".into());
    }
    let mut seen = vec![false; p.weights.len()];
    for &job in s.schedule.iter().flatten() {
        mark_job(&mut seen, job)?;
    }
    if let Some(job) = seen.iter().position(|&used| !used) {
        return Err(format!("missing job {job}"));
    }
    Ok(objective(p, s))
}

// Normalize the exact product of two binary floating-point inputs. This is
// only needed when the rounded products compare equal.
fn exact_product(a: f64, b: f64) -> (i32, u128) {
    fn parts(value: f64) -> (i32, u128) {
        let bits = value.to_bits();
        let exponent = ((bits >> 52) & 0x7ff) as i32;
        let fraction = bits & ((1 << 52) - 1);
        if exponent == 0 {
            (-1074, fraction as u128)
        } else {
            (exponent - 1075, ((1 << 52) | fraction) as u128)
        }
    }

    let (a_exp, a_bits) = parts(a);
    let (b_exp, b_bits) = parts(b);
    let product = a_bits * b_bits;
    if product == 0 {
        return (i32::MIN, 0);
    }
    let shift = product.leading_zeros();
    (a_exp + b_exp - shift as i32, product << shift)
}

fn smith_cmp(p: f64, w: f64, q: f64, v: f64) -> Ordering {
    // Put zero-duration jobs first and compare all other jobs by cross-products.
    match (p == 0.0, q == 0.0) {
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (true, true) => Ordering::Equal,
        (false, false) => {
            if p == q {
                return if v == w {
                    Ordering::Equal
                } else {
                    v.total_cmp(&w)
                };
            }
            if v == w {
                return if v == 0.0 {
                    Ordering::Equal
                } else {
                    p.total_cmp(&q)
                };
            }
            let (left, right) = (0.0 + v * p, 0.0 + w * q);
            left.total_cmp(&right)
                .then_with(|| exact_product(v, p).cmp(&exact_product(w, q)))
        }
    }
}

fn smith_sort(p: &Problem, row: &mut [usize], machine: usize) {
    row.sort_unstable_by(|&job, &other| {
        smith_cmp(
            duration(&p.processing_times, job, machine),
            p.weights[job],
            duration(&p.processing_times, other, machine),
            p.weights[other],
        )
        .then(job.cmp(&other))
    });
}

fn interaction(p: &Problem, job: usize, other: usize, machine: usize) -> f64 {
    let times = &p.processing_times;
    (duration(times, job, machine) * p.weights[other])
        .min(duration(times, other, machine) * p.weights[job])
}

// In Smith order every pair contributes the first job's duration times the
// second job's weight. Summing just the incident terms gives an insertion delta.
fn marginal(p: &Problem, row: &[usize], job: usize, machine: usize, omit: usize) -> f64 {
    let own = duration(&p.processing_times, job, machine) * p.weights[job];
    own + row
        .iter()
        .filter(|&&other| other != job && other != omit)
        .map(|&other| interaction(p, job, other, machine))
        .sum::<f64>()
}

fn construct(p: &Problem) -> Solution {
    let mut schedule = vec![Vec::new(); p.machines];
    let fastest: Vec<_> = p
        .processing_times
        .iter()
        .map(|row| row.iter().copied().fold(f64::INFINITY, f64::min))
        .collect();
    let mut order: Vec<_> = (0..p.weights.len()).collect();
    order.sort_unstable_by(|&job, &other| {
        smith_cmp(
            fastest[job],
            p.weights[job],
            fastest[other],
            p.weights[other],
        )
        .then(job.cmp(&other))
    });
    // A compact identical-machine instance admits an O(n log m) list schedule.
    if p.processing_times.iter().all(|row| row.len() == 1) {
        use std::{cmp::Reverse, collections::BinaryHeap};
        #[derive(PartialEq)]
        struct Load(f64);
        impl Eq for Load {}
        impl Ord for Load {
            fn cmp(&self, rhs: &Self) -> Ordering {
                self.0.total_cmp(&rhs.0)
            }
        }
        impl PartialOrd for Load {
            fn partial_cmp(&self, rhs: &Self) -> Option<Ordering> {
                Some(self.cmp(rhs))
            }
        }
        let mut loads: BinaryHeap<_> = (0..p.machines)
            .map(|machine| Reverse((Load(0.0), machine)))
            .collect();
        for job in order {
            let Reverse((Load(load), machine)) = loads.pop().unwrap();
            schedule[machine].push(job);
            loads.push(Reverse((Load(load + fastest[job]), machine)));
        }
    } else {
        // Start with minimum standalone costs on large instances. On small
        // instances, account for all interactions with the jobs already placed.
        let scan_rows = p.weights.len() <= 2_000;
        let mut loads = vec![0.0; p.machines];
        for job in order {
            let machine = (0..p.machines)
                .min_by(|&left, &right| {
                    let cost = |machine: usize| {
                        if scan_rows {
                            marginal(p, &schedule[machine], job, machine, usize::MAX)
                        } else {
                            (loads[machine] + duration(&p.processing_times, job, machine))
                                * p.weights[job]
                        }
                    };
                    cost(left).total_cmp(&cost(right))
                })
                .unwrap();
            loads[machine] += duration(&p.processing_times, job, machine);
            schedule[machine].push(job);
        }
        for (machine, row) in schedule.iter_mut().enumerate() {
            smith_sort(p, row, machine);
        }
    }
    Solution { schedule }
}

fn record(
    p: &Problem,
    candidate: &Solution,
    best: &mut Solution,
    score: &mut f64,
    budget: &mut Budget,
) {
    let value = objective(p, candidate);
    if value < *score {
        *score = value;
        best.clone_from(candidate);
        budget.record(value);
    }
}

// Each subset has one optimal Smith-ordered cost per machine. Filling the two
// complementary subset tables provides a bounded exact two-machine repair.
fn repartition(
    p: &Problem,
    schedule: &mut Solution,
    left: usize,
    right: usize,
    budget: &mut Budget,
) -> bool {
    let mut jobs = schedule.schedule[left].clone();
    jobs.extend(&schedule.schedule[right]);
    if !(2..=EXACT_PAIR_JOBS).contains(&jobs.len()) {
        return false;
    }
    let size = 1usize << jobs.len();
    let mut costs = [vec![0.0; size], vec![0.0; size]];
    for (cost, machine) in costs.iter_mut().zip([left, right]) {
        for mask in 1..size {
            if mask % 32 == 1 && !budget.tick() {
                return false;
            }
            let job = jobs[mask.trailing_zeros() as usize];
            let rest = mask & (mask - 1);
            let mut added = duration(&p.processing_times, job, machine) * p.weights[job];
            let mut bits = rest;
            while bits != 0 {
                added += interaction(p, job, jobs[bits.trailing_zeros() as usize], machine);
                bits &= bits - 1;
            }
            cost[mask] = cost[rest] + added;
        }
    }
    let current = (1usize << schedule.schedule[left].len()) - 1;
    let mut best = current;
    let mut score = costs[0][current] + costs[1][size - 1 - current];
    for mask in 0..size {
        if mask % 32 == 0 && !budget.tick() {
            break;
        }
        let value = costs[0][mask] + costs[1][size - 1 - mask];
        if value < score {
            best = mask;
            score = value;
        }
    }
    if best == current {
        return false;
    }
    let (mut a, mut b) = (Vec::new(), Vec::new());
    for (index, job) in jobs.into_iter().enumerate() {
        if best & (1 << index) == 0 {
            b.push(job);
        } else {
            a.push(job);
        }
    }
    smith_sort(p, &mut a, left);
    smith_sort(p, &mut b, right);
    let prior =
        row_cost(p, &schedule.schedule[left], left) + row_cost(p, &schedule.schedule[right], right);
    if row_cost(p, &a, left) + row_cost(p, &b, right) >= prior {
        return false;
    }
    (schedule.schedule[left], schedule.schedule[right]) = (a, b);
    true
}

fn relocate_or_exchange(
    p: &Problem,
    schedule: &mut Solution,
    left: usize,
    right: usize,
    budget: &mut Budget,
) -> bool {
    let (a, b) = (&schedule.schedule[left], &schedule.schedule[right]);
    let mut best = None;
    let mut change = 0.0;
    for (source, target, source_machine, target_machine) in
        [(a, b, left, right), (b, a, right, left)]
    {
        for (i, &job) in source.iter().enumerate() {
            if !budget.tick() {
                break;
            }
            let loss = marginal(p, source, job, source_machine, usize::MAX);
            let gain = marginal(p, target, job, target_machine, usize::MAX);
            if gain - loss < change {
                best = Some((source_machine, target_machine, i, None));
                change = gain - loss;
            }
            if source_machine != left {
                continue;
            }
            for (j, &other) in target.iter().enumerate() {
                if !budget.tick() {
                    break;
                }
                let removed = loss + marginal(p, target, other, target_machine, usize::MAX);
                let added = marginal(p, source, other, source_machine, job)
                    + marginal(p, target, job, target_machine, other);
                if added - removed < change {
                    best = Some((source_machine, target_machine, i, Some(j)));
                    change = added - removed;
                }
            }
        }
    }
    let Some((source, target, i, j)) = best else {
        return false;
    };
    let (mut a, mut b) = (
        schedule.schedule[source].clone(),
        schedule.schedule[target].clone(),
    );
    let job = a.swap_remove(i);
    if let Some(j) = j {
        a.push(b.swap_remove(j));
    }
    b.push(job);
    smith_sort(p, &mut a, source);
    smith_sort(p, &mut b, target);
    let prior = row_cost(p, &schedule.schedule[source], source)
        + row_cost(p, &schedule.schedule[target], target);
    if row_cost(p, &a, source) + row_cost(p, &b, target) >= prior {
        return false;
    }
    (schedule.schedule[source], schedule.schedule[target]) = (a, b);
    true
}

fn enumerate(
    p: &Problem,
    next: usize,
    partial: f64,
    candidate: &mut Solution,
    best: &mut Solution,
    score: &mut f64,
    budget: &mut Budget,
) {
    if partial >= *score || !budget.tick() {
        return;
    }
    if next == p.weights.len() {
        let mut candidate = candidate.clone();
        for (machine, row) in candidate.schedule.iter_mut().enumerate() {
            smith_sort(p, row, machine);
        }
        record(p, &candidate, best, score, budget);
        return;
    }
    let identical = p.processing_times.iter().all(|row| row.len() == 1);
    for machine in 0..p.machines {
        let row = &mut candidate.schedule[machine];
        let step = marginal(p, row, next, machine, usize::MAX);
        let was_empty = row.is_empty();
        row.push(next);
        enumerate(p, next + 1, partial + step, candidate, best, score, budget);
        candidate.schedule[machine].pop();
        if budget.stopped() || (identical && was_empty) {
            break;
        }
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
    let constructed = construct(p);
    let constructed_value = objective(p, &constructed);
    let (mut best, mut score) = match initial.zip(initial_value) {
        Some((start, score)) if score <= constructed_value => (start.clone(), score),
        _ => {
            budget.record(constructed_value);
            (constructed, constructed_value)
        }
    };
    if budget.construct_only() || score == 0.0 {
        return Ok(Some(best));
    }

    let mut current = best.clone();
    for (machine, row) in current.schedule.iter_mut().enumerate() {
        smith_sort(p, row, machine);
    }
    record(p, &current, &mut best, &mut score, budget);
    if p.machines == 1 {
        return Ok(Some(best));
    }
    if p.weights.len() <= 10 && p.machines <= 8 {
        let mut candidate = Solution {
            schedule: vec![Vec::new(); p.machines],
        };
        enumerate(p, 0, 0.0, &mut candidate, &mut best, &mut score, budget);
        return Ok(Some(best));
    }

    let mut seed = budget.seed();
    let pair_count = p.machines.saturating_mul(p.machines - 1) / 2;
    let tries = pair_count.min(256);
    let rounds = match p.machines {
        // The pair table cannot cover these instances. Try a few diversifying
        // starts after the initial single-move and swap descent.
        2 if (EXACT_PAIR_JOBS + 1..=64).contains(&p.weights.len()) => 9,
        2 => 1,
        _ => 128,
    };
    for round in 0..rounds {
        if budget.stopped() {
            break;
        }
        if round > 0 {
            if p.machines == 2 && !budget.tick() {
                break;
            }
            current.clone_from(&best);
            for _ in 0..3 {
                let source = random(&mut seed) as usize % p.machines;
                let target = if p.machines == 2 {
                    1 - source
                } else {
                    random(&mut seed) as usize % p.machines
                };
                if source == target || current.schedule[source].is_empty() {
                    continue;
                }
                let index = random(&mut seed) as usize % current.schedule[source].len();
                let job = current.schedule[source].swap_remove(index);
                current.schedule[target].push(job);
                smith_sort(p, &mut current.schedule[source], source);
                smith_sort(p, &mut current.schedule[target], target);
            }
        }
        for _ in 0..12 {
            let mut improved = false;
            let (mut left, mut right) = (0, 1);
            for _ in 0..tries {
                if !budget.tick() {
                    break;
                }
                let (a, b) = if pair_count <= tries {
                    let pair = (left, right);
                    right += 1;
                    if right == p.machines {
                        left += 1;
                        right = left + 1;
                    }
                    pair
                } else {
                    let a = random(&mut seed) as usize % p.machines;
                    let b = (a + 1 + random(&mut seed) as usize % (p.machines - 1)) % p.machines;
                    (a, b)
                };
                if repartition(p, &mut current, a, b, budget)
                    || relocate_or_exchange(p, &mut current, a, b, budget)
                {
                    improved = true;
                    record(p, &current, &mut best, &mut score, budget);
                }
            }
            if !improved {
                break;
            }
        }
    }
    Ok(Some(best))
}

#[cfg(test)]
mod tests {
    use super::*;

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
            for mut assignment in 0..p.machines.pow(n as u32) {
                let mut loads = vec![0.0; p.machines];
                let mut cost = 0.0;
                for &job in prefix.iter() {
                    let machine = assignment % p.machines;
                    assignment /= p.machines;
                    let row = &p.processing_times[job];
                    loads[machine] += if row.len() == 1 { row[0] } else { row[machine] };
                    cost += loads[machine] * p.weights[job];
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
            vec![vec![5.0], vec![0.0], vec![3.0], vec![4.0], vec![2.0]],
            [5.0, 0.0, 3.0, 4.0, 2.0]
                .map(|work| vec![work, work / 2.0, work / 4.0])
                .to_vec(),
            vec![
                vec![1.0, 4.0, 2.0],
                vec![0.0, 8.0, 2.0],
                vec![2.0, 3.0, 0.5],
                vec![8.0, 1.0, 2.5],
                vec![2.0, 1.5, 3.0],
            ],
        ] {
            let p = Problem {
                machines: 3,
                processing_times,
                weights: vec![3.0, 9.0, 0.0, 5.0, 2.0],
            };
            let result = solve(&p, None, &mut Budget::new(2.0, 100_000, 41))
                .unwrap()
                .unwrap();
            assert_eq!(check(&p, &result), Ok(brute_force(&p)));
        }
    }

    #[test]
    fn smith_order_handles_underflowing_cross_products() {
        assert_eq!(smith_cmp(1e-200, 1e-200, 2e-200, 3e-200), Ordering::Greater);
        assert_eq!(smith_cmp(2e-200, 3e-200, 1e-200, 1e-200), Ordering::Less);
    }

    #[test]
    fn two_machine_restarts_escape_a_move_and_swap_minimum() {
        let p = Problem {
            machines: 2,
            processing_times: [
                55., 25., 49., 57., 27., 3., 17., 33., 32., 26., 59., 51., 54., 20., 31., 23.,
            ]
            .map(|duration| vec![duration, 2.0 * duration])
            .to_vec(),
            weights: vec![
                19., 7., 17., 5., 10., 5., 4., 20., 9., 18., 23., 20., 5., 10., 4., 24.,
            ],
        };
        let mut budget = Budget::new(2.0, 464, 41);
        let first = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(budget.moves(), 464);
        assert_eq!(check(&p, &first), Ok(30_001.0));

        let improved = solve(&p, None, &mut Budget::new(2.0, 10_000, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &improved), Ok(29_950.0));
    }

    #[test]
    fn pair_repartition_matches_permutations() {
        let p = Problem {
            machines: 2,
            processing_times: vec![
                vec![2.0, 15.0],
                vec![15.0, 2.0],
                vec![3.0, 4.0],
                vec![5.0, 2.0],
                vec![2.0, 3.0],
            ],
            weights: vec![9.0, 6.0, 2.0, 3.0, 4.0],
        };
        let mut candidate = Solution {
            schedule: vec![vec![1, 2], vec![0, 3, 4]],
        };
        for (machine, row) in candidate.schedule.iter_mut().enumerate() {
            smith_sort(&p, row, machine);
        }
        assert!(repartition(
            &p,
            &mut candidate,
            0,
            1,
            &mut Budget::new(1.0, 10_000, 41)
        ));
        assert_eq!(check(&p, &candidate), Ok(brute_force(&p)));
    }

    #[test]
    fn checks_original_order_and_preserves_valid_start_when_stopped() {
        let p = Problem {
            machines: 3,
            processing_times: vec![vec![4.0], vec![0.0], vec![2.0]],
            weights: vec![0.0, 1.0, 3.0],
        };
        let start = Solution {
            schedule: vec![vec![0, 1, 2], vec![], vec![]],
        };
        assert_eq!(check(&p, &start), Ok(22.0));
        let bad = Solution {
            schedule: vec![vec![0, 2], vec![], vec![2]],
        };
        let mut budget = Budget::new(2.0, 0, 0);
        assert!(check(&p, &bad).is_err());
        assert!(solve(&p, Some(&bad), &mut budget).is_err());
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
        let solution = solve(&p, Some(&start), &mut budget).unwrap().unwrap();
        assert_eq!(solution.schedule, start.schedule);
        let mut bad = p.clone();
        bad.processing_times[1].push(1.0);
        assert!(validate(&bad).is_err());
        bad.processing_times[1] = vec![f64::MAX];
        assert!(validate(&bad).is_err());
    }
}
