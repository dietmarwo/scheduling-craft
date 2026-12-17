//! Sum of job completion times on identical parallel batch machines.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BinaryHeap};

const MAX_MACHINES: usize = 1_000_000;
const PACK_WINDOW: usize = 16;
const REPAIR_ROWS: usize = 16;
const REPAIR_SLOTS: usize = 32;
const POOL_SIZE: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub release: u64,
    pub duration: u64,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub jobs: Vec<Job>,
    pub machines: usize,
    pub capacity: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    pub jobs: Vec<usize>,
    pub start: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub machines: Vec<Vec<Batch>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.machines == 0 || p.machines > MAX_MACHINES {
        return Err(format!("machines must be between 1 and {MAX_MACHINES}"));
    }
    if p.capacity == 0 {
        return Err("batch capacity must be positive".into());
    }
    let mut durations = 0u64;
    let mut last_release = 0;
    for job in &p.jobs {
        if job.size > p.capacity {
            return Err("a job exceeds batch capacity".into());
        }
        durations = durations
            .checked_add(job.duration)
            .ok_or("total processing time exceeds u64")?;
        last_release = last_release.max(job.release);
    }
    last_release
        .checked_add(durations)
        .ok_or("latest release plus total processing time exceeds u64")?;
    Ok(())
}

fn evaluate(p: &Problem, s: &Solution) -> Result<u128, String> {
    if s.machines.len() != p.machines {
        return Err("schedule must have one row per machine".into());
    }
    let mut seen = vec![false; p.jobs.len()];
    let mut objective = 0u128;
    for row in &s.machines {
        let mut end = 0;
        for batch in row {
            if batch.jobs.is_empty() {
                return Err("a batch must contain at least one job".into());
            }
            if batch.start < end {
                return Err("a batch overlaps its predecessor".into());
            }
            let mut remaining = p.capacity;
            let mut duration = 0;
            for &index in &batch.jobs {
                let job = p
                    .jobs
                    .get(index)
                    .ok_or_else(|| format!("unknown job {index}"))?;
                if std::mem::replace(&mut seen[index], true) {
                    return Err(format!("duplicate job {index}"));
                }
                if batch.start < job.release {
                    return Err(format!("job {index} starts before its release"));
                }
                remaining = remaining
                    .checked_sub(job.size)
                    .ok_or("batch exceeds capacity")?;
                duration = duration.max(job.duration);
            }
            end = batch
                .start
                .checked_add(duration)
                .ok_or("batch completion exceeds u64")?;
            objective += u128::from(end) * batch.jobs.len() as u128;
        }
    }
    if let Some(index) = seen.iter().position(|&found| !found) {
        return Err(format!("missing job {index}"));
    }
    Ok(objective)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    Ok(evaluate(p, s)? as f64)
}

#[derive(Clone, Copy, Default)]
struct Attributes {
    size: u64,
    release: u64,
    duration: u64,
    count: usize,
}

impl Attributes {
    fn job(job: &Job) -> Self {
        Self {
            size: job.size,
            release: job.release,
            duration: job.duration,
            count: 1,
        }
    }

    fn combine(self, other: Self, capacity: u64) -> Option<Self> {
        let size = self.size.checked_add(other.size)?;
        if size > capacity {
            return None;
        }
        Some(Self {
            size,
            release: self.release.max(other.release),
            duration: self.duration.max(other.duration),
            count: self.count + other.count,
        })
    }

    fn end(self, available: u64) -> u64 {
        available.max(self.release) + self.duration
    }
}

#[derive(Clone)]
struct Group {
    jobs: Vec<usize>,
    attributes: Attributes,
}

impl Group {
    fn from_job(p: &Problem, index: usize) -> Self {
        Self {
            jobs: vec![index],
            attributes: Attributes::job(&p.jobs[index]),
        }
    }

    fn from_jobs(p: &Problem, jobs: Vec<usize>) -> Self {
        let attributes = jobs.iter().fold(Attributes::default(), |prev, &index| {
            prev.combine(Attributes::job(&p.jobs[index]), p.capacity)
                .expect("a checked batch or subset fits")
        });
        Self { jobs, attributes }
    }

    fn append(&mut self, group: Self, combined: Attributes) {
        self.jobs.extend(group.jobs);
        self.attributes = combined;
    }
}

