//! Total weighted tardiness on identical parallel machines.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap},
};

const MAX_MACHINES: usize = 1_000_000;
const UNREACHABLE: u128 = u128::MAX;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub processing_time: u64,
    pub weight: u64,
    pub due_date: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub jobs: Vec<Job>,
    pub machines: usize,
    pub horizon: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledJob {
    pub job: usize,
    pub start_time: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub schedule: Vec<Vec<ScheduledJob>>,
}

fn tardiness(job: &Job, end: u64) -> u128 {
    (end as i128 - job.due_date as i128).max(0) as u128
}

pub(super) fn penalty(job: &Job, end: u64) -> u128 {
    job.weight as u128 * tardiness(job, end)
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.machines == 0 || p.machines > MAX_MACHINES {
        return Err(format!("machines must be between 1 and {MAX_MACHINES}"));
    }
    let mut total = 0u64;
    let mut bound = 0u128;
    for job in &p.jobs {
        if job.processing_time == 0 {
            return Err("processing times must be positive".into());
        }
        total = total
            .checked_add(job.processing_time)
            .ok_or("total processing time exceeds u64")?;
        let cost = (job.weight as u128)
            .checked_mul(tardiness(job, p.horizon))
            .ok_or("maximum tardiness cost exceeds supported range")?;
        bound = bound
            .checked_add(cost)
            .filter(|&value| value != UNREACHABLE)
            .ok_or("maximum tardiness cost exceeds supported range")?;
    }
    Ok(())
}

pub(super) fn evaluate(p: &Problem, s: &Solution) -> Result<u128, String> {
    if s.schedule.len() != p.machines {
        return Err("schedule must have one row per machine".into());
    }
    let mut seen = vec![false; p.jobs.len()];
    let mut cost = 0;
    for row in &s.schedule {
        let mut end = 0;
        for entry in row {
            let Some(job) = p.jobs.get(entry.job) else {
                return Err(format!("unknown job {}", entry.job));
            };
            if std::mem::replace(&mut seen[entry.job], true) {
                return Err(format!("duplicate job {}", entry.job));
            }
            if entry.start_time < end {
                return Err(format!("job {} overlaps the previous job", entry.job));
            }
            end = entry
                .start_time
                .checked_add(job.processing_time)
                .filter(|&end| end <= p.horizon)
                .ok_or_else(|| format!("job {} finishes after the horizon", entry.job))?;
            cost += penalty(job, end);
        }
    }
    if let Some(job) = seen.iter().position(|&seen| !seen) {
        return Err(format!("missing job {job}"));
    }
    Ok(cost)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    Ok(evaluate(p, s)? as f64)
}

pub(super) fn compact(p: &Problem, rows: &[Vec<usize>]) -> Solution {
    let mut schedule: Vec<Vec<ScheduledJob>> = rows
        .iter()
        .map(|row| {
            let mut start_time = 0;
            row.iter()
                .map(|&job| {
                    let entry = ScheduledJob { job, start_time };
                    start_time += p.jobs[job].processing_time;
                    entry
                })
                .collect()
        })
        .collect();
    schedule.resize_with(p.machines, Vec::new);
    Solution { schedule }
}

fn consider(
    p: &Problem,
    rows: &[Vec<usize>],
    best: &mut Option<(u128, Solution)>,
    budget: &mut Budget,
) {
    let solution = compact(p, rows);
    if let Ok(cost) = evaluate(p, &solution) {
        if best.as_ref().is_none_or(|(old, _)| cost < *old) {
            budget.record(cost as f64);
            *best = Some((cost, solution));
        }
    }
}

