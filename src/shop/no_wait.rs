//! No-wait permutation flow shops with hard due dates.

use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const MAX_JOBS: usize = 2048;
const MAX_OPERATIONS: usize = 100_000;
const MAX_PAIR_OPERATIONS: usize = 25_000_000;
const MAX_TIME: u64 = 1 << 53;
const WINDOW: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    /// Rows are jobs and columns are machines in visiting order.
    pub processing_times: Vec<Vec<u64>>,
    pub due_dates: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    /// Shared permutation for every machine.
    pub sequence: Vec<usize>,
    /// First-machine starts, indexed by job.
    pub start_times: Vec<u64>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let n = p.processing_times.len();
    if !(1..=MAX_JOBS).contains(&n) || p.due_dates.len() != n {
        return Err(format!(
            "expected 1 to {MAX_JOBS} jobs and one due date per job"
        ));
    }
    let m = p.processing_times[0].len();
    if m == 0 || m > MAX_PAIR_OPERATIONS / (n * n) {
        return Err(format!(
            "expected at least one machine and at most {MAX_PAIR_OPERATIONS} job-pair machine entries"
        ));
    }
    if m > MAX_OPERATIONS / n {
        return Err(format!("expected at most {MAX_OPERATIONS} operations"));
    }
    if p.due_dates.iter().any(|&date| date > MAX_TIME) {
        return Err(format!("due dates must be at most {MAX_TIME}"));
    }
    let mut horizon = 0_u64;
    for (job, row) in p.processing_times.iter().enumerate() {
        if row.len() != m || row.contains(&0) {
            return Err(format!("job {job} needs {m} positive processing times"));
        }
        for &duration in row {
            horizon = horizon
                .checked_add(duration)
                .filter(|&value| value <= MAX_TIME)
                .ok_or_else(|| format!("total processing time must be at most {MAX_TIME}"))?;
        }
    }
    Ok(())
}

fn check_schedule(p: &Problem, s: &Solution) -> Result<u64, String> {
    let n = p.processing_times.len();
    if s.sequence.len() != n || s.start_times.len() != n {
        return Err("sequence and start_times must each have one entry per job".into());
    }
    let mut seen = vec![false; n];
    let mut machine_end = vec![0; p.processing_times[0].len()];
    for &job in &s.sequence {
        if job >= n || std::mem::replace(&mut seen[job], true) {
            return Err(format!("invalid or repeated job {job} in sequence"));
        }
        let mut next_start = s.start_times[job];
        for (machine, (&duration, previous_end)) in p.processing_times[job]
            .iter()
            .zip(&mut machine_end)
            .enumerate()
        {
            if next_start < *previous_end {
                return Err(format!(
                    "job {job} conflicts with an earlier job on machine {machine}"
                ));
            }
            // The witness has no independent operation starts that can introduce waiting.
            next_start = next_start
                .checked_add(duration)
                .ok_or_else(|| format!("completion time overflows for job {job}"))?;
            *previous_end = next_start;
        }
        if next_start > p.due_dates[job] {
            return Err(format!(
                "job {job} completes at {next_start} after its due date"
            ));
        }
    }
    Ok(*machine_end.last().unwrap())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    check_schedule(p, s).map(|value| value as f64)
}

// Direct construction is useful before we spend any budget on the pair matrix.
fn dispatch(p: &Problem, sequence: &[usize], budget: &mut Budget) -> Option<Solution> {
    let mut ends = vec![0_u64; p.processing_times[0].len()];
    let mut starts = vec![0; sequence.len()];
    for &job in sequence {
        if !budget.tick() {
            return None;
        }
        let row = &p.processing_times[job];
        let mut offset = 0;
        let mut start = 0;
        for (&end, &duration) in ends.iter().zip(row) {
            start = start.max(end.saturating_sub(offset));
            offset += duration;
        }
        if start + offset > p.due_dates[job] {
            return None;
        }
        starts[job] = start;
        let mut time = start;
        for (end, &duration) in ends.iter_mut().zip(row) {
            time += duration;
            *end = time;
        }
    }
    Some(Solution {
        sequence: sequence.to_vec(),
        start_times: starts,
    })
}

