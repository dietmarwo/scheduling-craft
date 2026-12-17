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
                    return Err(format!(
                        "unordered, overlapping, or disallowed split fragments for job {job}, operation {index}"
                    ));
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
            if step % 64 == 0 && budget.interrupted() {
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

const NONE: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
struct Relocation {
    task: usize,
    alternative: Alternative,
    after: usize,
}

#[derive(Clone)]
struct MachineOrder {
    assignments: Vec<Alternative>,
    previous: Vec<usize>,
    next: Vec<usize>,
    first: Vec<usize>,
    last: Vec<usize>,
    ends: Vec<u64>,
    makespan: u64,
}

impl MachineOrder {
    fn from_checked_witness(shop: &Shop<'_>, witness: &Solution, makespan: u64) -> Self {
        let slots = witness
            .jobs
            .iter()
            .flatten()
            .map(|placement| Slot {
                machine: placement.machine,
                fragment: Fragment {
                    start: placement.fragments.first().unwrap().start,
                    end: placement.fragments.last().unwrap().end,
                },
            })
            .collect();
        Self::from_schedule(shop, &Schedule { slots, makespan })
    }

    fn from_schedule(shop: &Shop<'_>, schedule: &Schedule) -> Self {
        let count = schedule.slots.len();
        let mut order = Self {
            assignments: vec![
                Alternative {
                    machine: 0,
                    duration: 0
                };
                count
            ],
            previous: vec![NONE; count],
            next: vec![NONE; count],
            first: vec![NONE; shop.problem.machine_count],
            last: vec![NONE; shop.problem.machine_count],
            ends: vec![0; count],
            makespan: schedule.makespan,
        };
        for task in order.by_completion(schedule.slots.iter().map(|slot| slot.fragment.end)) {
            let slot = schedule.slots[task];
            order.ends[task] = slot.fragment.end;
            order.insert(Relocation {
                task,
                alternative: Alternative {
                    machine: slot.machine,
                    duration: slot.fragment.end - slot.fragment.start,
                },
                after: order.last[slot.machine],
            });
        }
        order
    }

    fn by_completion(&self, ends: impl Iterator<Item = u64>) -> Vec<usize> {
        let mut tasks: Vec<_> = ends.enumerate().collect();
        tasks.sort_unstable_by_key(|&(task, end)| (end, task));
        tasks.into_iter().map(|(task, _)| task).collect()
    }

    fn full_decode(&self, shop: &Shop<'_>) -> Option<Schedule> {
        let mut pending = Vec::with_capacity(self.ends.len());
        let mut ready = Vec::new();
        for task in 0..self.ends.len() {
            pending.push(
                u8::from(shop.predecessor[task].is_some()) + u8::from(self.previous[task] != NONE),
            );
            if pending[task] == 0 {
                ready.push(task);
            }
        }
        let mut slots = vec![
            Slot {
                machine: 0,
                fragment: Fragment { start: 0, end: 0 },
            };
            self.ends.len()
        ];
        let mut makespan = 0;
        let mut count = 0;
        while let Some(task) = ready.pop() {
            let start = [shop.predecessor[task].unwrap_or(NONE), self.previous[task]]
                .into_iter()
                .filter(|&pred| pred != NONE)
                .map(|pred| slots[pred].fragment.end)
                .max()
                .unwrap_or(0);
            let a = self.assignments[task];
            let end = start + a.duration;
            slots[task] = Slot {
                machine: a.machine,
                fragment: Fragment { start, end },
            };
            makespan = makespan.max(end);
            count += 1;
            for successor in [shop.successor[task].unwrap_or(NONE), self.next[task]] {
                if successor != NONE {
                    pending[successor] -= 1;
                    if pending[successor] == 0 {
                        ready.push(successor);
                    }
                }
            }
        }
        (count == self.ends.len()).then_some(Schedule { slots, makespan })
    }

    fn insert(&mut self, change: Relocation) -> usize {
        let Relocation {
            task,
            alternative,
            after,
        } = change;
        let machine = alternative.machine;
        let next = if after == NONE {
            self.first[machine]
        } else {
            self.next[after]
        };
        if after == NONE {
            self.first[machine] = task;
        } else {
            self.next[after] = task;
        }
        if next == NONE {
            self.last[machine] = task;
        } else {
            self.previous[next] = task;
        }
        self.assignments[task] = alternative;
        self.previous[task] = after;
        self.next[task] = next;
        next
    }

    fn applies(&self, change: Relocation) -> bool {
        let task = change.task;
        let machine = change.alternative.machine;
        change.after != task
            && (change.after == NONE || self.assignments[change.after].machine == machine)
            && (self.assignments[task].machine != machine || self.previous[task] != change.after)
    }

    fn relocate(&mut self, change: Relocation) -> (Relocation, [usize; 3]) {
        debug_assert!(self.applies(change));
        let (undo, old_next) = self.remove(change.task);
        let inserted_before = self.insert(change);
        // The moved task and the successors on its old and new machines
        // are the only tasks whose incoming arcs or duration can change.
        (undo, [change.task, old_next, inserted_before])
    }

    fn remove(&mut self, task: usize) -> (Relocation, usize) {
        let previous = self.previous[task];
        let next = self.next[task];
        let alternative = self.assignments[task];
        let machine = alternative.machine;
        if previous == NONE {
            self.first[machine] = next;
        } else {
            self.next[previous] = next;
        }
        if next == NONE {
            self.last[machine] = previous;
        } else {
            self.previous[next] = previous;
        }
        (
            Relocation {
                task,
                alternative,
                after: previous,
            },
            next,
        )
    }
}

struct Affected {
    generation: u64,
    marked: Vec<u64>,
    pending: Vec<u8>,
    ends: Vec<u64>,
    tasks: Vec<usize>,
    ready: Vec<usize>,
}

impl Affected {
    fn new(count: usize) -> Self {
        Self {
            generation: 0,
            marked: vec![0; count],
            pending: vec![0; count],
            ends: vec![0; count],
            tasks: Vec::with_capacity(count),
            ready: Vec::with_capacity(count),
        }
    }

    fn contains(&self, task: usize) -> bool {
        task != NONE && self.marked[task] == self.generation
    }

    fn add(&mut self, task: usize) {
        if task != NONE && !self.contains(task) {
            self.marked[task] = self.generation;
            self.tasks.push(task);
        }
    }

    fn evaluate(
        &mut self,
        shop: &Shop<'_>,
        order: &MachineOrder,
        roots: impl IntoIterator<Item = usize>,
        latest_finishes: &[usize],
        budget: &Budget,
        ceiling: u64,
    ) -> Option<u64> {
        self.generation += 1;
        self.tasks.clear();
        self.ready.clear();
        for root in roots {
            self.add(root);
        }
        let mut index = 0;
        while index < self.tasks.len() {
            if index % 256 == 255 && budget.interrupted() {
                return None;
            }
            let task = self.tasks[index];
            self.add(order.next[task]);
            self.add(shop.successor[task].unwrap_or(NONE));
            index += 1;
        }
        // Outside this closure, all incoming arcs and completion times
        // remain valid. A cycle must include a changed arc inside it.
        for &task in &self.tasks {
            self.pending[task] = u8::from(self.contains(order.previous[task]))
                + u8::from(self.contains(shop.predecessor[task].unwrap_or(NONE)));
            if self.pending[task] == 0 {
                self.ready.push(task);
            }
        }
        let mut makespan = latest_finishes
            .iter()
            .find(|&&task| !self.contains(task))
            .map_or(0, |&task| order.ends[task]);
        // Every completion added to the running maximum can only raise it.
        if makespan > ceiling {
            return None;
        }
        let mut visited = 0;
        while let Some(task) = self.ready.pop() {
            let end_on = |pred| {
                if pred == NONE {
                    0
                } else if self.contains(pred) {
                    self.ends[pred]
                } else {
                    order.ends[pred]
                }
            };
            let start =
                end_on(shop.predecessor[task].unwrap_or(NONE)).max(end_on(order.previous[task]));
            self.ends[task] = start + order.assignments[task].duration;
            makespan = makespan.max(self.ends[task]);
            if makespan > ceiling {
                return None;
            }
            visited += 1;
            if visited % 256 == 0 && budget.interrupted() {
                return None;
            }
            for successor in [shop.successor[task].unwrap_or(NONE), order.next[task]] {
                if successor != NONE {
                    self.pending[successor] -= 1;
                    if self.pending[successor] == 0 {
                        self.ready.push(successor);
                    }
                }
            }
        }
        (visited == self.tasks.len()).then_some(makespan)
    }
}

struct Neighborhood {
    finishes: Vec<usize>,
    machines: Vec<Vec<usize>>,
    index: Vec<usize>,
    latest: Vec<u64>,
    critical: Vec<usize>,
    near: Vec<usize>,
    blocks: Vec<(usize, usize)>,
}

impl Neighborhood {
    fn new(shop: &Shop<'_>, order: &MachineOrder) -> Self {
        let mut neighborhood = Self {
            finishes: order.by_completion(order.ends.iter().copied()),
            machines: vec![Vec::new(); order.first.len()],
            index: vec![0; order.ends.len()],
            latest: vec![order.makespan; order.ends.len()],
            critical: Vec::new(),
            near: Vec::new(),
            blocks: Vec::new(),
        };
        neighborhood.fill(shop, order);
        neighborhood
    }

    fn refill(&mut self, shop: &Shop<'_>, order: &MachineOrder) {
        self.finishes.clear();
        self.finishes.extend(0..order.ends.len());
        self.finishes
            .sort_unstable_by_key(|&task| (order.ends[task], task));
        for row in &mut self.machines {
            row.clear();
        }
        self.latest.fill(order.makespan);
        self.critical.clear();
        self.near.clear();
        self.blocks.clear();
        self.fill(shop, order);
    }

    fn fill(&mut self, shop: &Shop<'_>, order: &MachineOrder) {
        let Self {
            finishes,
            machines,
            index,
            latest,
            critical,
            near,
            blocks,
        } = self;
        for &task in finishes.iter() {
            let row = &mut machines[order.assignments[task].machine];
            index[task] = row.len();
            row.push(task);
        }
        finishes.reverse();
        for &task in finishes.iter() {
            // Positive durations make reverse completion order a reverse
            // topological order, including when unrelated tasks finish together.
            let end = latest[task];
            let start = end - order.assignments[task].duration;
            latest[task] = start;
            let slack = end - order.ends[task];
            if slack == 0 {
                critical.push(task);
            } else if slack <= (order.makespan / 20).max(1) {
                near.push(task);
            }
            for pred in [shop.predecessor[task].unwrap_or(NONE), order.previous[task]] {
                if pred != NONE {
                    latest[pred] = latest[pred].min(start);
                }
            }
        }
        for row in machines.iter() {
            let mut start = 0;
            for edge in 0..row.len().saturating_sub(1) {
                let from = row[edge];
                let to = row[edge + 1];
                if order.ends[from] != latest[to]
                    || latest[from] + order.assignments[from].duration != order.ends[from]
                    || latest[to] + order.assignments[to].duration != order.ends[to]
                {
                    if start < edge {
                        blocks.push((row[start], from));
                    }
                    start = edge + 1;
                }
            }
            if start + 1 < row.len() {
                blocks.push((row[start], *row.last().unwrap()));
            }
        }
        finishes.retain(|&task| shop.successor[task].is_none());
    }

    fn change(
        &self,
        shop: &Shop<'_>,
        order: &MachineOrder,
        random: &mut Random,
        focus: Option<usize>,
    ) -> Relocation {
        if focus.is_none() && !self.blocks.is_empty() && random.index(3) == 0 {
            let (first, last) = self.blocks[random.index(self.blocks.len())];
            let machine = order.assignments[first].machine;
            let row = &self.machines[machine];
            let from = self.index[first];
            let to = self.index[last];
            let (task, after) = if random.index(2) == 0 {
                (first, row[from + 1 + random.index(to - from)])
            } else {
                let before = row[from + random.index(to - from)];
                (last, order.previous[before])
            };
            return Relocation {
                task,
                alternative: order.assignments[task],
                after,
            };
        }
        let task = focus.unwrap_or_else(|| match random.index(8) {
            0 => random.index(order.ends.len()),
            1 | 2 if !self.near.is_empty() => self.near[random.index(self.near.len())],
            _ => self.critical[random.index(self.critical.len())],
        });
        let choices = &shop.tasks[task].alternatives;
        let alternative = if random.index(4) == 0 {
            order.assignments[task]
        } else {
            choices[random.index(choices.len())]
        };
        let row = &self.machines[alternative.machine];
        let release = shop.predecessor[task].map_or(0, |pred| order.ends[pred]);
        let earliest_gap = row.partition_point(|&other| order.ends[other] <= release);
        let latest_end = self.latest[task] + order.assignments[task].duration;
        let latest_gap = row.partition_point(|&other| {
            order.ends[other] - order.assignments[other].duration < latest_end
        });
        let position = match random.index(5) {
            0 => earliest_gap,
            1 => latest_gap,
            2 => random.index(row.len() + 1),
            _ => {
                let first = earliest_gap.saturating_sub(2).min(latest_gap);
                let last = (latest_gap + 2).min(row.len()).max(first);
                first + random.index(last - first + 1)
            }
        };
        let mut after = position.checked_sub(1).map_or(NONE, |pos| row[pos]);
        // Insertion anchors are interpreted after removing the task from its old position.
        if after == task
            || (after == order.previous[task]
                && alternative.machine == order.assignments[task].machine)
        {
            let task_index = self.index[task];
            after = row
                .get(task_index + 1)
                .copied()
                .unwrap_or_else(|| task_index.checked_sub(2).map_or(NONE, |index| row[index]));
        }
        Relocation {
            task,
            alternative,
            after,
        }
    }
}

#[derive(Clone, Copy)]
struct Trial {
    first: Relocation,
    second: Option<Relocation>,
}

impl Trial {
    #[allow(clippy::too_many_arguments)]
    fn evaluate(
        self,
        shop: &Shop<'_>,
        order: &mut MachineOrder,
        neighborhood: &Neighborhood,
        affected: &mut Affected,
        budget: &Budget,
        ceiling: u64,
        accept: impl FnOnce(u64) -> bool,
    ) -> Option<u64> {
        if !order.applies(self.first) {
            return None;
        }
        let (undo_first, roots_first) = order.relocate(self.first);
        let (undo_second, roots_second) = if let Some(second) = self.second {
            if !order.applies(second) {
                order.relocate(undo_first);
                return None;
            }
            let (undo, roots) = order.relocate(second);
            (Some(undo), roots)
        } else {
            (None, [NONE; 3])
        };
        let makespan = affected.evaluate(
            shop,
            order,
            roots_first.into_iter().chain(roots_second),
            &neighborhood.finishes,
            budget,
            ceiling,
        );
        if let Some(value) = makespan.filter(|&value| accept(value)) {
            for &task in &affected.tasks {
                order.ends[task] = affected.ends[task];
            }
            order.makespan = value;
        } else {
            if let Some(undo) = undo_second {
                order.relocate(undo);
            }
            order.relocate(undo_first);
        }
        makespan
    }
}

fn nonpreemptive_search(
    shop: &Shop<'_>,
    baseline: &Plan,
    first: Schedule,
    best: &mut Option<(u64, Solution)>,
    budget: &mut Budget,
) -> Result<(), String> {
    let count = shop.tasks.len();
    let mut usable = vec![false; shop.problem.machine_count];
    let mut minimum_work = 0;
    for task in &shop.tasks {
        let mut shortest = u64::MAX;
        for alternative in &task.alternatives {
            usable[alternative.machine] = true;
            shortest = shortest.min(alternative.duration);
        }
        minimum_work += shortest;
    }
    let bound = shop
        .bound
        .max(minimum_work.div_ceil(usable.into_iter().filter(|&active| active).count() as u64));
    if best.as_ref().unwrap().0 <= bound || budget.stopped() {
        return Ok(());
    }
    let mut random = Random(budget.seed());
    let mut first = MachineOrder::from_schedule(shop, &first);
    if best.as_ref().unwrap().0 < first.makespan && budget.tick() {
        let (makespan, witness) = best.as_ref().unwrap();
        first = MachineOrder::from_checked_witness(shop, witness, *makespan);
        let compact = first
            .full_decode(shop)
            .ok_or("initial machine orders contain a cycle")?;
        first = MachineOrder::from_schedule(shop, &compact);
        keep(shop.problem, best, shop.witness(&compact), budget)?;
    }
    let mut elite = first.clone();
    let mut affected = Affected::new(count);
    let epoch = (count as u64 * 16).clamp(512, 3_000);
    let mut restart = 0;
    while best.as_ref().unwrap().0 > bound && !budget.stopped() {
        let start_move = budget.moves();
        let mut order = if restart % 3 == 2 {
            // Clone the best order, then use the same cycle-checked moves to perturb it.
            elite.clone()
        } else {
            if !budget.tick() {
                break;
            }
            let random_order = restart > 0;
            budget.decision(1, restart, u64::from(random_order));
            let trial = if random_order {
                Plan {
                    order: shop.priority_order(Some(&mut random)),
                    choices: baseline.choices.clone(),
                }
            } else {
                baseline.clone()
            };
            let Some(schedule) = shop.decode(&trial, true, budget) else {
                break;
            };
            if schedule.makespan < best.as_ref().unwrap().0 {
                keep(shop.problem, best, shop.witness(&schedule), budget)?;
            }
            let order = MachineOrder::from_schedule(shop, &schedule);
            if order.makespan < elite.makespan {
                elite = order.clone();
            }
            if !random_order && first.makespan < order.makespan {
                first.clone()
            } else {
                order
            }
        };
        let mut neighborhood = Neighborhood::new(shop, &order);
        let mut tabu = vec![0; count];
        let mut step = 1;
        let mut stagnation = 0;
        while best.as_ref().unwrap().0 > bound && budget.moves() - start_move < epoch {
            let incumbent = best.as_ref().unwrap().0;
            let mut accepted = None;
            let mut fallback = None;
            let samples = if count < 60 { 12 } else { 20 };
            for sample in 0..samples {
                if !budget.tick() {
                    break;
                }
                let repair =
                    stagnation >= 2 && sample >= samples / 2 && !neighborhood.blocks.is_empty();
                let (first, second) = if repair {
                    let (head, tail) = neighborhood.blocks[random.index(neighborhood.blocks.len())];
                    let row = &neighborhood.machines[order.assignments[head].machine];
                    let lo = neighborhood.index[head];
                    let hi = neighborhood.index[tail];
                    let position = lo + random.index(hi - lo);
                    let first = neighborhood.change(shop, &order, &mut random, Some(row[position]));
                    let second =
                        neighborhood.change(shop, &order, &mut random, Some(row[position + 1]));
                    (first, Some(second))
                } else {
                    (neighborhood.change(shop, &order, &mut random, None), None)
                };
                let trial = Trial { first, second };
                budget.decision(
                    if repair { 3 } else { 2 },
                    first.task as u64,
                    first.after as u64,
                );
                let previous = order.makespan;
                let available = tabu[first.task] <= step
                    && second.is_none_or(|change| tabu[change.task] <= step);
                let prefer = |value| value < incumbent || (available && value < previous);
                let uphill = previous + (previous / 20).max(1);
                // The ceiling includes a tabu aspiration, a strict walk improvement,
                // and any fallback that can replace the currently selected one.
                let ceiling = if available {
                    let fallback_limit =
                        fallback.map_or(uphill, |(best, _): (u64, Trial)| best - 1);
                    (incumbent - 1).max(previous - 1).max(fallback_limit)
                } else {
                    incumbent - 1
                };
                if let Some(value) = trial.evaluate(
                    shop,
                    &mut order,
                    &neighborhood,
                    &mut affected,
                    budget,
                    ceiling,
                    prefer,
                ) {
                    if prefer(value) {
                        stagnation = 0;
                        accepted = Some(trial);
                        break;
                    }
                    if available && value <= uphill && fallback.is_none_or(|(best, _)| value < best)
                    {
                        fallback = Some((value, trial));
                    }
                }
            }
            if accepted.is_none() {
                stagnation += 1;
                if let Some((value, trial)) = fallback {
                    if budget.tick() {
                        budget.decision(4, trial.first.task as u64, value);
                        if trial
                            .evaluate(
                                shop,
                                &mut order,
                                &neighborhood,
                                &mut affected,
                                budget,
                                u64::MAX,
                                |_| true,
                            )
                            .is_some()
                        {
                            accepted = Some(trial);
                        }
                    }
                }
            }
            if let Some(trial) = accepted {
                tabu[trial.first.task] = step + 3 + random.index(6);
                if let Some(second) = trial.second {
                    tabu[second.task] = tabu[trial.first.task];
                }
                step += 1;
                if order.makespan < incumbent {
                    let decoded = order
                        .full_decode(shop)
                        .ok_or("flexible repair created a cycle")?;
                    if decoded.makespan != order.makespan
                        || decoded
                            .slots
                            .iter()
                            .zip(&order.ends)
                            .any(|(slot, &end)| slot.fragment.end != end)
                    {
                        return Err("incremental flexible repair disagrees with full decode".into());
                    }
                    keep(shop.problem, best, shop.witness(&decoded), budget)?;
                    elite = order.clone();
                }
                neighborhood.refill(shop, &order);
            } else if budget.stopped() || stagnation >= 4 {
                break;
            } else {
                // Expire operation tabu after an unsuccessful sampled neighborhood.
                step += 2;
            }
        }
        restart += 1;
    }
    Ok(())
}

fn regional_insertions(
    shop: &Shop<'_>,
    order: &MachineOrder,
    task: usize,
    mut target: u64,
    budget: &Budget,
) -> Vec<Relocation> {
    if target == 0 {
        return Vec::new();
    }
    target -= 1;
    let mut head = 0;
    let mut predecessor = shop.predecessor[task];
    while let Some(task) = predecessor {
        head += shop.tasks[task]
            .alternatives
            .iter()
            .map(|a| a.duration)
            .min()
            .unwrap();
        predecessor = shop.predecessor[task];
    }
    let mut insertions = Vec::new();
    for &alternative in &shop.tasks[task].alternatives {
        if budget.interrupted() {
            break;
        }
        let mut prefix = 0;
        let mut row = Vec::new();
        let mut node = order.first[alternative.machine];
        while node != NONE {
            prefix += order.assignments[node].duration;
            row.push((node, prefix));
            node = order.next[node];
        }
        let total = prefix;
        for (after, prefix) in std::iter::once((NONE, 0)).chain(row) {
            if head.max(prefix) + alternative.duration + shop.tail[task].max(total - prefix)
                <= target
            {
                insertions.push(Relocation {
                    task,
                    alternative,
                    after,
                });
            }
        }
    }
    insertions
}

/// Benchmark diagnostic for a shared native and CP-SAT two-operation release.
#[doc(hidden)]
pub fn repair_two_operations(
    problem: &Problem,
    initial: &Solution,
    released: [[usize; 2]; 2],
    budget: &mut Budget,
) -> Result<Solution, String> {
    validate(problem)?;
    if problem.preemption_allowed || released[0] == released[1] {
        return Err("repair requires a nonpreemptive problem and two distinct operations".into());
    }
    let mut best = None;
    keep(problem, &mut best, initial.clone(), budget)?;
    let shop = Shop::new(problem);
    let task_id = |[job, index]: [usize; 2]| {
        shop.ranges
            .get(job)
            .and_then(|range| range.clone().nth(index))
            .ok_or("released operation is outside the problem")
    };
    let first = task_id(released[0])?;
    let second = task_id(released[1])?;
    if !budget.tick() {
        return Ok(best.unwrap().1);
    }
    let mut order = MachineOrder::from_checked_witness(&shop, initial, best.as_ref().unwrap().0);
    let compact = order
        .full_decode(&shop)
        .ok_or("initial machine orders contain a cycle")?;
    keep(problem, &mut best, shop.witness(&compact), budget)?;
    order = MachineOrder::from_schedule(&shop, &compact);
    let latest_finishes = Neighborhood::new(&shop, &order).finishes;
    let mut affected = Affected::new(order.ends.len());
    let (_, old_first_next) = order.remove(first);
    let (_, old_second_next) = order.remove(second);
    'first: for first_move in
        regional_insertions(&shop, &order, first, best.as_ref().unwrap().0, budget)
    {
        if budget.stopped() {
            break;
        }
        let new_first_next = order.insert(first_move);
        for second_move in
            regional_insertions(&shop, &order, second, best.as_ref().unwrap().0, budget)
        {
            if !budget.tick() {
                break 'first;
            }
            let new_second_next = order.insert(second_move);
            let value = affected.evaluate(
                &shop,
                &order,
                [
                    first,
                    second,
                    old_first_next,
                    old_second_next,
                    new_first_next,
                    new_second_next,
                ],
                &latest_finishes,
                budget,
                u64::MAX,
            );
            if let Some(makespan) = value.filter(|&value| value < best.as_ref().unwrap().0) {
                let schedule = order
                    .full_decode(&shop)
                    .ok_or("regional repair created a cycle")?;
                if schedule.makespan != makespan {
                    return Err("regional repair disagrees with full decode".into());
                }
                keep(problem, &mut best, shop.witness(&schedule), budget)?;
            }
            order.remove(second);
        }
        order.remove(first);
    }
    Ok(best.unwrap().1)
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
    if !p.preemption_allowed {
        if !budget.stopped() && best.as_ref().unwrap().0 > shop.bound {
            nonpreemptive_search(&shop, &baseline, first, &mut best, budget)?;
        }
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

    #[test]
    fn nonpreemptive_replay_uses_the_work_budget_and_keeps_a_valid_witness() {
        let p = problem(false);
        let run = || {
            let mut budget = Budget::new(30., 20_017, 41);
            let solution = solve(&p, None, &mut budget).unwrap().unwrap();
            assert_eq!(check(&p, &solution), Ok(6.));
            assert_eq!(budget.moves(), 20_017);
            assert_eq!(budget.stop_reason(), "work_limit");
            (
                serde_json::to_string(&solution).unwrap(),
                budget.trace_hash(),
            )
        };
        assert_eq!(run(), run());
        let cancellation = crate::Cancellation::default();
        cancellation.cancel();
        let mut budget = Budget::new(30., 100, 41).with_cancellation(cancellation);
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
        assert_eq!(budget.moves(), 0);
        assert_eq!(budget.stop_reason(), "cancelled");
    }

    #[test]
    fn paired_region_reaches_the_slot_oracle_and_respects_frozen_assignments() {
        let p = problem(false);
        let initial = Solution {
            jobs: vec![
                vec![placement(0, &[(0, 4)])],
                vec![
                    placement(1, &[(0, 1)]),
                    placement(1, &[(1, 4)]),
                    placement(1, &[(4, 7)]),
                ],
            ],
        };
        let mut budget = Budget::new(1., 100, 41);
        let solution = repair_two_operations(&p, &initial, [[0, 0], [1, 1]], &mut budget).unwrap();
        assert!(oracle(&p, 6));
        assert!(!oracle(&p, 5));
        assert_eq!(check(&p, &solution), Ok(6.));
        assert_eq!(solution.jobs[1][0].machine, 1);
        assert_eq!(solution.jobs[1][2].machine, 1);
        let mut stopped = Budget::new(0., 0, 41);
        let kept = repair_two_operations(&p, &initial, [[0, 0], [1, 1]], &mut stopped).unwrap();
        assert_eq!(check(&p, &kept), Ok(7.));
        assert!(repair_two_operations(&p, &initial, [[0, 0], [0, 0]], &mut budget).is_err());
        assert!(repair_two_operations(&p, &initial, [[0, 0], [1, 3]], &mut budget).is_err());
    }

    #[test]
    fn incremental_machine_moves_match_full_decode() {
        let p = Problem {
            machine_count: 3,
            jobs: vec![
                vec![
                    operation(&[(0, 2), (1, 2)]),
                    operation(&[(0, 3)]),
                    operation(&[(2, 1), (0, 1)]),
                ],
                vec![
                    operation(&[(1, 1), (0, 1)]),
                    operation(&[(1, 2), (2, 2)]),
                    operation(&[(0, 1), (2, 2)]),
                ],
                vec![operation(&[(0, 2), (2, 1)]), operation(&[(0, 1), (1, 2)])],
            ],
            preemption_allowed: false,
        };
        let shop = Shop::new(&p);
        let budget = Budget::new(30., 1, 41);
        let plan = Plan {
            order: shop.priority_order(None),
            choices: vec![None; shop.tasks.len()],
        };
        let schedule = shop.decode(&plan, true, &budget).unwrap();
        let mut order = MachineOrder::from_schedule(&shop, &schedule);
        let mut affected = Affected::new(order.ends.len());
        let mut random = Random(173);
        let mut cyclic = 0;
        let mut feasible = 0;
        let mut reused = Neighborhood::new(&shop, &order);
        for sample in 0..1_500 {
            let neighborhood = Neighborhood::new(&shop, &order);
            reused.refill(&shop, &order);
            assert_eq!(reused.finishes, neighborhood.finishes);
            assert_eq!(reused.machines, neighborhood.machines);
            assert_eq!(reused.index, neighborhood.index);
            assert_eq!(reused.latest, neighborhood.latest);
            assert_eq!(reused.critical, neighborhood.critical);
            assert_eq!(reused.near, neighborhood.near);
            assert_eq!(reused.blocks, neighborhood.blocks);
            let first = neighborhood.change(&shop, &order, &mut random, None);
            if !order.applies(first) {
                continue;
            }
            let second = (sample % 2 == 0)
                .then(|| neighborhood.change(&shop, &order, &mut random, None))
                .filter(|second| second.task != first.task);
            let mut changed = order.clone();
            changed.relocate(first);
            if let Some(second) = second {
                if !changed.applies(second) {
                    continue;
                }
                changed.relocate(second);
            }
            let independent = changed.full_decode(&shop);
            let trial = Trial { first, second };
            let mut rejected = order.clone();
            let ceiling = independent.as_ref().map_or(order.makespan, |answer| {
                answer.makespan - u64::from(sample % 2 == 0)
            });
            let bounded = trial.evaluate(
                &shop,
                &mut rejected,
                &reused,
                &mut affected,
                &budget,
                ceiling,
                |_| false,
            );
            assert_eq!(
                bounded,
                independent
                    .as_ref()
                    .map(|answer| answer.makespan)
                    .filter(|&value| value <= ceiling)
            );
            assert_eq!(rejected.ends, order.ends);
            assert_eq!(rejected.previous, order.previous);
            assert_eq!(rejected.next, order.next);
            assert_eq!(rejected.makespan, order.makespan);
            let accept = sample % 3 != 0;
            let result = trial.evaluate(
                &shop,
                &mut order,
                &neighborhood,
                &mut affected,
                &budget,
                u64::MAX,
                |_| accept,
            );
            assert_eq!(
                result,
                independent.as_ref().map(|schedule| schedule.makespan)
            );
            if let Some(schedule) = independent {
                feasible += 1;
                assert_eq!(
                    checked_makespan(&p, &shop.witness(&schedule)),
                    Ok(schedule.makespan)
                );
                if accept {
                    for (task, slot) in schedule.slots.iter().enumerate() {
                        assert_eq!(order.ends[task], slot.fragment.end);
                        assert_eq!(order.assignments[task].machine, slot.machine);
                    }
                }
            } else {
                cyclic += 1;
            }
            let decoded = order.full_decode(&shop).unwrap();
            assert_eq!(decoded.makespan, order.makespan);
            for (slot, &end) in decoded.slots.iter().zip(&order.ends) {
                assert_eq!(slot.fragment.end, end);
            }
        }
        assert!(cyclic >= 100 && feasible >= 100);
    }
}