fn schedule_from_order(p: &Problem, order: &[usize], best_fit: bool) -> Option<Vec<Vec<usize>>> {
    let machines = p.machines.min(order.len());
    let mut rows = vec![vec![]; machines];
    if best_fit {
        let mut loads = BTreeSet::from_iter((0..machines).map(|m| (0u64, Reverse(m))));
        for &job in order {
            let limit = p.horizon.checked_sub(p.jobs[job].processing_time)?;
            let key @ (load, Reverse(machine)) =
                *loads.range(..=(limit, Reverse(0))).next_back()?;
            loads.remove(&key);
            loads.insert((load + p.jobs[job].processing_time, Reverse(machine)));
            rows[machine].push(job);
        }
    } else {
        let mut queue = BinaryHeap::from_iter((0..machines).map(|m| Reverse((0u64, m))));
        for &job in order {
            let Reverse((load, machine)) = queue.pop()?;
            let end = load + p.jobs[job].processing_time;
            if end > p.horizon {
                return None;
            }
            rows[machine].push(job);
            queue.push(Reverse((end, machine)));
        }
    }
    Some(rows)
}

fn atc(
    p: &Problem,
    average: f64,
    slack_factor: f64,
    budget: &mut Budget,
) -> Option<Vec<Vec<usize>>> {
    let machines = p.machines.min(p.jobs.len());
    let mut rows = vec![vec![]; machines];
    let mut pending: Vec<_> = (0..p.jobs.len()).collect();
    let mut queue = BinaryHeap::from_iter((0..machines).map(|m| Reverse((0u64, m))));
    while !pending.is_empty() {
        if !budget.tick() {
            return None;
        }
        let Reverse((start, machine)) = queue.pop()?;
        let (index, _) = pending
            .iter()
            .enumerate()
            .filter_map(|(index, &job)| {
                let j = &p.jobs[job];
                let end = start + j.processing_time;
                if end > p.horizon {
                    return None;
                }
                let slack = (j.due_date as i128 - end as i128).max(0) as f64;
                let priority = if j.weight == 0 {
                    f64::NEG_INFINITY
                } else {
                    (j.weight as f64 / j.processing_time as f64).ln()
                        - slack / (slack_factor * average)
                };
                Some((index, (priority, Reverse(j.due_date), Reverse(job))))
            })
            .max_by(|(_, a), (_, b)| {
                a.0.total_cmp(&b.0)
                    .then_with(|| a.1.cmp(&b.1))
                    .then_with(|| a.2.cmp(&b.2))
            })?;
        let job = pending.swap_remove(index);
        rows[machine].push(job);
        queue.push(Reverse((start + p.jobs[job].processing_time, machine)));
    }
    Some(rows)
}

pub(super) struct Subsets {
    pub(super) costs: Vec<u128>,
    last_job: Vec<u8>,
}

impl Subsets {
    fn build(p: &Problem, jobs: &[usize], budget: &mut Budget) -> Option<Self> {
        Self::build_at(p, jobs, 0, budget)
    }

    // Earliest compact sequence for each subset following a fixed prefix.
    pub(super) fn build_at(
        p: &Problem,
        jobs: &[usize],
        start: u64,
        budget: &mut Budget,
    ) -> Option<Self> {
        let size = 1usize << jobs.len();
        let mut times = vec![start; size];
        let mut costs = vec![UNREACHABLE; size];
        let mut last_job = vec![0; size];
        costs[0] = 0;
        for mask in 1..size {
            if !budget.tick() {
                return None;
            }
            let lsb = mask & mask.wrapping_neg();
            let index = lsb.trailing_zeros() as usize;
            let end = times[mask ^ lsb] + p.jobs[jobs[index]].processing_time;
            times[mask] = end;
            if end > p.horizon {
                continue;
            }
            let mut choices = mask;
            while choices != 0 {
                let bit = choices & choices.wrapping_neg();
                choices ^= bit;
                let index = bit.trailing_zeros() as usize;
                let cost = costs[mask ^ bit] + penalty(&p.jobs[jobs[index]], end);
                if cost < costs[mask] {
                    costs[mask] = cost;
                    last_job[mask] = index as u8;
                }
            }
        }
        Some(Self { costs, last_job })
    }