struct Shop<'a> {
    p: &'a Problem,
    totals: Vec<u64>,
    // Additional last-machine completion time when a job follows its predecessor.
    contribution: Vec<Vec<u64>>,
    cheapest_in: Vec<u64>,
}

impl<'a> Shop<'a> {
    fn new(p: &'a Problem, budget: &mut Budget) -> Option<Self> {
        let n = p.processing_times.len();
        let totals: Vec<u64> = p
            .processing_times
            .iter()
            .map(|row| row.iter().sum())
            .collect();
        let mut cheapest_in = totals.clone();
        let mut contribution = Vec::with_capacity(n);
        for (before, first) in p.processing_times.iter().enumerate() {
            if !budget.tick() {
                return None;
            }
            let mut row = vec![0; n];
            for (after, second) in p.processing_times.iter().enumerate() {
                if before == after {
                    continue;
                }
                let mut before_completion = 0_u64;
                let mut after_offset = 0;
                let mut separation = 0;
                for (&first_op, &second_op) in first.iter().zip(second) {
                    before_completion += first_op;
                    separation = separation.max(before_completion.saturating_sub(after_offset));
                    after_offset += second_op;
                }
                let increment = separation + totals[after] - totals[before];
                row[after] = increment;
                cheapest_in[after] = cheapest_in[after].min(increment);
            }
            contribution.push(row);
        }
        Some(Self {
            p,
            totals,
            contribution,
            cheapest_in,
        })
    }

    fn edge(&self, before: Option<usize>, after: usize) -> u64 {
        before.map_or(self.totals[after], |job| self.contribution[job][after])
    }

    fn profile(&self, order: &[usize]) -> Vec<u64> {
        let mut before = None;
        let mut end = 0;
        order
            .iter()
            .map(|&job| {
                end += self.edge(before, job);
                before = Some(job);
                end
            })
            .collect()
    }

    fn witness(&self, order: &[usize]) -> Solution {
        let mut starts = vec![0; order.len()];
        for (&job, end) in order.iter().zip(self.profile(order)) {
            starts[job] = end - self.totals[job];
        }
        Solution {
            sequence: order.to_vec(),
            start_times: starts,
        }
    }

    fn best_insertion(
        &self,
        order: &[usize],
        job: usize,
        budget: &mut Budget,
    ) -> Option<(u64, usize)> {
        let completion = self.profile(order);
        let makespan = completion.last().copied().unwrap_or(0);
        let mut suffix_slack = vec![u64::MAX; order.len() + 1];
        for (pos, &existing) in order.iter().enumerate().rev() {
            suffix_slack[pos] =
                suffix_slack[pos + 1].min(self.p.due_dates[existing].checked_sub(completion[pos])?);
        }
        let mut best = None;
        for pos in 0..=order.len() {
            if !budget.tick() {
                break;
            }
            let prefix = pos.checked_sub(1);
            let end =
                prefix.map_or(0, |i| completion[i]) + self.edge(prefix.map(|i| order[i]), job);
            if end > self.p.due_dates[job] {
                continue;
            }
            let new_makespan = if let Some(&next) = order.get(pos) {
                let delay = end + self.contribution[job][next] - completion[pos];
                if delay > suffix_slack[pos] {
                    continue;
                }
                makespan + delay
            } else {
                end
            };
            if best.is_none_or(|(value, _)| new_makespan < value) {
                best = Some((new_makespan, pos));
            }
        }
        best
    }

    fn insert_by_priority(&self, priority: &[usize], budget: &mut Budget) -> Option<Vec<usize>> {
        let mut order = Vec::with_capacity(priority.len());
        for &job in priority {
            let (_, pos) = self.best_insertion(&order, job, budget)?;
            order.insert(pos, job);
        }
        Some(order)
    }

