//! Permutation flow shops with a mix of regular and no-idle machines.

use crate::Budget;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

const MAX_OPERATIONS: usize = 1_000_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    /// Processing times indexed by job, then by machine.
    pub processing_times: Vec<Vec<u64>>,
    /// A true flag requires consecutive operations to meet without a gap.
    pub no_idle: Vec<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Common sequence of zero-based job indices.
    pub permutation: Vec<usize>,
    /// Completion times indexed by machine, then by position in the permutation.
    pub completion_times: Vec<Vec<u64>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let machines = p.no_idle.len();
    let jobs = p.processing_times.len();
    if machines == 0 || jobs == 0 {
        return Err("at least one machine and one job are required".into());
    }
    if jobs > MAX_OPERATIONS / machines {
        return Err(format!("problem has more than {MAX_OPERATIONS} operations"));
    }

    let mut horizon = 0_u64;
    for (job, row) in p.processing_times.iter().enumerate() {
        if row.len() != machines {
            return Err(format!("wrong number of processing times for job {job}"));
        }
        for &duration in row {
            horizon = horizon
                .checked_add(duration)
                .ok_or("total processing time overflows u64")?;
        }
    }
    Ok(())
}

fn checked_makespan(p: &Problem, s: &Solution) -> Result<u64, String> {
    let jobs = p.processing_times.len();
    if s.permutation.len() != jobs {
        return Err("wrong permutation length".into());
    }
    let mut seen = vec![false; jobs];
    for &job in &s.permutation {
        let visited = seen.get_mut(job).ok_or("job index out of range")?;
        if *visited {
            return Err(format!("job {job} occurs more than once"));
        }
        *visited = true;
    }

    if s.completion_times.len() != p.no_idle.len() {
        return Err("wrong number of completion time rows".into());
    }
    for (machine, row) in s.completion_times.iter().enumerate() {
        if row.len() != jobs {
            return Err(format!("wrong number of completions for machine {machine}"));
        }
        let mut previous = 0;
        for (position, (&job, &completion)) in s.permutation.iter().zip(row).enumerate() {
            let start = completion
                .checked_sub(p.processing_times[job][machine])
                .ok_or_else(|| format!("negative start on machine {machine}, job {job}"))?;
            if start < previous {
                return Err(format!("overlap on machine {machine}, job {job}"));
            }
            if position > 0 && p.no_idle[machine] && start != previous {
                return Err(format!("idle time on no-idle machine {machine}, job {job}"));
            }
            if machine > 0 && start < s.completion_times[machine - 1][position] {
                return Err(format!(
                    "job {job} is unavailable at its start on machine {machine}"
                ));
            }
            previous = completion;
        }
    }
    Ok(s.completion_times[p.no_idle.len() - 1][jobs - 1])
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    checked_makespan(p, s).map(|value| value as f64)
}

struct Shop<'a> {
    times: Vec<Vec<u64>>,
    no_idle: &'a [bool],
}

impl<'a> Shop<'a> {
    fn new(p: &'a Problem) -> Self {
        Self {
            times: (0..p.no_idle.len())
                .map(|machine| p.processing_times.iter().map(|row| row[machine]).collect())
                .collect(),
            no_idle: &p.no_idle,
        }
    }

    fn earliest(&self, permutation: &[usize]) -> Solution {
        let mut upstream = vec![0_u64; permutation.len()];
        let mut completion_times = Vec::with_capacity(self.times.len());
        for (machine, duration) in self.times.iter().enumerate() {
            if self.no_idle[machine] {
                let mut work = 0;
                let mut offset = 0;
                for (completion, &job) in upstream.iter_mut().zip(permutation) {
                    offset = offset.max(completion.saturating_sub(work));
                    work += duration[job];
                    *completion = work;
                }
                for completion in &mut upstream {
                    *completion += offset;
                }
            } else {
                let mut previous = 0;
                for (completion, &job) in upstream.iter_mut().zip(permutation) {
                    previous = previous.max(*completion) + duration[job];
                    *completion = previous;
                }
            }
            completion_times.push(upstream.clone());
        }
        Solution {
            permutation: permutation.to_vec(),
            completion_times,
        }
    }

