//! Flexible job shops with optional nonmigratory preemption.

use crate::Budget;
use serde::{Deserialize, Serialize};
use std::{cmp::Reverse, collections::BinaryHeap, ops::Range};

const MAX_OPERATIONS: usize = 20_000;
const MAX_ALTERNATIVES: usize = 250_000;
const MAX_EXACT_TIME: u64 = 1 << 53;
const REPAIR_SIZE: usize = 8;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub machine_count: usize,
    pub jobs: Vec<Vec<Operation>>,
    #[serde(default)]
    pub preemption_allowed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub alternatives: Vec<Alternative>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alternative {
    pub machine: usize,
    pub duration: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub jobs: Vec<Vec<Placement>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub machine: usize,
    pub fragments: Vec<Fragment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fragment {
    pub start: u64,
    pub end: u64,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if !(1..=MAX_OPERATIONS).contains(&p.machine_count) {
        return Err(format!(
            "machine_count must be between 1 and {MAX_OPERATIONS}"
        ));
    }
    if p.jobs.is_empty() || p.jobs.len() > MAX_OPERATIONS {
        return Err("invalid number of jobs".into());
    }
    let mut operation_count = 0;
    let mut alternative_count = 0;
    let mut horizon = 0_u64;
    let mut seen = vec![0; p.machine_count];
    for (job, operations) in p.jobs.iter().enumerate() {
        if operations.is_empty() || operations.len() > MAX_OPERATIONS - operation_count {
            return Err(format!("invalid operation count for job {job}"));
        }
        for (index, operation) in operations.iter().enumerate() {
            if operation.alternatives.is_empty()
                || operation.alternatives.len() > MAX_ALTERNATIVES - alternative_count
            {
                return Err(format!(
                    "invalid alternative count for job {job}, operation {index}"
                ));
            }
            operation_count += 1;
            alternative_count += operation.alternatives.len();
            let mut longest = 0;
            for choice in &operation.alternatives {
                if choice.machine >= p.machine_count || choice.duration == 0 {
                    return Err(format!(
                        "invalid machine or duration for job {job}, operation {index}"
                    ));
                }
                if seen[choice.machine] == operation_count {
                    return Err(format!(
                        "duplicate machine for job {job}, operation {index}"
                    ));
                }
                seen[choice.machine] = operation_count;
                longest = longest.max(choice.duration);
            }
            horizon = horizon
                .checked_add(longest)
                .filter(|&time| time <= MAX_EXACT_TIME)
                .ok_or("total duration exceeds the exact makespan range")?;
        }
    }
    Ok(())
}

fn checked_makespan(p: &Problem, s: &Solution) -> Result<u64, String> {
    if s.jobs.len() != p.jobs.len() {
        return Err("wrong number of job rows in solution".into());
    }
    let mut machines = vec![Vec::new(); p.machine_count];
    let mut makespan = 0;
    for (job, (operations, placements)) in p.jobs.iter().zip(&s.jobs).enumerate() {
        if placements.len() != operations.len() {
            return Err(format!("wrong number of placements for job {job}"));
        }
        let mut previous_end = 0;
        for (index, (operation, placement)) in operations.iter().zip(placements).enumerate() {
            let choice = operation
                .alternatives
                .iter()
                .find(|a| a.machine == placement.machine)
                .ok_or_else(|| format!("ineligible machine for job {job}, operation {index}"))?;
            if placement.fragments.is_empty()
                || placement
                    .fragments
                    .first()
                    .is_some_and(|f| f.start < previous_end)
            {
                return Err(format!(
                    "missing fragments or violated precedence for job {job}, operation {index}"
                ));
            }
            let mut volume = 0;
            for (part, fragment) in placement.fragments.iter().enumerate() {
                if fragment.end <= fragment.start || fragment.end > MAX_EXACT_TIME {
                    return Err(format!("invalid fragment for job {job}, operation {index}"));
                }
                if part > 0
                    && (fragment.start < previous_end
                        || (!p.preemption_allowed && fragment.start != previous_end))
                {
                    return Err(format!("unordered, overlapping, or disallowed split fragments for job {job}, operation {index}"));
                }
                volume += fragment.end - fragment.start;
                previous_end = fragment.end;
                machines[placement.machine].push(*fragment);
            }
            if volume != choice.duration {
                return Err(format!(
                    "wrong processing volume for job {job}, operation {index}"
                ));
            }
        }
        makespan = makespan.max(previous_end);
    }
    for (machine, fragments) in machines.iter_mut().enumerate() {
        fragments.sort_unstable_by_key(|f| f.start);
        if fragments.windows(2).any(|pair| pair[0].end > pair[1].start) {
            return Err(format!("overlapping fragments on machine {machine}"));
        }
    }
    Ok(makespan)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    checked_makespan(p, s).map(|value| value as f64)
}

struct Shop<'a> {
    problem: &'a Problem,
    tasks: Vec<&'a Operation>,
    ranges: Vec<Range<usize>>,
    predecessor: Vec<Option<usize>>,
    successor: Vec<Option<usize>>,
    tail: Vec<u64>,
    bound: u64,
}