    pub(super) fn sequence(&self, jobs: &[usize], mut mask: usize) -> Vec<usize> {
        let mut row = Vec::new();
        while mask != 0 {
            let index = self.last_job[mask] as usize;
            row.push(jobs[index]);
            mask ^= 1 << index;
        }
        row.reverse();
        row
    }

    fn best_pair(&self, budget: &mut Budget) -> Option<(usize, u128)> {
        let full = self.costs.len() - 1;
        let mut best = None;
        for mask in 0..=full / 2 {
            if !budget.tick() {
                break;
            }
            let a = self.costs[mask];
            let b = self.costs[full ^ mask];
            if a != UNREACHABLE && b != UNREACHABLE {
                let score = a + b;
                if best.is_none_or(|(_, old)| score < old) {
                    best = Some((mask, score));
                    if score == 0 {
                        break;
                    }
                }
            }
        }
        best
    }

    fn best_partition(&self, machines: usize, budget: &mut Budget) -> Option<Vec<usize>> {
        let size = self.costs.len();
        let mut previous = self.costs.clone();
        let mut choice = vec![vec![0; size]; machines];
        for choices in choice.iter_mut().skip(1) {
            let mut current = vec![UNREACHABLE; size];
            current[0] = 0;
            for mask in 1..size {
                let lsb = mask & mask.wrapping_neg();
                let mut subset = mask;
                while subset != 0 {
                    if !budget.tick() {
                        return None;
                    }
                    let a = self.costs[subset];
                    let b = previous[mask ^ subset];
                    if a != UNREACHABLE && b != UNREACHABLE && a + b < current[mask] {
                        current[mask] = a + b;
                        choices[mask] = subset;
                        if a + b == 0 {
                            break;
                        }
                    }
                    // Label symmetry: require the lowest indexed job in the first bin.
                    subset = ((subset ^ lsb).wrapping_sub(1) & (mask ^ lsb)) | lsb;
                    if subset == mask {
                        break;
                    }
                }
            }
            previous = current;
        }
        if previous[size - 1] == UNREACHABLE {
            return None;
        }
        let mut remaining = size - 1;
        let mut partition = Vec::new();
        for choices in choice.iter().skip(1).rev() {
            let subset = choices[remaining];
            partition.push(subset);
            remaining ^= subset;
        }
        partition.push(remaining);
        Some(partition)
    }
}

#[derive(Clone, Copy, Default)]
struct Prefix {
    end: u64,
    cost: u128,
}

impl Prefix {
    fn append(&mut self, job: &Job) {
        self.end += job.processing_time;
        self.cost += penalty(job, self.end);
    }
}

fn prefixes(p: &Problem, row: &[usize]) -> Vec<Prefix> {
    let mut result = Vec::with_capacity(row.len() + 1);
    result.push(Prefix::default());
    for &job in row {
        let mut prefix = result.last().copied().unwrap();
        prefix.append(&p.jobs[job]);
        result.push(prefix);
    }
    result
}

fn suffix_cost<I: IntoIterator<Item = usize>>(p: &Problem, mut prefix: Prefix, rest: I) -> u128 {
    for job in rest {
        prefix.append(&p.jobs[job]);
    }
    prefix.cost
}

fn relocate_same(
    p: &Problem,
    rows: &mut [Vec<usize>],
    prefix: &[Vec<Prefix>],
    machine: usize,
    from: usize,
    budget: &mut Budget,
) -> bool {
    let row = &mut rows[machine];
    let before = prefix[machine][row.len()].cost;
    let job = row[from];
    for to in 0..row.len() {
        if !budget.tick() {
            break;
        }
        if from == to {
            continue;
        }
        let cost = if to < from {
            suffix_cost(
                p,
                prefix[machine][to],
                [job]
                    .into_iter()
                    .chain(row[to..from].iter().copied())
                    .chain(row[from + 1..].iter().copied()),
            )
        } else {
            suffix_cost(
                p,
                prefix[machine][from],
                row[from + 1..=to]
                    .iter()
                    .copied()
                    .chain([job])
                    .chain(row[to + 1..].iter().copied()),
            )
        };
        if cost < before {
            row.remove(from);
            row.insert(to, job);
            return true;
        }
    }
    false
}