    fn insertion(&self, permutation: &[usize], job: usize) -> Insertion {
        let base = self.earliest(permutation);
        let mut prefix_offsets = vec![Vec::new(); self.times.len()];
        for (machine, offsets) in prefix_offsets.iter_mut().enumerate().skip(1) {
            if self.no_idle[machine] {
                let mut work = 0;
                let mut offset = 0;
                offsets.push(0);
                for (&job, &completion) in
                    permutation.iter().zip(&base.completion_times[machine - 1])
                {
                    offset = offset.max(completion.saturating_sub(work));
                    offsets.push(offset);
                    work += self.times[machine][job];
                }
            }
        }
        Insertion {
            base,
            prefix_offsets,
            permutation: permutation.to_vec(),
            job,
            row: vec![0; permutation.len() + 1],
        }
    }
}

struct Insertion {
    base: Solution,
    prefix_offsets: Vec<Vec<u64>>,
    permutation: Vec<usize>,
    job: usize,
    row: Vec<u64>,
}

impl Insertion {
    fn score(&mut self, shop: &Shop<'_>, position: usize) -> u64 {
        self.permutation.insert(position, self.job);
        self.row.fill(0);
        let mut prefix_unchanged = true;
        for (machine, duration) in shop.times.iter().enumerate() {
            let base = &self.base.completion_times[machine];
            if shop.no_idle[machine] {
                // A no-idle row may shift to fit any position, including the suffix.
                // A shared upstream prefix can supply its precomputed offset bound.
                let base_start = base
                    .first()
                    .map_or(0, |first| first - duration[self.base.permutation[0]]);
                let (mut offset, mut work, from) = if prefix_unchanged && position > 0 {
                    let offset = self.prefix_offsets[machine]
                        .get(position)
                        .copied()
                        .unwrap_or(0);
                    (offset, base[position - 1] - base_start, position)
                } else {
                    (0, 0, 0)
                };
                for (completion, &job) in self.row[from..].iter_mut().zip(&self.permutation[from..])
                {
                    offset = offset.max(completion.saturating_sub(work));
                    work += duration[job];
                    *completion = work;
                }
                for (completion, &base_completion) in self.row[..from].iter_mut().zip(base) {
                    *completion = base_completion - base_start;
                }
                for completion in &mut self.row {
                    *completion += offset;
                }
                prefix_unchanged = position == 0 || offset == base_start;
            } else {
                let from = if prefix_unchanged { position } else { 0 };
                self.row[..from].copy_from_slice(&base[..from]);
                let mut previous = from.checked_sub(1).map_or(0, |last| self.row[last]);
                for (completion, &job) in self.row[from..].iter_mut().zip(&self.permutation[from..])
                {
                    previous = previous.max(*completion) + duration[job];
                    *completion = previous;
                }
            }
        }
        self.permutation.remove(position);
        self.row[self.row.len() - 1]
    }
}

struct Incumbent {
    best: Option<(u64, Solution)>,
}

impl Incumbent {
    fn consider(
        &mut self,
        p: &Problem,
        candidate: Solution,
        budget: &mut Budget,
    ) -> Result<(), String> {
        let makespan = checked_makespan(p, &candidate)?;
        if self.best.as_ref().is_none_or(|(best, _)| makespan < *best) {
            budget.record(makespan as f64);
            self.best = Some((makespan, candidate));
        }
        Ok(())
    }
}