impl<'a> Shop<'a> {
    fn new(problem: &'a Problem) -> Self {
        let mut tasks = Vec::new();
        let mut ranges = Vec::new();
        let mut predecessor = Vec::new();
        let mut successor = Vec::new();
        let mut tail = Vec::new();
        let mut mandatory = vec![0; problem.machine_count];
        let mut bound = 0;
        for job in &problem.jobs {
            let range = tasks.len()..tasks.len() + job.len();
            tasks.extend(job);
            let mut left = 0;
            tail.resize(range.end, 0);
            for (id, op) in range.clone().zip(job).rev() {
                tail[id] = left;
                left += op.alternatives.iter().map(|a| a.duration).min().unwrap();
                if let [alternative] = op.alternatives.as_slice() {
                    mandatory[alternative.machine] += alternative.duration;
                }
            }
            for id in range.clone() {
                predecessor.push((id > range.start).then(|| id - 1));
                successor.push((id + 1 < range.end).then_some(id + 1));
            }
            bound = bound.max(left);
            ranges.push(range);
        }
        bound = bound.max(mandatory.into_iter().max().unwrap());
        Self {
            problem,
            tasks,
            ranges,
            predecessor,
            successor,
            tail,
            bound,
        }
    }

    fn priority_order(&self, random: Option<&mut Random>) -> Vec<usize> {
        let mut random = random;
        let mut priority = |id: usize| random.as_deref_mut().map_or(self.tail[id], Random::next);
        let mut ready = BinaryHeap::new();
        for range in &self.ranges {
            ready.push((priority(range.start), Reverse(range.start)));
        }
        let mut order = Vec::with_capacity(self.tasks.len());
        while let Some((_, Reverse(task))) = ready.pop() {
            order.push(task);
            if let Some(next) = self.successor[task] {
                ready.push((priority(next), Reverse(next)));
            }
        }
        order
    }

    fn decode(&self, plan: &Plan, fit_gaps: bool, budget: &Budget) -> Option<Schedule> {
        let mut slots = vec![None::<Slot>; self.tasks.len()];
        let mut machines: Vec<Vec<Fragment>> = vec![Vec::new(); self.problem.machine_count];
        let mut makespan = 0;
        for (step, &id) in plan.order.iter().enumerate() {
            if step % 64 == 0 && budget.remaining() <= 0.0 {
                return None;
            }
            let ready = self.predecessor[id].map_or(0, |pred| slots[pred].unwrap().fragment.end);
            let alternatives = &self.tasks[id].alternatives;
            let choices = plan.choices[id].map_or(0..alternatives.len(), |i| i..i + 1);
            let (slot, position) = choices
                .map(|i| {
                    let a = alternatives[i];
                    let calendar = &machines[a.machine];
                    let (start, position) = if fit_gaps {
                        find_gap(calendar, ready, a.duration)
                    } else {
                        (
                            calendar.last().map_or(ready, |f| ready.max(f.end)),
                            calendar.len(),
                        )
                    };
                    (
                        Slot {
                            machine: a.machine,
                            fragment: Fragment {
                                start,
                                end: start + a.duration,
                            },
                        },
                        position,
                    )
                })
                .min_by_key(|(slot, _)| (slot.fragment.end, slot.fragment.start, slot.machine))
                .unwrap();
            makespan = makespan.max(slot.fragment.end);
            machines[slot.machine].insert(position, slot.fragment);
            slots[id] = Some(slot);
        }
        Some(Schedule {
            slots: slots.into_iter().map(Option::unwrap).collect(),
            makespan,
        })
    }