pub(super) fn improve_local(p: &Problem, rows: &mut [Vec<usize>], budget: &mut Budget) -> bool {
    let prefix: Vec<_> = rows.iter().map(|row| prefixes(p, row)).collect();
    let final_prefix: Vec<_> = prefix.iter().map(|row| *row.last().unwrap()).collect();
    for a in 0..rows.len() {
        for from in 0..rows[a].len() {
            if relocate_same(p, rows, &prefix, a, from, budget) {
                return true;
            }
            let job = rows[a][from];
            let duration = p.jobs[job].processing_time;
            let without = suffix_cost(p, prefix[a][from], rows[a][from + 1..].iter().copied());
            for b in 0..rows.len() {
                if a == b {
                    continue;
                }
                let old = final_prefix[a].cost + final_prefix[b].cost;
                if final_prefix[b].end + duration <= p.horizon {
                    for to in 0..=rows[b].len() {
                        if !budget.tick() {
                            return false;
                        }
                        let new_cost = without
                            + suffix_cost(
                                p,
                                prefix[b][to],
                                [job].into_iter().chain(rows[b][to..].iter().copied()),
                            );
                        if new_cost < old {
                            rows[a].remove(from);
                            rows[b].insert(to, job);
                            return true;
                        }
                    }
                }
                for to in 0..rows[b].len() {
                    if !budget.tick() {
                        return false;
                    }
                    let other = rows[b][to];
                    let other_duration = p.jobs[other].processing_time;
                    if final_prefix[a].end - duration + other_duration > p.horizon
                        || final_prefix[b].end - other_duration + duration > p.horizon
                    {
                        continue;
                    }
                    let new_a = suffix_cost(
                        p,
                        prefix[a][from],
                        [other]
                            .into_iter()
                            .chain(rows[a][from + 1..].iter().copied()),
                    );
                    let new_b = suffix_cost(
                        p,
                        prefix[b][to],
                        [job].into_iter().chain(rows[b][to + 1..].iter().copied()),
                    );
                    if new_a + new_b < old {
                        rows[a][from] = other;
                        rows[b][to] = job;
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn repair_pair(p: &Problem, rows: &mut [Vec<usize>], budget: &mut Budget) -> bool {
    let totals: Vec<_> = rows
        .iter()
        .map(|row| suffix_cost(p, Prefix::default(), row.iter().copied()))
        .collect();
    let mut order: Vec<_> = (0..rows.len()).collect();
    order.sort_unstable_by_key(|&m| (Reverse(totals[m]), m));
    for (rank, &a) in order.iter().enumerate() {
        if totals[a] == 0 {
            break;
        }
        for &b in &order[rank + 1..] {
            if !budget.tick() {
                return false;
            }
            if rows[a].len() + rows[b].len() > 13 {
                continue;
            }
            let jobs: Vec<_> = rows[a].iter().chain(&rows[b]).copied().collect();
            let Some(table) = Subsets::build(p, &jobs, budget) else {
                return false;
            };
            let Some((mask, cost)) = table.best_pair(budget) else {
                continue;
            };
            if cost < totals[a] + totals[b] {
                rows[a] = table.sequence(&jobs, mask);
                rows[b] = table.sequence(&jobs, (table.costs.len() - 1) ^ mask);
                return true;
            }
        }
    }
    false
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    solve_with_single_machine_proof(p, initial, budget, &mut false)
}

pub(super) fn solve_with_single_machine_proof(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
    single_machine_proof: &mut bool,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = if let Some(solution) = initial {
        let cost = evaluate(p, solution)?;
        budget.record(cost as f64);
        Some((cost, solution.clone()))
    } else {
        None
    };
    if !budget.tick() || (best.is_some() && budget.construct_only()) {
        return Ok(best.map(|(_, solution)| solution));
    }

    let mut order: Vec<_> = (0..p.jobs.len()).collect();
    let machines = p.machines.min(order.len());
    if p.jobs.iter().any(|j| j.processing_time > p.horizon)
        || p.jobs
            .iter()
            .map(|j| j.processing_time as u128)
            .sum::<u128>()
            > p.machines as u128 * p.horizon as u128
    {
        return Ok(best.map(|(_, s)| s));
    }

    order.sort_unstable_by_key(|&i| (Reverse(p.jobs[i].processing_time), i));
    let packed =
        schedule_from_order(p, &order, false).or_else(|| schedule_from_order(p, &order, true));
    if let Some(mut rows) = packed {
        for row in &mut rows {
            row.sort_unstable_by_key(|&i| (p.jobs[i].due_date, i));
        }
        consider(p, &rows, &mut best, budget);
        if budget.construct_only() || best.as_ref().is_some_and(|(cost, _)| *cost == 0) {
            return Ok(best.map(|(_, s)| s));
        }
        for row in &mut rows {
            row.sort_unstable_by(|&a, &b| {
                let a_first = p.jobs[a].weight as u128 * p.jobs[b].processing_time as u128;
                let b_first = p.jobs[b].weight as u128 * p.jobs[a].processing_time as u128;
                b_first.cmp(&a_first).then_with(|| a.cmp(&b))
            });
        }
        consider(p, &rows, &mut best, budget);
    }

    if machines >= p.jobs.len() || best.as_ref().is_some_and(|(cost, _)| *cost == 0) {
        return Ok(best.map(|(_, s)| s));
    }
    order.sort_unstable_by_key(|&i| (p.jobs[i].due_date, Reverse(p.jobs[i].weight), i));
    if budget.tick() {
        if let Some(rows) = schedule_from_order(p, &order, false) {
            consider(p, &rows, &mut best, budget);
        }
    }

    if order.len() <= 512 && best.as_ref().is_none_or(|(cost, _)| *cost != 0) {
        let average =
            p.jobs.iter().map(|j| j.processing_time as f64).sum::<f64>() / order.len() as f64;
        for factor in [1.0, 2.0, 4.0] {
            if budget.stopped() || (budget.construct_only() && best.is_some()) {
                break;
            }
            if let Some(rows) = atc(p, average, factor, budget) {
                consider(p, &rows, &mut best, budget);
            }
            if best.as_ref().is_some_and(|(cost, _)| *cost == 0) {
                break;
            }
        }
    }

    if budget.stopped()
        || best.as_ref().is_some_and(|(cost, _)| *cost == 0)
        || (budget.construct_only() && best.is_some())
    {
        return Ok(best.map(|(_, s)| s));
    }
    if (machines <= 2 && order.len() <= 18) || order.len() <= 10 {
        if let Some(table) = Subsets::build(p, &order, budget) {
            let full = table.costs.len() - 1;
            *single_machine_proof = machines == 1 && table.costs[full] != UNREACHABLE;
            let partition = match machines {
                1 if table.costs[full] != UNREACHABLE => Some(vec![full]),
                1 => None,
                2 => table
                    .best_pair(budget)
                    .map(|(mask, _)| vec![mask, full ^ mask]),
                _ => table.best_partition(machines, budget),
            };
            if let Some(partition) = partition {
                let rows: Vec<_> = partition
                    .into_iter()
                    .map(|mask| table.sequence(&order, mask))
                    .collect();
                consider(p, &rows, &mut best, budget);
            }
        }
    }

    if let Some((_, incumbent)) = &best {
        if !budget.construct_only() && !budget.stopped() {
            let mut rows: Vec<Vec<_>> = incumbent
                .schedule
                .iter()
                .map(|row| row.iter().map(|entry| entry.job).collect())
                .collect();
            consider(p, &rows, &mut best, budget);
            for _ in 0..128 {
                if budget.stopped() || best.as_ref().is_some_and(|(cost, _)| *cost == 0) {
                    break;
                }
                if !improve_local(p, &mut rows, budget) && !repair_pair(p, &mut rows, budget) {
                    break;
                }
                consider(p, &rows, &mut best, budget);
            }
        }
    }
    Ok(best.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Enumerate all labeled machine orders from the root and compute cost
    // directly, independently of subset partitioning and suffix evaluation.
    fn brute_force(p: &Problem) -> Option<u128> {
        fn visit(p: &Problem, times: &mut [u64], done: usize, cost: u128, best: &mut Option<u128>) {
            if done.count_ones() as usize == p.jobs.len() {
                if best.is_none_or(|old| cost < old) {
                    *best = Some(cost);
                }
                return;
            }
            for (index, job) in p.jobs.iter().enumerate() {
                if done & (1 << index) != 0 {
                    continue;
                }
                for m in 0..times.len() {
                    let end = times[m] + job.processing_time;
                    if end <= p.horizon {
                        let value = (end as i128 - job.due_date as i128).max(0) as u128
                            * job.weight as u128;
                        times[m] = end;
                        visit(p, times, done | (1 << index), cost + value, best);
                        times[m] -= job.processing_time;
                    }
                }
            }
        }
        let mut best = None;
        visit(p, &mut vec![0; p.machines], 0, 0, &mut best);
        best
    }

    fn job(processing_time: u64, weight: u64, due_date: i64) -> Job {
        Job {
            processing_time,
            weight,
            due_date,
        }
    }

    #[test]
    fn subset_scheduling_matches_enumeration() {
        for machines in 1..=3 {
            let p = Problem {
                jobs: vec![
                    job(7, 3, 4),
                    job(3, 2, 0),
                    job(2, 1, -1),
                    job(5, 6, 6),
                    job(3, 0, -2),
                ],
                machines,
                horizon: 20 / machines as u64 + 2,
            };
            let mut budget = Budget::new(2.0, 50_000, 0);
            let solution = solve(&p, None, &mut budget).unwrap().unwrap();
            assert_eq!(Some(evaluate(&p, &solution).unwrap()), brute_force(&p));
        }
    }

    #[test]
    fn checks_idle_gaps_exact_boundaries_and_domains() {
        let p = Problem {
            jobs: vec![job(2, 3, 3), job(1, 2, 4)],
            machines: 1,
            horizon: 5,
        };
        let mut s = Solution {
            schedule: vec![vec![
                ScheduledJob {
                    job: 0,
                    start_time: 1,
                },
                ScheduledJob {
                    job: 1,
                    start_time: 4,
                },
            ]],
        };
        assert_eq!(check(&p, &s), Ok(2.0));
        let mut budget = Budget::new(2.0, 0, 0);
        let retained = solve(&p, Some(&s), &mut budget).unwrap().unwrap();
        assert_eq!(retained.schedule[0][1].start_time, 4);
        s.schedule[0][1].start_time = 5;
        assert!(check(&p, &s).is_err());
        s.schedule[0][1].start_time = 2;
        assert!(check(&p, &s).is_err());
        s.schedule[0][1].start_time = 4;
        s.schedule[0][1].job = 0;
        assert!(check(&p, &s).is_err());
        assert!(solve(&p, Some(&s), &mut budget).is_err());
    }

    #[test]
    fn tight_horizon_recovers_feasible_partition_after_lpt_fails() {
        let p = Problem {
            jobs: vec![
                job(8, 1, 1),
                job(7, 7, 7),
                job(6, 1, 12),
                job(5, 1, 15),
                job(4, 2, 5),
            ],
            machines: 2,
            horizon: 15,
        };
        assert!(schedule_from_order(&p, &[0, 1, 2, 3, 4], false).is_none());
        let mut budget = Budget::new(2.0, 50_000, 0);
        let solution = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(Some(evaluate(&p, &solution).unwrap()), brute_force(&p));
        let mut infeasible = p;
        infeasible.horizon = 14;
        assert!(solve(&infeasible, None, &mut budget).unwrap().is_none());
    }
}