    fn beam(
        &self,
        width: usize,
        upper: u64,
        priority: &[usize],
        budget: &mut Budget,
    ) -> Option<Vec<usize>> {
        let n = self.totals.len();
        if n > u64::BITS as usize {
            return None;
        }
        struct State {
            remaining: u64,
            bound: u64,
            estimate: u64,
            end: u64,
            last: Option<usize>,
            order: [u8; 64],
        }
        let mut states = vec![State {
            remaining: u64::MAX >> (64 - n),
            bound: self.cheapest_in.iter().sum(),
            estimate: 0,
            end: 0,
            last: None,
            order: [0; 64],
        }];
        for pos in 0..n {
            let mut next = HashMap::<(u64, usize), State>::new();
            'states: for state in states {
                for &job in priority {
                    let bit = 1 << job;
                    if state.remaining & bit == 0 {
                        continue;
                    }
                    if !budget.tick() {
                        break 'states;
                    }
                    let end = state.end + self.edge(state.last, job);
                    let bound = state.bound - self.cheapest_in[job];
                    if end > self.p.due_dates[job] || end + bound >= upper {
                        continue;
                    }
                    let remaining = state.remaining ^ bit;
                    let mut unseen = remaining;
                    let mut first_edge_extra = u64::MAX;
                    while unseen != 0 {
                        let future = unseen.trailing_zeros() as usize;
                        let edge = self.contribution[job][future];
                        // Skipping intermediate jobs can only move a job earlier.
                        if end + edge > self.p.due_dates[future] {
                            break;
                        }
                        first_edge_extra = first_edge_extra.min(edge - self.cheapest_in[future]);
                        unseen &= unseen - 1;
                    }
                    if unseen != 0 {
                        continue;
                    }
                    // The first remaining edge must leave this job. Use its
                    // cheapest surcharge over the unrestricted incoming bound.
                    let estimate = end + bound + if remaining == 0 { 0 } else { first_edge_extra };
                    if estimate >= upper {
                        continue;
                    }
                    if next
                        .get(&(remaining, job))
                        .is_none_or(|prior| end < prior.end)
                    {
                        let mut order = state.order;
                        order[pos] = job as u8;
                        next.insert(
                            (remaining, job),
                            State {
                                remaining,
                                bound,
                                estimate,
                                end,
                                last: Some(job),
                                order,
                            },
                        );
                    }
                }
            }
            states = next.into_values().collect();
            if states.is_empty() {
                return None;
            }
            states.sort_unstable_by_key(|state| (state.estimate, state.remaining, state.last));
            states.truncate(width);
        }
        states.first().map(|state| {
            state.order[..n]
                .iter()
                .map(|&job| usize::from(job))
                .collect()
        })
    }

    fn repair_window(
        &self,
        order: &[usize],
        left: usize,
        budget: &mut Budget,
    ) -> Option<Vec<usize>> {
        let right = (left + WINDOW).min(order.len());
        let block = &order[left..right];
        let len = block.len();
        let full = (1 << len) - 1;
        let completion = self.profile(order);
        let before = left.checked_sub(1).map(|i| order[i]);
        let prefix_end = left.checked_sub(1).map_or(0, |i| completion[i]);
        let after = order.get(right).copied();
        let incumbent_finish = completion[right.min(order.len() - 1)];
        let mut finish = [[u64::MAX; WINDOW]; 1 << WINDOW];
        let mut parent = [[0; WINDOW]; 1 << WINDOW];
        for (i, &job) in block.iter().enumerate() {
            let end = prefix_end + self.edge(before, job);
            if end <= self.p.due_dates[job] {
                finish[1 << i][i] = end;
            }
        }
        'repair: for done in 1..full {
            for (last, &prior) in block.iter().enumerate() {
                let end = finish[done][last];
                if end >= incumbent_finish {
                    continue;
                }
                for (i, &job) in block.iter().enumerate() {
                    let bit = 1 << i;
                    if done & bit != 0 {
                        continue;
                    }
                    if !budget.tick() {
                        break 'repair;
                    }
                    let next_end = end + self.contribution[prior][job];
                    if next_end < finish[done | bit][i] && next_end <= self.p.due_dates[job] {
                        finish[done | bit][i] = next_end;
                        parent[done | bit][i] = last;
                    }
                }
            }
        }
        // The fixed suffix completes earlier whenever its first job does.
        let (_, mut last) = block
            .iter()
            .enumerate()
            .filter_map(|(i, &job)| {
                let edge = after.map_or(0, |next| self.contribution[job][next]);
                let end = finish[full][i].saturating_add(edge);
                (end < incumbent_finish).then_some((end, i))
            })
            .min()?;
        let mut done = full;
        let mut repaired = order.to_vec();
        for pos in (left..right).rev() {
            repaired[pos] = block[last];
            let previous = parent[done][last];
            done ^= 1 << last;
            last = previous;
        }
        Some(repaired)
    }
}