type Rows = Vec<Vec<Group>>;

#[derive(Clone, Copy, Default)]
struct Prefix {
    end: u64,
    cost: u128,
}

impl Prefix {
    fn next(self, batch: Attributes) -> Self {
        let end = batch.end(self.end);
        let cost = self.cost + u128::from(end) * batch.count as u128;
        Self { end, cost }
    }

    fn replay(self, batches: impl IntoIterator<Item = Attributes>) -> u128 {
        batches.into_iter().fold(self, Self::next).cost
    }
}

fn row_cost(batches: impl IntoIterator<Item = Attributes>) -> u128 {
    Prefix::default().replay(batches)
}

fn cost(rows: &Rows) -> u128 {
    rows.iter()
        .map(|row| row_cost(row.iter().map(|group| group.attributes)))
        .sum()
}

fn compact(p: &Problem, rows: Rows) -> Solution {
    let mut machines: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let mut available = 0;
            row.into_iter()
                .map(|group| {
                    let start = available.max(group.attributes.release);
                    available = start + group.attributes.duration;
                    Batch {
                        jobs: group.jobs,
                        start,
                    }
                })
                .collect()
        })
        .collect();
    machines.resize_with(p.machines, Vec::new);
    Solution { machines }
}

fn construct(p: &Problem, order: usize, budget: &Budget) -> Option<Rows> {
    let mut indices: Vec<_> = (0..p.jobs.len()).collect();
    let average = if p.jobs.is_empty() {
        1
    } else {
        (p.jobs.iter().map(|job| job.duration).sum::<u64>() / p.jobs.len() as u64).max(1)
    };
    indices.sort_unstable_by_key(|&index| {
        let job = &p.jobs[index];
        match order {
            1 => (
                job.release / average,
                u64::MAX - job.duration,
                u64::MAX - job.size,
                index,
            ),
            2 => (job.duration, job.release, u64::MAX - job.size, index),
            3 => (
                job.release / average,
                u64::MAX - job.size,
                job.duration,
                index,
            ),
            _ => (
                job.release + job.duration,
                job.duration,
                u64::MAX - job.size,
                index,
            ),
        }
    });
    let mut groups: Vec<Group> = Vec::new();
    for index in indices {
        // A work unit can complete the baseline, while time and cancellation still
        // get checked as it walks the job list.
        if matches!(budget.stop_reason(), "cancelled" | "time_limit") {
            return None;
        }
        let group = Group::from_job(p, index);
        let from = groups.len().saturating_sub(PACK_WINDOW);
        let selected = groups[from..]
            .iter()
            .enumerate()
            .filter_map(|(offset, previous)| {
                let old = previous.attributes;
                let joined = old.combine(group.attributes, p.capacity)?;
                let delay = joined.end(0) - old.end(0);
                // Joining incurs the whole delay for each member of the existing batch.
                let added = u128::from(delay) * old.count as u128;
                (added <= u128::from(group.attributes.duration / 2))
                    .then_some(((added, Reverse(joined.size), from + offset), joined))
            })
            .min_by_key(|&(key, _)| key);
        if let Some(((_, _, location), joined)) = selected {
            groups[location].append(group, joined);
        } else {
            groups.push(group);
        }
    }
    groups.sort_by_key(|group| {
        let a = group.attributes;
        (a.end(0), a.duration / a.count as u64, Reverse(a.count))
    });
    let mut rows = vec![Vec::new(); p.machines.min(p.jobs.len())];
    let mut machines = BinaryHeap::from_iter((0..rows.len()).map(|index| Reverse((0, index))));
    for group in groups {
        let Reverse((available, machine)) = machines.pop()?;
        machines.push(Reverse((group.attributes.end(available), machine)));
        rows[machine].push(group);
    }
    Some(rows)
}

#[derive(Clone, Copy)]
enum Placement {
    New(usize),
    Join(usize, Attributes),
}