    fn witness(&self, schedule: &Schedule) -> Solution {
        Solution {
            jobs: self
                .ranges
                .iter()
                .map(|range| {
                    schedule.slots[range.clone()]
                        .iter()
                        .map(|slot| Placement {
                            machine: slot.machine,
                            fragments: vec![slot.fragment],
                        })
                        .collect()
                })
                .collect(),
        }
    }

    fn critical(&self, schedule: &Schedule) -> Vec<usize> {
        schedule
            .slots
            .iter()
            .enumerate()
            .filter_map(|(id, slot)| {
                (slot.fragment.end + self.tail[id] == schedule.makespan).then_some(id)
            })
            .collect()
    }
}

fn find_gap(calendar: &[Fragment], ready: u64, duration: u64) -> (u64, usize) {
    let first = calendar.partition_point(|fragment| fragment.end <= ready);
    let mut start = ready;
    for (index, fragment) in calendar.iter().enumerate().skip(first) {
        if start + duration <= fragment.start {
            return (start, index);
        }
        start = fragment.end;
    }
    (start, calendar.len())
}

#[derive(Clone, Copy)]
struct Slot {
    machine: usize,
    fragment: Fragment,
}

struct Schedule {
    slots: Vec<Slot>,
    makespan: u64,
}

#[derive(Clone)]
struct Plan {
    order: Vec<usize>,
    choices: Vec<Option<usize>>,
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn index(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }
}

fn positions(plan: &Plan) -> Vec<usize> {
    let mut positions = vec![0; plan.order.len()];
    for (index, &id) in plan.order.iter().enumerate() {
        positions[id] = index;
    }
    positions
}

fn neighbor(
    shop: &Shop<'_>,
    plan: &Plan,
    positions: &[usize],
    critical: &[usize],
    random: &mut Random,
) -> Plan {
    let mut trial = plan.clone();
    let id = if random.index(3) == 0 {
        random.index(plan.order.len())
    } else {
        critical[random.index(critical.len())]
    };
    let choices = shop.tasks[id].alternatives.len();
    if choices > 1 && random.index(3) != 0 {
        let mode = random.index(choices + 1);
        trial.choices[id] = (mode < choices).then_some(mode);
    } else {
        let from = positions[id];
        let mut first = shop.predecessor[id].map_or(0, |op| positions[op] + 1);
        let mut last = shop.successor[id].map_or(plan.order.len() - 1, |op| positions[op] - 1);
        if random.index(3) != 0 {
            first = first.max(from.saturating_sub(4));
            last = last.min(from + 4);
        }
        let to = first + random.index(last - first + 1);
        trial.order.remove(from);
        trial.order.insert(to, id);
    }
    trial
}

struct Window {
    job: usize,
    operation: usize,
    release: u64,
    deadline: u64,
    duration: u64,
}

fn window(s: &Solution, job: usize, operation: usize, target: u64) -> Window {
    let row = &s.jobs[job];
    let release = if operation == 0 {
        0
    } else {
        row[operation - 1].fragments.last().unwrap().end
    };
    let deadline = row
        .get(operation + 1)
        .map_or(target, |next| next.fragments[0].start.min(target));
    let duration = row[operation]
        .fragments
        .iter()
        .map(|f| f.end - f.start)
        .sum();
    Window {
        job,
        operation,
        release,
        deadline,
        duration,
    }
}