#[derive(Default)]
struct Best {
    solution: Option<Solution>,
    objective: Option<u64>,
}

impl Best {
    fn consider(
        &mut self,
        p: &Problem,
        candidate: Solution,
        budget: &mut Budget,
    ) -> Result<bool, String> {
        let value = check_schedule(p, &candidate)?;
        if self.objective.is_none_or(|best| value < best) {
            self.solution = Some(candidate);
            self.objective = Some(value);
            budget.record(value as f64);
            return Ok(true);
        }
        Ok(false)
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = Best::default();
    if let Some(solution) = initial {
        best.consider(p, solution.clone(), budget)
            .map_err(|err| format!("invalid initial solution: {err}"))?;
    }
    if budget.stopped() || (budget.construct_only() && best.solution.is_some()) {
        return Ok(best.solution);
    }

    let n = p.processing_times.len();
    let mut due_order: Vec<_> = (0..n).collect();
    let tie_break = |job| (job + (budget.seed() as usize % n)) % n;
    due_order.sort_unstable_by_key(|&job| (p.due_dates[job], tie_break(job)));
    if let Some(solution) = dispatch(p, &due_order, budget) {
        best.consider(p, solution, budget)?;
    }
    if budget.construct_only() && best.solution.is_some() {
        return Ok(best.solution);
    }
    if let Some(previous) = initial {
        if let Some(solution) = dispatch(p, &previous.sequence, budget) {
            best.consider(p, solution, budget)?;
        }
    }

    let Some(shop) = Shop::new(p, budget) else {
        return Ok(best.solution);
    };
    if (0..n).any(|job| shop.totals[job] > p.due_dates[job]) {
        return Ok(best.solution);
    }
    let mut slack_order = due_order.clone();
    slack_order.sort_by_key(|&job| p.due_dates[job] - shop.totals[job]);
    for order in [&due_order, &slack_order] {
        if let Some(sequence) = shop.insert_by_priority(order, budget) {
            best.consider(p, shop.witness(&sequence), budget)?;
            if budget.construct_only() {
                return Ok(best.solution);
            }
        }
    }
    let beam_widths: &[usize] = match n {
        1..=20 => &[64, 512, 2048, 8192, 32768],
        21..=24 => &[64, 512, 2048, 8192],
        _ => &[64, 512, 2048],
    };
    for &width in beam_widths {
        if budget.stopped() {
            break;
        }
        if let Some(order) = shop.beam(
            width,
            best.objective.unwrap_or(u64::MAX),
            &due_order,
            budget,
        ) {
            best.consider(p, shop.witness(&order), budget)?;
            if budget.construct_only() {
                return Ok(best.solution);
            }
        }
    }

    let Some(mut order) = best
        .solution
        .as_ref()
        .map(|solution| solution.sequence.clone())
    else {
        return Ok(None);
    };
    let offset = budget.seed() as usize % n;
    loop {
        let mut improved = false;
        let windows = n.saturating_sub(WINDOW) + 1;
        for i in 0..windows {
            if budget.stopped() {
                break;
            }
            let left = (i + offset) % windows;
            if let Some(repaired) = shop.repair_window(&order, left, budget) {
                if best.consider(p, shop.witness(&repaired), budget)? {
                    order = repaired;
                    improved = true;
                }
            }
        }
        if n <= WINDOW || budget.stopped() {
            break;
        }
        for i in 0..n {
            if budget.stopped() {
                break;
            }
            let from = (i + offset) % n;
            let mut moved = order.clone();
            let job = moved.remove(from);
            if let Some((value, pos)) = shop.best_insertion(&moved, job, budget) {
                if value < best.objective.unwrap() {
                    moved.insert(pos, job);
                    best.consider(p, shop.witness(&moved), budget)?;
                    order = moved;
                    improved = true;
                }
            }
        }
        if !improved {
            break;
        }
    }
    Ok(best.solution)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eight_jobs() -> Problem {
        Problem {
            processing_times: vec![
                vec![3, 6, 5],
                vec![4, 5, 2],
                vec![1, 4, 5],
                vec![3, 2, 5],
                vec![7, 5, 1],
                vec![6, 2, 2],
                vec![2, 3, 7],
                vec![3, 6, 4],
            ],
            due_dates: vec![37, 38, 27, 35, 30, 38, 49, 46],
        }
    }

    // Try each integral start against prior intervals on all machines. This uses
    // neither the search contribution matrix nor its independent production checker.
    fn reference(p: &Problem, order: &[usize]) -> (Vec<u64>, Vec<u64>) {
        let mut intervals = vec![Vec::<(u64, u64)>::new(); p.processing_times[0].len()];
        let mut starts = vec![0; p.processing_times.len()];
        let mut completions = vec![0; p.processing_times.len()];
        for &job in order {
            let row = &p.processing_times[job];
            let mut time = 0;
            'start: loop {
                let mut operation = time;
                for (&duration, history) in row.iter().zip(&intervals) {
                    if history.iter().any(|(_, end)| operation < *end) {
                        time += 1;
                        continue 'start;
                    }
                    operation += duration;
                }
                break;
            }
            starts[job] = time;
            for (&duration, history) in row.iter().zip(&mut intervals) {
                history.push((time, time + duration));
                time += duration;
            }
            completions[job] = time;
        }
        (starts, completions)
    }