// A candidate uses the same earliest-start recurrence as a complete row, including
// all downstream release dates. Only the selected candidate mutates the schedule.
fn insert(
    p: &Problem,
    rows: &mut Rows,
    group: Group,
    offset: usize,
    budget: &mut Budget,
    prefixes: &mut Vec<Prefix>,
) -> Option<()> {
    let mut best: Option<((u128, u64), usize, Placement)> = None;
    let incoming = group.attributes;
    for row_index in 0..rows.len().min(REPAIR_ROWS) {
        let machine = (offset + row_index) % rows.len();
        let row = &rows[machine];
        prefixes.clear();
        let mut prefix = Prefix::default();
        prefixes.push(prefix);
        for group in row {
            prefix = prefix.next(group.attributes);
            prefixes.push(prefix);
        }
        let existing = prefix.cost;
        let samples = row.len().min(REPAIR_SLOTS);
        for sample in 0..=samples {
            if !budget.tick() {
                return None;
            }
            let at = sample * row.len() / samples.max(1);
            let after = row[at..].iter().map(|x| x.attributes);
            let new_cost = prefixes[at].next(incoming).replay(after);
            let key = (new_cost - existing, incoming.end(0));
            if best.is_none_or(|(score, _, _)| key < score) {
                best = Some((key, machine, Placement::New(at)));
            }
            if let Some(joined) = row
                .get(at)
                .and_then(|previous| previous.attributes.combine(incoming, p.capacity))
            {
                let after = row[at + 1..].iter().map(|x| x.attributes);
                let joined_cost = prefixes[at].next(joined).replay(after);
                let key = (joined_cost - existing, joined.end(0));
                if best.is_none_or(|(score, _, _)| key < score) {
                    best = Some((key, machine, Placement::Join(at, joined)));
                }
            }
        }
    }
    let (_, machine, placement) = best?;
    match placement {
        Placement::New(at) => rows[machine].insert(at, group),
        Placement::Join(at, joined) => rows[machine][at].append(group, joined),
    }
    Some(())
}

#[derive(Clone)]
struct Candidate {
    rows: Rows,
    objective: u128,
}

impl Candidate {
    fn from_rows(rows: Rows) -> Self {
        let objective = cost(&rows);
        Self { rows, objective }
    }
}

fn consider(
    candidate: &Candidate,
    pool: &mut Vec<Candidate>,
    p: &Problem,
    budget: &mut Budget,
) -> Result<(), String> {
    let objective = candidate.objective;
    let improves = pool.first().is_none_or(|best| objective < best.objective);
    if improves {
        let independently_checked = evaluate(p, &compact(p, candidate.rows.clone()))?;
        if independently_checked != objective {
            return Err("batch search objective differs from checker".into());
        }
        budget.record(objective as f64);
    }
    let index = pool.partition_point(|member| member.objective < objective);
    if index < POOL_SIZE
        && pool
            .get(index)
            .is_none_or(|member| member.objective != objective)
    {
        pool.insert(index, candidate.clone());
        pool.truncate(POOL_SIZE);
    }
    Ok(())
}

struct Random(u64);

impl Random {
    fn index(&mut self, upper: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) % upper as u64) as usize
    }
}

fn rebuild(
    p: &Problem,
    mut rows: Rows,
    iteration: usize,
    rng: &mut Random,
    budget: &mut Budget,
    prefixes: &mut Vec<Prefix>,
) -> Option<Rows> {
    let mut removed = Vec::new();
    let group_move = iteration.is_multiple_of(4);
    // A group move can merge two batches or resequence one intact batch. Moving
    // members separately can split a batch or exchange members across machines.
    let removals = if group_move { 1 } else { 1 + rng.index(4) };
    for _ in 0..removals {
        let nonempty: Vec<_> = (0..rows.len())
            .filter(|&index| !rows[index].is_empty())
            .collect();
        if nonempty.is_empty() {
            break;
        }
        let machine = nonempty[rng.index(nonempty.len())];
        let row = &mut rows[machine];
        let location = rng.index(row.len());
        let mut group = row.remove(location);
        if group_move {
            removed.push(group);
        } else if iteration.is_multiple_of(2) {
            removed.extend(
                group
                    .jobs
                    .into_iter()
                    .map(|index| Group::from_job(p, index)),
            );
        } else {
            let member = rng.index(group.jobs.len());
            let job = group.jobs.swap_remove(member);
            removed.push(Group::from_job(p, job));
            if !group.jobs.is_empty() {
                row.insert(location, Group::from_jobs(p, group.jobs));
            }
        }
    }
    for index in (1..removed.len()).rev() {
        removed.swap(index, rng.index(index + 1));
    }
    for group in removed {
        let offset = rng.index(rows.len());
        insert(p, &mut rows, group, offset, budget, prefixes)?;
    }
    Some(rows)
}