// Earliest-deadline scheduling is exact within this fixed single-machine neighborhood.
fn fill_windows(windows: &[Window], fixed: &[Fragment]) -> Option<Vec<Vec<Fragment>>> {
    let mut durations: Vec<_> = windows.iter().map(|w| w.duration).collect();
    let mut fragments: Vec<Vec<Fragment>> = vec![Vec::new(); windows.len()];
    let mut time = windows.iter().map(|w| w.release).min()?;
    let mut remaining = windows.len();
    let mut block = fixed.partition_point(|f| f.end <= time);
    while remaining > 0 {
        if let Some(fragment) = fixed.get(block) {
            if fragment.start <= time {
                time = time.max(fragment.end);
                block += 1;
                continue;
            }
        }
        let mut next_release = u64::MAX;
        let mut ready: Option<usize> = None;
        for (i, w) in windows.iter().enumerate() {
            if durations[i] == 0 {
                continue;
            }
            if w.release > time {
                next_release = next_release.min(w.release);
            } else if ready.is_none_or(|r| w.deadline < windows[r].deadline) {
                ready = Some(i);
            }
        }
        let Some(i) = ready else {
            time = next_release;
            continue;
        };
        let end = (time + durations[i])
            .min(windows[i].deadline)
            .min(next_release)
            .min(fixed.get(block).map_or(u64::MAX, |f| f.start));
        if end <= time {
            return None;
        }
        if let Some(last) = fragments[i].last_mut().filter(|f| f.end == time) {
            last.end = end;
        } else {
            fragments[i].push(Fragment { start: time, end });
        }
        durations[i] -= end - time;
        remaining -= usize::from(durations[i] == 0);
        time = end;
    }
    Some(fragments)
}

fn repair(s: &Solution, makespan: u64) -> Option<Solution> {
    let target = makespan - 1;
    let mut machine = None;
    let mut selected = vec![None; s.jobs.len()];
    let mut windows = Vec::new();
    for (job, row) in s.jobs.iter().enumerate() {
        let last = row.last().unwrap();
        if last.fragments.last().unwrap().end > target {
            if machine.is_some_and(|m| m != last.machine) || windows.len() == REPAIR_SIZE {
                return None;
            }
            machine = Some(last.machine);
            let operation = row.len() - 1;
            selected[job] = Some(operation);
            windows.push(window(s, job, operation, target));
        }
    }
    let machine = machine?;
    let left = windows.iter().map(|w| w.release).min()?;
    for (job, row) in s.jobs.iter().enumerate() {
        if windows.len() == REPAIR_SIZE {
            break;
        }
        if selected[job].is_some() {
            continue;
        }
        if let Some(operation) = row.iter().position(|placement| {
            placement.machine == machine
                && placement
                    .fragments
                    .iter()
                    .any(|f| f.start < target && f.end > left)
        }) {
            selected[job] = Some(operation);
            windows.push(window(s, job, operation, target));
        }
    }
    let mut fixed = Vec::new();
    for (row, chosen) in s.jobs.iter().zip(selected) {
        for (operation, placement) in row.iter().enumerate() {
            if placement.machine == machine && Some(operation) != chosen {
                fixed.extend_from_slice(&placement.fragments);
            }
        }
    }
    fixed.sort_unstable_by_key(|f| f.start);
    let fragments = fill_windows(&windows, &fixed)?;
    let mut candidate = s.clone();
    for (w, parts) in windows.into_iter().zip(fragments) {
        candidate.jobs[w.job][w.operation].fragments = parts;
    }
    Some(candidate)
}

fn keep(
    p: &Problem,
    best: &mut Option<(u64, Solution)>,
    candidate: Solution,
    budget: &mut Budget,
) -> Result<(), String> {
    let value = checked_makespan(p, &candidate)?;
    if best.as_ref().is_none_or(|(makespan, _)| value < *makespan) {
        budget.record(value as f64);
        *best = Some((value, candidate));
    }
    Ok(())
}