    fn minimum(p: &Problem, order: &mut [usize], pos: usize) -> u64 {
        if pos == order.len() {
            let (_, ends) = reference(p, order);
            if ends.iter().zip(&p.due_dates).any(|(end, due)| end > due) {
                return u64::MAX;
            }
            return *ends.iter().max().unwrap();
        }
        let mut best = u64::MAX;
        for next in pos..order.len() {
            order.swap(pos, next);
            best = best.min(minimum(p, order, pos + 1));
            order.swap(pos, next);
        }
        best
    }

    #[test]
    fn independent_eight_job_oracle_and_window_repair() {
        let p = eight_jobs();
        let mut order = (0..8).collect::<Vec<_>>();
        let optimum = minimum(&p, &mut order, 0);
        assert_eq!(optimum, 42);
        let mut budget = Budget::new(5.0, 100_000, 41);
        let result = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &result), Ok(optimum as f64));
        let shop = Shop::new(&p, &mut budget).unwrap();
        let repaired = shop
            .repair_window(&[2, 0, 4, 5, 3, 1, 6, 7], 0, &mut budget)
            .unwrap();
        assert_eq!(check(&p, &shop.witness(&repaired)), Ok(optimum as f64));
    }

    #[test]
    fn insertion_matches_the_reference_on_every_trial() {
        let mut p = eight_jobs();
        let mut order = (0..8).collect::<Vec<_>>();
        let mut rng = 9_u64;
        for _ in 0..24 {
            for i in (1..order.len()).rev() {
                rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
                order.swap(i, (rng >> 32) as usize % (i + 1));
            }
            // The incumbent is feasible with varied slack by job.
            let (_, ends) = reference(&p, &order);
            for (job, due) in p.due_dates.iter_mut().enumerate() {
                *due = ends[job] + ((rng >> (job * 4)) & 7);
            }
            let mut budget = Budget::new(5.0, 20_000, 41);
            let shop = Shop::new(&p, &mut budget).unwrap();
            for from in 0..order.len() {
                let mut reduced = order.clone();
                let job = reduced.remove(from);
                let mut expected = None;
                for pos in 0..=reduced.len() {
                    let mut moved = reduced.clone();
                    moved.insert(pos, job);
                    let (starts, completions) = reference(&p, &moved);
                    let feasible = completions
                        .iter()
                        .zip(&p.due_dates)
                        .all(|(end, due)| end <= due);
                    let witness = shop.witness(&moved);
                    assert_eq!(witness.start_times, starts);
                    assert_eq!(check(&p, &witness).is_ok(), feasible);
                    if feasible {
                        let value = *completions.iter().max().unwrap();
                        if expected.is_none_or(|(best, _)| value < best) {
                            expected = Some((value, pos));
                        }
                    }
                }
                assert_eq!(shop.best_insertion(&reduced, job, &mut budget), expected);
            }
        }
    }

    #[test]
    fn deadlines_rule_out_the_shorter_sequence() {
        let p = Problem {
            processing_times: eight_jobs().processing_times[..5].to_vec(),
            due_dates: vec![30, 28, 22, 26, 20],
        };
        let sequence = vec![2, 1, 3, 0, 4];
        let (start_times, ends) = reference(&p, &sequence);
        let bad = Solution {
            sequence,
            start_times,
        };
        assert_eq!(ends.iter().max(), Some(&26));
        assert_eq!(ends[4] - p.due_dates[4], 6);
        assert!(check(&p, &bad).unwrap_err().contains("due date"));
        let mut budget = Budget::new(1.0, 20_000, 41);
        let result = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &result), Ok(28.));
    }

    #[test]
    fn machine_gaps_and_intra_job_waiting_are_distinct() {
        let p = Problem {
            processing_times: vec![vec![1, 5], vec![1, 1]],
            due_dates: vec![6, 7],
        };
        // Starts [0, 1] on machine 0 and [1, 6] on machine 1 give a no-idle
        // schedule with four units of intra-job waiting for the second job.
        let mut s = Solution {
            sequence: vec![0, 1],
            start_times: vec![0, 1],
        };
        assert!(check(&p, &s).unwrap_err().contains("machine 1"));
        // To achieve zero intra-job waiting, machine 0 must idle before job 1.
        s.start_times[1] = 5;
        assert_eq!(check(&p, &s), Ok(7.));
    }

    #[test]
    fn interrupted_search_retains_checked_start() {
        let mut p = eight_jobs();
        for due in &mut p.due_dates {
            *due += 20;
        }
        let sequence = (0..8).collect::<Vec<_>>();
        let (mut start_times, _) = reference(&p, &sequence);
        for start in &mut start_times {
            *start += 3;
        }
        let warm = Solution {
            sequence,
            start_times,
        };
        let mut halted = Budget::new(0., 0, 41);
        let kept = solve(&p, Some(&warm), &mut halted).unwrap().unwrap();
        assert_eq!(kept.start_times, warm.start_times);
        assert_eq!(kept.sequence, warm.sequence);
        let mut budget = Budget::new(1., 100_000, 41);
        let better = solve(&p, Some(&warm), &mut budget).unwrap().unwrap();
        assert!(check(&p, &better).unwrap() < check(&p, &warm).unwrap());
        let mut bad = warm;
        bad.sequence[0] = bad.sequence[1];
        assert!(solve(&p, Some(&bad), &mut halted)
            .unwrap_err()
            .contains("initial solution"));
    }

    #[test]
    fn malformed_and_infeasible_instances_are_distinct() {
        let mut p = Problem {
            processing_times: vec![vec![2]],
            due_dates: vec![1],
        };
        let mut budget = Budget::new(1., 10_000, 41);
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
        p.due_dates[0] = 2;
        let mut budget = Budget::new(1., 10_000, 41).construction();
        assert_eq!(
            check(&p, &solve(&p, None, &mut budget).unwrap().unwrap()),
            Ok(2.)
        );
        let mut s = Solution {
            sequence: vec![1],
            start_times: vec![0],
        };
        assert!(check(&p, &s).is_err());
        s.sequence[0] = 0;
        s.start_times[0] = u64::MAX;
        assert!(check(&p, &s).is_err());
        p.processing_times[0][0] = u64::MAX;
        assert!(validate(&p).is_err());
        p.processing_times = vec![vec![1, 2], vec![2]];
        p.due_dates = vec![5, 5];
        assert!(validate(&p).is_err());
        p.processing_times = vec![vec![1, 0], vec![2, 1]];
        assert!(validate(&p).is_err());
    }
}