struct TinySearch<'a> {
    p: &'a Problem,
    groups: Vec<Option<Group>>,
    best: Candidate,
    remaining_nodes: usize,
    budget: &'a mut Budget,
    stack: Vec<(usize, usize)>,
}

impl TinySearch<'_> {
    fn visit(&mut self, unscheduled: usize, ends: &mut [u64], objective: u128) {
        if unscheduled == 0 {
            if objective < self.best.objective {
                // The full witness check in consider runs before publishing this candidate.
                let mut rows = vec![Vec::new(); ends.len()];
                for &(machine, subset) in &self.stack {
                    rows[machine].push(self.groups[subset].as_ref().unwrap().clone());
                }
                self.best = Candidate { rows, objective };
            }
            return;
        }
        let earliest_machine = ends.iter().copied().min().unwrap_or(0);
        let bound = self
            .p
            .jobs
            .iter()
            .enumerate()
            .filter(|(id, _)| unscheduled & (1 << id) != 0)
            .map(|(_, job)| u128::from(earliest_machine.max(job.release) + job.duration))
            .sum::<u128>();
        if objective + bound >= self.best.objective {
            return;
        }
        let mut visited_end = Vec::with_capacity(ends.len());
        for machine in 0..ends.len() {
            let previous = ends[machine];
            if visited_end.contains(&previous) {
                continue;
            }
            visited_end.push(previous);
            let mut subset = unscheduled;
            while subset != 0 {
                if self.remaining_nodes == 0 || !self.budget.tick() {
                    return;
                }
                self.remaining_nodes -= 1;
                if let Some(group) = &self.groups[subset] {
                    let attributes = group.attributes;
                    let end = attributes.end(previous);
                    let new_objective = objective + u128::from(end) * attributes.count as u128;
                    self.stack.push((machine, subset));
                    ends[machine] = end;
                    self.visit(unscheduled ^ subset, ends, new_objective);
                    ends[machine] = previous;
                    self.stack.pop();
                }
                subset = (subset - 1) & unscheduled;
            }
        }
    }
}