fn insert_best(
    shop: &Shop<'_>,
    order: &mut Vec<usize>,
    job: usize,
    budget: &mut Budget,
) -> Option<u64> {
    if budget.stopped() {
        return None;
    }
    let mut insertion = shop.insertion(order, job);
    let mut best = None;
    for position in 0..=order.len() {
        if !budget.tick() {
            break;
        }
        let score = insertion.score(shop, position);
        if best.is_none_or(|(value, _)| score < value) {
            best = Some((score, position));
        }
    }
    let (score, position) = best?;
    order.insert(position, job);
    Some(score)
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut state = self.0;
        state = (state ^ (state >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        state = (state ^ (state >> 27)).wrapping_mul(0x94d049bb133111eb);
        state ^ (state >> 31)
    }

    fn index(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }

    fn fraction(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

fn load_bound(shop: &Shop<'_>, totals: &[u64]) -> u64 {
    let mut bound = totals.iter().copied().max().unwrap_or(0);
    let mut prefix = vec![0; totals.len()];
    for (machine, row) in shop.times.iter().enumerate() {
        let head = prefix.iter().copied().min().unwrap_or(0);
        for (elapsed, &duration) in prefix.iter_mut().zip(row) {
            *elapsed += duration;
        }
        let tail = totals
            .iter()
            .zip(&prefix)
            .map(|(&total, &elapsed)| total - elapsed)
            .min()
            .unwrap_or(0);
        let load = shop.times[machine].iter().sum::<u64>();
        bound = bound.max(head + load + tail);
    }
    bound
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut incumbent = Incumbent { best: None };
    if let Some(solution) = initial {
        let makespan = checked_makespan(p, solution)?;
        budget.record(makespan as f64);
        incumbent.best = Some((makespan, solution.clone()));
        if budget.construct_only() {
            return Ok(incumbent.best.map(|(_, solution)| solution));
        }
    }
    if !budget.tick() {
        return Ok(incumbent.best.map(|(_, solution)| solution));
    }

    let jobs = p.processing_times.len();
    let shop = Shop::new(p);
    let seed = initial.map_or_else(|| (0..jobs).collect(), |s| s.permutation.clone());
    incumbent.consider(p, shop.earliest(&seed), budget)?;
    if budget.construct_only() || budget.stopped() {
        return Ok(incumbent.best.map(|(_, solution)| solution));
    }

    let totals: Vec<u64> = p
        .processing_times
        .iter()
        .map(|row| row.iter().sum())
        .collect();
    let bound = load_bound(&shop, &totals);
    if incumbent
        .best
        .as_ref()
        .is_some_and(|(value, _)| *value == bound)
    {
        return Ok(incumbent.best.map(|(_, solution)| solution));
    }

    let mut priority: Vec<usize> = (0..jobs).collect();
    priority.sort_unstable_by_key(|&job| (Reverse(totals[job]), job));
    let mut order = Vec::with_capacity(jobs);
    for job in priority {
        if insert_best(&shop, &mut order, job, budget).is_none() {
            break;
        }
    }
    if order.len() == jobs {
        incumbent.consider(p, shop.earliest(&order), budget)?;
    }

    let (mut current_score, best) = incumbent
        .best
        .as_ref()
        .map(|(score, best)| (*score, best))
        .ok_or("missing starting permutation")?;
    let mut current = best.permutation.clone();
    let mut rng = Random(budget.seed());
    let mean_duration = totals.iter().sum::<u64>() as f64 / (jobs * p.no_idle.len()) as f64;
    let temperature = (0.4 * mean_duration).max(1.0);
    let mut stalled = 0_usize;
    while !budget.stopped()
        && incumbent
            .best
            .as_ref()
            .is_some_and(|(value, _)| *value > bound)
    {
        let mut trial = current.clone();
        let remove_count = (2 + stalled / 16).min(6).min(jobs);
        let mut removed = Vec::with_capacity(remove_count);
        for _ in 0..remove_count {
            let position = rng.index(trial.len());
            removed.push(trial.remove(position));
        }
        let mut trial_score = 0;
        for job in removed {
            let Some(score) = insert_best(&shop, &mut trial, job, budget) else {
                break;
            };
            trial_score = score;
        }
        if trial.len() != jobs {
            break;
        }

        if incumbent
            .best
            .as_ref()
            .is_some_and(|(value, _)| trial_score < *value)
        {
            incumbent.consider(p, shop.earliest(&trial), budget)?;
            stalled = 0;
        } else {
            stalled += 1;
        }
        let worsening = trial_score.saturating_sub(current_score);
        if worsening == 0 || rng.fraction() < (-(worsening as f64) / temperature).exp() {
            current = trial;
            current_score = trial_score;
        }
        if stalled == 96 {
            if let Some((value, best)) = &incumbent.best {
                current.clone_from(&best.permutation);
                current_score = *value;
            }
            stalled = 0;
        }
    }

    Ok(incumbent.best.map(|(_, solution)| solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Independent oracle: solve difference constraints over operation starts.
    /// A no-idle equality is encoded as two inequalities in opposite directions.
    fn constraint_schedule(p: &Problem, permutation: &[usize]) -> Vec<Vec<u64>> {
        let jobs = permutation.len();
        let machines = p.no_idle.len();
        let mut constraints = Vec::new();
        for (machine, &no_idle) in p.no_idle.iter().enumerate() {
            for (position, &job) in permutation.iter().enumerate() {
                let op = machine * jobs + position;
                if position > 0 {
                    let previous_duration =
                        p.processing_times[permutation[position - 1]][machine] as i64;
                    constraints.push((op - 1, op, previous_duration));
                    if no_idle {
                        constraints.push((op, op - 1, -previous_duration));
                    }
                }
                if machine > 0 {
                    let previous_duration = p.processing_times[job][machine - 1] as i64;
                    constraints.push((op - jobs, op, previous_duration));
                }
            }
        }

        let mut starts = vec![0_i64; jobs * machines];
        for _ in 0..=jobs * machines {
            let mut changed = false;
            for &(from, to, lag) in &constraints {
                let ready = starts[from] + lag;
                if starts[to] < ready {
                    changed = true;
                    starts[to] = ready;
                }
            }
            if !changed {
                return starts
                    .chunks(jobs)
                    .enumerate()
                    .map(|(machine, row)| {
                        row.iter()
                            .zip(permutation)
                            .map(|(&start, &job)| start as u64 + p.processing_times[job][machine])
                            .collect()
                    })
                    .collect();
            }
        }
        panic!("difference constraints failed to stabilize")
    }

    fn eight_jobs(flags: [bool; 3]) -> Problem {
        Problem {
            processing_times: vec![
                vec![4, 3, 1],
                vec![2, 2, 5],
                vec![1, 6, 1],
                vec![2, 1, 3],
                vec![3, 5, 2],
                vec![5, 2, 4],
                vec![1, 3, 6],
                vec![2, 0, 2],
            ],
            no_idle: flags.to_vec(),
        }
    }

    fn visit_permutations(order: &mut [usize], prefix: usize, visit: &mut impl FnMut(&[usize])) {
        if prefix == order.len() {
            visit(order);
            return;
        }
        for other in prefix..order.len() {
            order.swap(prefix, other);
            visit_permutations(order, prefix + 1, visit);
            order.swap(prefix, other);
        }
    }

    #[test]
    fn eight_job_permutation_oracle() {
        for flags in [[false; 3], [false, true, false], [true; 3]] {
            let p = eight_jobs(flags);
            let shop = Shop::new(&p);
            let mut permutation: Vec<_> = (0..8).collect();
            let mut optimal = u64::MAX;
            let mut visited = 0;
            visit_permutations(&mut permutation, 0, &mut |sequence| {
                let reference = constraint_schedule(&p, sequence);
                let actual = shop.earliest(sequence);
                assert_eq!(actual.completion_times, reference);
                optimal = optimal.min(reference[2][7]);
                visited += 1;
            });
            assert_eq!(visited, 40_320);
            let mut budget = Budget::new(5.0, 20_000, 41);
            let answer = solve(&p, None, &mut budget).unwrap().unwrap();
            assert_eq!(checked_makespan(&p, &answer), Ok(optimal));
        }
    }

    #[test]
    fn incremental_insertion_matches_every_full_evaluation() {
        let mut rng = Random(1234);
        for _ in 0..120 {
            let jobs = 2 + rng.index(10);
            let machines = 1 + rng.index(6);
            let p = Problem {
                processing_times: (0..jobs)
                    .map(|_| (0..machines).map(|_| rng.index(35) as u64).collect())
                    .collect(),
                no_idle: (0..machines).map(|_| rng.index(2) == 1).collect(),
            };
            let shop = Shop::new(&p);
            let mut order = Vec::new();
            for job in 0..jobs {
                let mut insertion = shop.insertion(&order, job);
                for position in 0..=order.len() {
                    let mut candidate = order.clone();
                    candidate.insert(position, job);
                    let full = shop.earliest(&candidate);
                    assert_eq!(
                        insertion.score(&shop, position),
                        *full.completion_times.last().unwrap().last().unwrap()
                    );
                }
                order.insert(rng.index(order.len() + 1), job);
            }
        }
    }

    #[test]
    fn no_idle_is_distinct_from_no_wait() {
        let p = Problem {
            processing_times: vec![vec![5, 2], vec![5, 2]],
            no_idle: vec![false, true],
        };
        let no_wait = Solution {
            permutation: vec![0, 1],
            completion_times: vec![vec![5, 10], vec![7, 12]],
        };
        assert!(check(&p, &no_wait).unwrap_err().contains("idle time"));
        let with_wait = Shop::new(&p).earliest(&no_wait.permutation);
        assert_eq!(with_wait.completion_times, vec![vec![5, 10], vec![10, 12]]);
        assert_eq!(check(&p, &with_wait), Ok(12.0));
    }

    #[test]
    fn rejects_bad_shapes_overflow_duplicate_jobs_and_precedence() {
        let mut p = eight_jobs([false, true, false]);
        p.processing_times[0].pop();
        assert!(validate(&p).is_err());
        p.processing_times[0].push(u64::MAX);
        assert!(validate(&p).is_err());

        let p = eight_jobs([false, true, false]);
        let order: Vec<_> = (0..8).collect();
        let good = Shop::new(&p).earliest(&order);
        for bad in [
            Solution {
                permutation: vec![0; 8],
                ..good.clone()
            },
            Solution {
                permutation: vec![0, 1, 2, 3, 4, 5, 6, 8],
                ..good.clone()
            },
            Solution {
                completion_times: vec![vec![u64::MAX]; 3],
                ..good.clone()
            },
        ] {
            assert!(check(&p, &bad).is_err());
        }
        let mut early = good;
        early.completion_times[1].iter_mut().for_each(|c| *c -= 1);
        assert!(check(&p, &early).unwrap_err().contains("unavailable"));
        let mut budget = Budget::new(1.0, 0, 41);
        assert!(solve(&p, Some(&early), &mut budget).is_err());
    }

    #[test]
    fn interrupted_search_returns_checked_incumbent() {
        let p = eight_jobs([true, false, true]);
        let order: Vec<_> = (0..8).collect();
        let mut warm = Shop::new(&p).earliest(&order);
        for completion in warm.completion_times.iter_mut().flatten() {
            *completion += 100;
        }
        let warm_value = check(&p, &warm).unwrap();

        let mut stopped = Budget::new(5.0, 0, 41);
        assert!(solve(&p, None, &mut stopped).unwrap().is_none());
        let preserved = solve(&p, Some(&warm), &mut stopped).unwrap().unwrap();
        assert_eq!(preserved.completion_times, warm.completion_times);
        assert_eq!(check(&p, &preserved), Ok(warm_value));

        let mut one_move = Budget::new(5.0, 1, 41);
        let best = solve(&p, Some(&warm), &mut one_move).unwrap().unwrap();
        assert_eq!(check(&p, &best), Ok(warm_value - 100.0));
        assert_eq!(one_move.moves(), 1);
        assert_eq!(one_move.improvements(), 1);

        let mut construct = Budget::new(5.0, 100, 41).construction();
        let answer = solve(&p, None, &mut construct).unwrap().unwrap();
        assert_eq!(check(&p, &answer), Ok(warm_value - 100.0));
        assert_eq!(construct.moves(), 1);
    }
}