fn improve_fragments(
    p: &Problem,
    best: &mut Option<(u64, Solution)>,
    bound: u64,
    budget: &mut Budget,
) -> Result<(), String> {
    if p.preemption_allowed && !budget.construct_only() {
        while let Some((makespan, solution)) = best {
            if *makespan <= bound || !budget.tick() {
                break;
            }
            let Some(candidate) = repair(solution, *makespan) else {
                break;
            };
            keep(p, best, candidate, budget)?;
        }
    }
    Ok(())
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = None;
    if let Some(initial) = initial {
        keep(p, &mut best, initial.clone(), budget)?;
        if budget.construct_only() {
            return Ok(best.map(|(_, solution)| solution));
        }
    }
    if !budget.tick() {
        return Ok(best.map(|(_, solution)| solution));
    }
    let shop = Shop::new(p);
    let baseline = Plan {
        order: shop.priority_order(None),
        choices: vec![None; shop.tasks.len()],
    };
    let Some(first) = shop.decode(&baseline, false, budget) else {
        return Ok(best.map(|(_, solution)| solution));
    };
    keep(p, &mut best, shop.witness(&first), budget)?;
    if budget.construct_only() {
        return Ok(best.map(|(_, solution)| solution));
    }
    improve_fragments(p, &mut best, shop.bound, budget)?;
    let mut plan = baseline.clone();
    let mut value = first.makespan;
    let mut indices = positions(&plan);
    let mut critical = shop.critical(&first);
    let mut random = Random(budget.seed());
    for attempt in 0..20_000 {
        if best.as_ref().is_some_and(|&(value, _)| value == shop.bound) || !budget.tick() {
            break;
        }
        let restart = attempt % 96 == 0;
        let trial = if attempt == 0 {
            baseline.clone()
        } else if restart {
            Plan {
                order: shop.priority_order(Some(&mut random)),
                choices: baseline.choices.clone(),
            }
        } else {
            neighbor(&shop, &plan, &indices, &critical, &mut random)
        };
        let Some(schedule) = shop.decode(&trial, true, budget) else {
            break;
        };
        let incumbent = best.as_ref().unwrap().0;
        if schedule.makespan < incumbent {
            keep(p, &mut best, shop.witness(&schedule), budget)?;
            improve_fragments(p, &mut best, shop.bound, budget)?;
        } else if p.preemption_allowed
            && schedule.makespan == incumbent
            && attempt % 8 == 0
            && budget.tick()
        {
            if let Some(candidate) = repair(&shop.witness(&schedule), incumbent) {
                keep(p, &mut best, candidate, budget)?;
            }
        }
        let allow_uphill = schedule.makespan <= value + value / 20 + 1 && random.index(64) == 0;
        if restart || schedule.makespan <= value || allow_uphill {
            value = schedule.makespan;
            indices = positions(&trial);
            critical = shop.critical(&schedule);
            plan = trial;
        }
    }
    Ok(best.map(|(_, solution)| solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn operation(machines: &[(usize, u64)]) -> Operation {
        Operation {
            alternatives: machines
                .iter()
                .map(|&(machine, duration)| Alternative { machine, duration })
                .collect(),
        }
    }

    fn problem(preemption_allowed: bool) -> Problem {
        Problem {
            machine_count: 2,
            jobs: vec![
                vec![operation(&[(0, 4)])],
                vec![
                    operation(&[(1, 1)]),
                    operation(&[(0, 1), (1, 3)]),
                    operation(&[(1, 3)]),
                ],
            ],
            preemption_allowed,
        }
    }

    fn placement(machine: usize, fragments: &[(u64, u64)]) -> Placement {
        Placement {
            machine,
            fragments: fragments
                .iter()
                .map(|&(start, end)| Fragment { start, end })
                .collect(),
        }
    }

    fn preemptive_witness() -> Solution {
        Solution {
            jobs: vec![
                vec![placement(0, &[(0, 1), (2, 5)])],
                vec![
                    placement(1, &[(0, 1)]),
                    placement(0, &[(1, 2)]),
                    placement(1, &[(2, 5)]),
                ],
            ],
        }
    }

    // Exhaustively assign active slot sets, independently of the interval search.
    fn oracle(p: &Problem, horizon: u32) -> bool {
        fn visit(
            p: &Problem,
            job: usize,
            op: usize,
            ready: u32,
            horizon: u32,
            busy: &mut [u64],
        ) -> bool {
            if job == p.jobs.len() {
                return true;
            }
            if op == p.jobs[job].len() {
                return visit(p, job + 1, 0, 0, horizon, busy);
            }
            for a in &p.jobs[job][op].alternatives {
                for mask in 1..(1_u64 << horizon) {
                    let start = mask.trailing_zeros();
                    let end = u64::BITS - mask.leading_zeros();
                    if start < ready
                        || u64::from(mask.count_ones()) != a.duration
                        || mask & busy[a.machine] != 0
                    {
                        continue;
                    }
                    if !p.preemption_allowed && u64::from(end - start) != a.duration {
                        continue;
                    }
                    busy[a.machine] |= mask;
                    if visit(p, job, op + 1, end, horizon, busy) {
                        return true;
                    }
                    busy[a.machine] ^= mask;
                }
            }
            false
        }
        visit(p, 0, 0, 0, horizon, &mut vec![0; p.machine_count])
    }

    #[test]
    fn agrees_with_exact_slot_oracle() {
        for (preemption, expected) in [(true, 5), (false, 6)] {
            let p = problem(preemption);
            assert!(oracle(&p, expected));
            assert!(!oracle(&p, expected - 1));
            let s = solve(&p, None, &mut Budget::new(1., 500, 41))
                .unwrap()
                .unwrap();
            assert_eq!(check(&p, &s), Ok(f64::from(expected)));
            if preemption {
                assert_eq!(s.jobs[0][0].fragments.len(), 2);
            }
        }
    }

    #[test]
    fn validates_processing_precedence_and_machine_intervals() {
        let p = problem(true);
        let s = preemptive_witness();
        assert_eq!(check(&p, &s), Ok(5.));
        assert!(check(&problem(false), &s).is_err());
        let mut bad = s.clone();
        bad.jobs[0][0].fragments[1].end = 4;
        assert!(check(&p, &bad).unwrap_err().contains("processing volume"));
        let mut bad = s.clone();
        bad.jobs[1][1].fragments[0] = Fragment { start: 0, end: 1 };
        assert!(check(&p, &bad).unwrap_err().contains("precedence"));
        let mut bad = s.clone();
        bad.jobs[0][0].fragments[1] = Fragment { start: 1, end: 4 };
        assert!(check(&p, &bad).unwrap_err().contains("overlapping"));
        let mut bad = s.clone();
        bad.jobs[0][0].machine = 1;
        assert!(check(&p, &bad).unwrap_err().contains("ineligible"));
        let mut bad = s;
        bad.jobs[0][0].fragments[0].start = MAX_EXACT_TIME;
        assert!(check(&p, &bad).unwrap_err().contains("invalid fragment"));
    }

    #[test]
    fn rejects_invalid_problem_and_migrating_fragments() {
        let mut p = problem(true);
        p.jobs[0][0] = operation(&[(0, 4), (0, 3)]);
        assert!(validate(&p).unwrap_err().contains("duplicate"));
        p.jobs[0][0] = operation(&[(2, 4)]);
        assert!(validate(&p).is_err());
        p.jobs[0][0] = operation(&[(0, u64::MAX)]);
        assert!(validate(&p).is_err());
        assert!(serde_json::from_str::<Fragment>(r#"{"start":-1,"end":4}"#).is_err());
        assert!(serde_json::from_str::<Fragment>(r#"{"start":0,"end":4,"machine":1}"#).is_err());
    }

    #[test]
    fn construction_and_warm_start_respect_the_budget() {
        let p = problem(true);
        let mut budget = Budget::new(1., 1, 41).construction();
        let feasible = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &feasible).is_ok());
        assert_eq!(budget.moves(), 1);
        let s = preemptive_witness();
        let mut stopped = Budget::new(0., 0, 41);
        let kept = solve(&p, Some(&s), &mut stopped).unwrap().unwrap();
        assert_eq!(check(&p, &kept), Ok(5.));
        stopped = Budget::new(0., 0, 41);
        assert!(solve(&problem(false), Some(&s), &mut stopped).is_err());
        assert!(solve(&p, None, &mut stopped).unwrap().is_none());
    }
}