fn tiny_search(p: &Problem, best: &Candidate, budget: &mut Budget) -> Candidate {
    let states = 1 << p.jobs.len();
    let groups = (0..states)
        .map(|subset| {
            let mut attributes = Attributes::default();
            let mut jobs = Vec::new();
            for (index, job) in p.jobs.iter().enumerate() {
                if subset & (1 << index) != 0 {
                    attributes = attributes.combine(Attributes::job(job), p.capacity)?;
                    jobs.push(index);
                }
            }
            Some(Group { jobs, attributes })
        })
        .collect();
    let machines = best.rows.len();
    let mut search = TinySearch {
        p,
        groups,
        best: best.clone(),
        remaining_nodes: 60_000,
        budget,
        stack: Vec::with_capacity(p.jobs.len()),
    };
    search.visit(states - 1, &mut vec![0; machines], 0);
    search.best
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut pool = Vec::new();
    let mut prefixes = Vec::new();
    if let Some(initial) = initial {
        let initial_cost = evaluate(p, initial)?;
        budget.record(initial_cost as f64);
        if budget.stopped() || budget.construct_only() {
            return Ok(Some(initial.clone()));
        }
        let mut rows: Rows = initial
            .machines
            .iter()
            .filter(|row| !row.is_empty())
            .map(|row| {
                row.iter()
                    .map(|batch| Group::from_jobs(p, batch.jobs.clone()))
                    .collect()
            })
            .collect();
        rows.resize_with(p.machines.min(p.jobs.len()), Vec::new);
        consider(&Candidate::from_rows(rows), &mut pool, p, budget)?;
    }
    if pool.is_empty() && budget.tick() {
        if let Some(rows) = construct(p, 0, budget) {
            consider(&Candidate::from_rows(rows), &mut pool, p, budget)?;
        }
    }
    if pool.is_empty() || budget.construct_only() || p.jobs.is_empty() {
        return Ok(pool.into_iter().next().map(|best| compact(p, best.rows)));
    }
    for order in 1..=3 {
        if !budget.tick() {
            break;
        }
        if let Some(rows) = construct(p, order, budget) {
            consider(&Candidate::from_rows(rows), &mut pool, p, budget)?;
        }
    }
    if p.jobs.len() <= 7 && !budget.stopped() {
        let candidate = tiny_search(p, &pool[0], budget);
        consider(&candidate, &mut pool, p, budget)?;
    }
    let lower_bound: u128 = p
        .jobs
        .iter()
        .map(|j| u128::from(j.release + j.duration))
        .sum();
    let mut rng = Random(budget.seed());
    let mut stale = 0;
    let mut current = pool[0].clone();
    let scale = p
        .jobs
        .iter()
        .map(|job| u128::from(job.duration))
        .sum::<u128>()
        / p.jobs.len() as u128;
    for iteration in 0usize..16_384 {
        if budget.stopped() || pool[0].objective == lower_bound || stale >= 4096 {
            break;
        }
        if iteration.is_multiple_of(256) {
            let source = if iteration.is_multiple_of(768) {
                rng.index(pool.len())
            } else {
                0
            };
            current = pool[source].clone();
        }
        let previous = pool[0].objective;
        let Some(rows) = rebuild(
            p,
            current.rows.clone(),
            iteration,
            &mut rng,
            budget,
            &mut prefixes,
        ) else {
            break;
        };
        let candidate = Candidate::from_rows(rows);
        consider(&candidate, &mut pool, p, budget)?;
        // Early in each restart, occasionally take a small uphill move to
        // explore alternatives that no single removal and reinsertion can reach.
        let slack = scale * 4 * (256 - iteration % 256) as u128 / 256;
        if candidate.objective <= current.objective
            || (candidate.objective - current.objective <= slack && rng.index(4) == 0)
        {
            current = candidate;
        }
        stale = if pool[0].objective < previous {
            0
        } else {
            stale + 1
        };
    }
    Ok(pool.into_iter().next().map(|best| compact(p, best.rows)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(release: u64, duration: u64, size: u64) -> Job {
        Job {
            release,
            duration,
            size,
        }
    }

    #[test]
    fn capacity_release_duration_and_member_cost() {
        let p = Problem {
            machines: 2,
            capacity: 3,
            jobs: vec![job(0, 4, 1), job(7, 2, 2), job(0, 1, 1)],
        };
        let witness = Solution {
            machines: vec![
                vec![
                    Batch {
                        jobs: vec![0, 1],
                        start: 7,
                    },
                    Batch {
                        jobs: vec![2],
                        start: 11,
                    },
                ],
                vec![],
            ],
        };
        assert_eq!(check(&p, &witness), Ok(34.0));
        let mut wrong = witness.clone();
        wrong.machines[0][0].start = 6;
        assert!(check(&p, &wrong).unwrap_err().contains("release"));
        let mut wrong = witness.clone();
        wrong.machines[0][1].start = 10;
        assert!(check(&p, &wrong).unwrap_err().contains("overlaps"));
        let mut wrong = witness.clone();
        wrong.machines[0][0].jobs.push(2);
        wrong.machines[0].pop();
        assert!(check(&p, &wrong).unwrap_err().contains("capacity"));
        let mut wrong = witness.clone();
        wrong.machines[0].pop();
        assert!(check(&p, &wrong).unwrap_err().contains("missing"));
        let mut wrong = witness.clone();
        wrong.machines[0][1].jobs[0] = 0;
        assert!(check(&p, &wrong).unwrap_err().contains("duplicate"));
        let mut wrong = witness.clone();
        wrong.machines[0][1].jobs[0] = p.jobs.len();
        assert!(check(&p, &wrong).unwrap_err().contains("unknown"));
        let mut wrong = witness.clone();
        wrong.machines[0][1].jobs.clear();
        assert!(check(&p, &wrong).unwrap_err().contains("at least one"));
        let mut wrong = witness;
        wrong.machines[0][1].start = u64::MAX;
        assert!(check(&p, &wrong).unwrap_err().contains("exceeds u64"));
    }

    #[test]
    fn work_and_cancellation_preserve_checked_incumbent() {
        let p = Problem {
            machines: 2,
            capacity: 4,
            jobs: vec![job(0, 0, 0), job(1, 2, 2)],
        };
        let mut budget = Budget::new(5.0, 0, 41);
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
        let mut budget = Budget::new(5.0, 1, 41);
        let first = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &first).is_ok());
        assert_eq!(budget.moves(), 1);
        let stop = crate::Cancellation::default();
        stop.cancel();
        let mut stopped = Budget::new(5.0, 500, 41).with_cancellation(stop);
        let mut delayed = first.clone();
        for batch in delayed.machines.iter_mut().flatten() {
            batch.start += 10;
        }
        let kept = solve(&p, Some(&delayed), &mut stopped).unwrap().unwrap();
        assert_eq!(check(&p, &kept), check(&p, &delayed));
        let mut malformed = first;
        malformed.machines.pop();
        assert!(solve(&p, Some(&malformed), &mut stopped).is_err());
    }

    #[test]
    fn supports_empty_problem_and_rejects_out_of_range_data() {
        let mut p = Problem {
            machines: 3,
            capacity: 1,
            jobs: vec![],
        };
        let answer = solve(&p, None, &mut Budget::new(5.0, 1, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &answer), Ok(0.0));
        p.jobs.push(job(0, 1, 2));
        assert!(validate(&p).is_err());
        p.jobs[0] = job(u64::MAX, 1, 1);
        assert!(validate(&p).is_err());
        p.jobs[0] = job(u64::MAX - 2, 1, 1);
        p.jobs.push(job(u64::MAX - 2, 1, 1));
        let answer = solve(&p, None, &mut Budget::new(5.0, 100, 41))
            .unwrap()
            .unwrap();
        assert_eq!(evaluate(&p, &answer), Ok(2 * u128::from(u64::MAX - 1)));
    }

    // Enumerate job permutations, cuts between batches and machine assignments.
    // This oracle evaluates those explicit partitions immediately, independently
    // of the production search's subset recursion and metadata.
    fn oracle(p: &Problem, permutation: &mut [usize], fixed: usize) -> u128 {
        if fixed < permutation.len() {
            return (fixed..permutation.len())
                .map(|other| {
                    permutation.swap(fixed, other);
                    let answer = oracle(p, permutation, fixed + 1);
                    permutation.swap(fixed, other);
                    answer
                })
                .min()
                .unwrap();
        }
        let mut best = u128::MAX;
        for cuts in 0usize..(1 << (permutation.len() - 1)) {
            let mut groups = Vec::new();
            let mut from = 0;
            for after in 1..=permutation.len() {
                if after == permutation.len() || cuts & (1 << (after - 1)) != 0 {
                    groups.push(&permutation[from..after]);
                    from = after;
                }
            }
            if groups
                .iter()
                .any(|g| g.iter().map(|&index| p.jobs[index].size).sum::<u64>() > p.capacity)
            {
                continue;
            }
            for mut codes in 0..p.machines.pow(groups.len() as u32) {
                let mut completion = vec![0; p.machines];
                let mut objective = 0;
                for g in &groups {
                    let m = codes % p.machines;
                    codes /= p.machines;
                    let release = g.iter().map(|&j| p.jobs[j].release).max().unwrap();
                    let duration = g.iter().map(|&j| p.jobs[j].duration).max().unwrap();
                    completion[m] = completion[m].max(release) + duration;
                    for _ in *g {
                        objective += u128::from(completion[m]);
                    }
                }
                best = best.min(objective);
            }
        }
        best
    }

    #[test]
    fn tiny_search_matches_independent_enumeration() {
        let mut rng = Random(41);
        for case in 0..36 {
            let p = Problem {
                machines: 1 + case % 3,
                capacity: 4,
                jobs: (0..4)
                    .map(|_| {
                        job(
                            rng.index(7) as u64,
                            rng.index(6) as u64,
                            rng.index(5) as u64,
                        )
                    })
                    .collect(),
            };
            let want = oracle(&p, &mut [0, 1, 2, 3], 0);
            let answer = solve(&p, None, &mut Budget::new(5.0, 30_000, 41))
                .unwrap()
                .unwrap();
            assert_eq!(evaluate(&p, &answer), Ok(want), "{p:?}");
        }
    }
}
