use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub projects: Vec<Project>,
    pub jobs: Vec<Job>,
    pub renewable_capacities: Vec<u32>,
    pub nonrenewable_capacities: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub release: u32,
    pub source: usize,
    pub sink: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub project: usize,
    pub successors: Vec<usize>,
    pub modes: Vec<Mode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub duration: u32,
    pub renewable: Vec<u32>,
    pub nonrenewable: Vec<u32>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    pub mode: usize,
    pub start: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub assignments: Vec<Assignment>,
    pub makespan: u64,
}

type Score = (u128, u64);

struct Prepared<'a> {
    problem: &'a Problem,
    order: Vec<usize>,
    pred: Vec<Vec<usize>>,
    baseline: Vec<u64>,
    shortest: Vec<u64>,
    earliest: Vec<u64>,
    tail: Vec<u64>,
    modes: Vec<Vec<usize>>,
    resource_costs: Vec<Vec<f64>>,
    horizon: u64,
}

fn prepare(p: &Problem) -> Result<Prepared<'_>, String> {
    let n = p.jobs.len();
    if n == 0 || n > 100_000 || p.projects.is_empty() || p.projects.len() > n / 2 {
        return Err("expected at least one project with two distinct endpoints".into());
    }
    let resources = p.renewable_capacities.len() + p.nonrenewable_capacities.len();
    if resources > 128 {
        return Err("at most 128 resource types are supported".into());
    }

    for (i, project) in p.projects.iter().enumerate() {
        if project.source == project.sink {
            return Err(format!("project {i} must have distinct endpoints"));
        }
        for j in [project.source, project.sink] {
            if p.jobs.get(j).map(|job| job.project) != Some(i) {
                return Err(format!("project {i} has an invalid endpoint"));
            }
        }
    }

    let mut pred = vec![Vec::new(); n];
    let mut num_entries = 0usize;
    let mut num_arcs = 0usize;
    let mut duration_bound = 0u64;
    let mut modes = Vec::with_capacity(n);
    let mut shortest = Vec::with_capacity(n);
    let mut resource_costs = Vec::with_capacity(n);
    for (i, job) in p.jobs.iter().enumerate() {
        let project = p
            .projects
            .get(job.project)
            .ok_or_else(|| format!("job {i} references an unknown project"))?;
        if job.modes.is_empty() {
            return Err(format!("job {i} has no modes"));
        }
        num_entries = num_entries.saturating_add(job.modes.len().saturating_mul(1 + resources));
        num_arcs = num_arcs.saturating_add(job.successors.len());
        if num_entries > 4_000_000 || num_arcs > 2_000_000 {
            return Err("too many mode entries or precedence arcs".into());
        }

        let mut seen = HashSet::new();
        for &j in &job.successors {
            if j == i || p.jobs.get(j).map(|other| other.project) != Some(job.project) {
                return Err(format!("job {i} has an invalid successor"));
            }
            if !seen.insert(j) {
                return Err(format!("job {i} lists successor {j} twice"));
            }
            pred[j].push(i);
        }
        if job.successors.is_empty() != (i == project.sink) {
            return Err(format!(
                "only the sink of each project may have no successors (job {i})"
            ));
        }
        let marker = i == project.source || i == project.sink;
        let mut available = Vec::new();
        let mut costs = Vec::with_capacity(job.modes.len());
        for (m, mode) in job.modes.iter().enumerate() {
            if mode.renewable.len() != p.renewable_capacities.len()
                || mode.nonrenewable.len() != p.nonrenewable_capacities.len()
            {
                return Err(format!(
                    "job {i}, mode {m} has the wrong resource vector length"
                ));
            }
            if marker
                && (mode.duration != 0
                    || mode
                        .renewable
                        .iter()
                        .chain(&mode.nonrenewable)
                        .any(|&r| r != 0))
            {
                return Err(format!(
                    "job {i} is an endpoint and must use zero-duration, zero-demand modes"
                ));
            }
            if (mode.duration == 0 || fits(&mode.renewable, &p.renewable_capacities))
                && fits(&mode.nonrenewable, &p.nonrenewable_capacities)
            {
                available.push(m);
            }
            let cost = mode
                .renewable
                .iter()
                .zip(&p.renewable_capacities)
                .map(|(&usage, &cap)| f64::from(usage) / f64::from(cap.max(1)))
                .sum::<f64>()
                * f64::from(mode.duration);
            costs.push(cost);
        }
        // Quadratic scans pay off for the usual small mode sets.
        if available.len() <= 32 {
            available = available
                .iter()
                .copied()
                .filter(|&m| {
                    !available.iter().copied().any(|k| {
                        if k == m {
                            return false;
                        }
                        let a = &job.modes[k];
                        let b = &job.modes[m];
                        let renewable_fits = a.duration == 0 || fits(&a.renewable, &b.renewable);
                        let strictly_better = a.duration < b.duration
                            || a.nonrenewable != b.nonrenewable
                            || (a.duration > 0 && a.renewable != b.renewable);
                        a.duration <= b.duration
                            && renewable_fits
                            && fits(&a.nonrenewable, &b.nonrenewable)
                            && (strictly_better || k < m)
                    })
                })
                .collect();
        }
        shortest.push(u64::from(
            job.modes.iter().map(|m| m.duration).min().unwrap(),
        ));
        duration_bound += u64::from(job.modes.iter().map(|m| m.duration).max().unwrap());
        modes.push(available);
        resource_costs.push(costs);
    }

    let mut earliest: Vec<_> = p
        .jobs
        .iter()
        .map(|job| u64::from(p.projects[job.project].release))
        .collect();
    let mut queue = VecDeque::new();
    let mut indegree: Vec<_> = pred.iter().map(Vec::len).collect();
    for (i, &degree) in indegree.iter().enumerate() {
        if (degree == 0) != (i == p.projects[p.jobs[i].project].source) {
            return Err(format!(
                "only the source of each project may have no predecessors (job {i})"
            ));
        }
        if degree == 0 {
            queue.push_back(i);
        }
    }
    let mut order = Vec::with_capacity(n);
    while let Some(i) = queue.pop_front() {
        order.push(i);
        for &j in &p.jobs[i].successors {
            earliest[j] = earliest[j].max(earliest[i] + shortest[i]);
            indegree[j] -= 1;
            if indegree[j] == 0 {
                queue.push_back(j);
            }
        }
    }
    if order.len() != n {
        return Err("job precedence graph contains a cycle".into());
    }

    let baseline = p
        .projects
        .iter()
        .map(|project| earliest[project.sink])
        .collect();
    let mut tail = vec![0; n];
    for &i in order.iter().rev() {
        tail[i] = shortest[i]
            + p.jobs[i]
                .successors
                .iter()
                .map(|&j| tail[j])
                .max()
                .unwrap_or(0);
    }

    let horizon = duration_bound
        + p.projects
            .iter()
            .map(|project| u64::from(project.release))
            .max()
            .unwrap();
    Ok(Prepared {
        problem: p,
        order,
        pred,
        baseline,
        shortest,
        earliest,
        tail,
        modes,
        resource_costs,
        horizon,
    })
}

fn fits(demand: &[u32], capacities: &[u32]) -> bool {
    demand.iter().zip(capacities).all(|(&qty, &cap)| qty <= cap)
}

pub fn validate(p: &Problem) -> Result<(), String> {
    prepare(p).map(|_| ())
}

fn score(data: &Prepared<'_>, solution: &Solution) -> Score {
    let delay = data
        .problem
        .projects
        .iter()
        .zip(&data.baseline)
        .map(|(project, &baseline)| u128::from(solution.assignments[project.sink].start - baseline))
        .sum();
    (delay, solution.makespan)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let data = prepare(p)?;
    check_prepared(&data, s).map(|(delay, _)| delay as f64)
}

fn check_prepared(data: &Prepared<'_>, s: &Solution) -> Result<Score, String> {
    let p = data.problem;
    if s.assignments.len() != p.jobs.len() {
        return Err("expected one assignment for every job".into());
    }

    let mut finish = Vec::with_capacity(p.jobs.len());
    let mut consumption = vec![0u64; p.nonrenewable_capacities.len()];
    let mut events = vec![Vec::new(); p.renewable_capacities.len()];
    for (i, (job, assignment)) in p.jobs.iter().zip(&s.assignments).enumerate() {
        let mode = job
            .modes
            .get(assignment.mode)
            .ok_or_else(|| format!("job {i} has an invalid mode"))?;
        if assignment.start < u64::from(p.projects[job.project].release) {
            return Err(format!("job {i} starts before its project release"));
        }
        let end = assignment
            .start
            .checked_add(u64::from(mode.duration))
            .ok_or_else(|| format!("job {i} finish time overflows"))?;
        finish.push(end);
        for (r, &qty) in mode.nonrenewable.iter().enumerate() {
            consumption[r] += u64::from(qty);
            if consumption[r] > u64::from(p.nonrenewable_capacities[r]) {
                return Err(format!("nonrenewable resource {r} exceeds capacity"));
            }
        }
        if assignment.start == end {
            continue;
        }
        for (r, &qty) in mode
            .renewable
            .iter()
            .enumerate()
            .filter(|(_, qty)| **qty != 0)
        {
            events[r].push((assignment.start, i64::from(qty)));
            events[r].push((end, -i64::from(qty)));
        }
    }
    for (j, predecessors) in data.pred.iter().enumerate() {
        for &i in predecessors {
            if finish[i] > s.assignments[j].start {
                return Err(format!("job {j} starts before predecessor {i} finishes"));
            }
        }
    }
    for (r, events) in events.iter_mut().enumerate() {
        // At a shared boundary, process departures before arrivals.
        events.sort_unstable();
        let mut used = 0i64;
        for &(_, delta) in events.iter() {
            used += delta;
            if used > i64::from(p.renewable_capacities[r]) {
                return Err(format!("renewable resource {r} exceeds capacity"));
            }
        }
    }
    let makespan = p
        .projects
        .iter()
        .map(|project| s.assignments[project.sink].start)
        .max()
        .unwrap();
    if s.makespan != makespan {
        return Err("makespan must equal the latest project sink start".into());
    }
    Ok(score(data, s))
}

const EVENTS_PER_BLOCK: usize = 64;

#[derive(Default)]
struct EventBlock {
    before: i64,
    events: Vec<(u64, i64)>,
}

#[derive(Default)]
struct EventIndex {
    blocks: Vec<EventBlock>,
}

impl EventIndex {
    fn after(&self, start: u64) -> (i64, impl Iterator<Item = &(u64, i64)>) {
        let block = self
            .blocks
            .partition_point(|b| b.events[0].0 <= start)
            .saturating_sub(1);
        let active = self.blocks.get(block);
        let offset = active.map_or(0, |b| b.events.partition_point(|&(time, _)| time <= start));
        let load = active.map_or(0, |b| {
            b.before + b.events[..offset].iter().map(|&(_, d)| d).sum::<i64>()
        });
        let events = active
            .into_iter()
            .flat_map(move |b| &b.events[offset..])
            .chain(self.blocks.iter().skip(block + 1).flat_map(|b| &b.events));
        (load, events)
    }

    fn add(&mut self, time: u64, change: i64) {
        if self.blocks.is_empty() {
            self.blocks.push(EventBlock {
                before: 0,
                events: vec![(time, change)],
            });
            return;
        }
        let index = self
            .blocks
            .partition_point(|b| b.events[0].0 <= time)
            .saturating_sub(1);
        let block = &mut self.blocks[index];
        match block.events.binary_search_by_key(&time, |&(t, _)| t) {
            Ok(i) => {
                block.events[i].1 += change;
                if block.events[i].1 == 0 {
                    block.events.remove(i);
                }
            }
            Err(i) => block.events.insert(i, (time, change)),
        }
        for next in &mut self.blocks[index + 1..] {
            next.before += change;
        }
        let block = &mut self.blocks[index];
        if block.events.is_empty() {
            self.blocks.remove(index);
        } else if block.events.len() > EVENTS_PER_BLOCK {
            let tail = block.events.split_off(EVENTS_PER_BLOCK / 2);
            let before = block.before + block.events.iter().map(|&(_, d)| d).sum::<i64>();
            self.blocks.insert(
                index + 1,
                EventBlock {
                    before,
                    events: tail,
                },
            );
        }
    }
}

fn conflict_end(
    start: u64,
    finish: u64,
    limit: i64,
    mut used: i64,
    events: impl Iterator<Item = (u64, i64)>,
) -> u64 {
    let mut next = start;
    for (time, delta) in events {
        if time >= finish && used <= limit {
            break;
        }
        if time > start && used > limit {
            next = time;
        }
        used += delta;
        if time >= finish && used <= limit {
            break;
        }
    }
    next
}

enum Profile {
    Dense(Vec<Vec<u32>>),
    Sparse(Vec<BTreeMap<u64, i64>>),
    Indexed(Vec<EventIndex>),
}

impl Profile {
    fn new(data: &Prepared<'_>) -> Self {
        let resources = data.problem.renewable_capacities.len();
        if data.horizon <= 100_000 && (data.horizon as usize).saturating_mul(resources) <= 1_000_000
        {
            Self::Dense(vec![vec![0; data.horizon as usize]; resources])
        } else {
            let origin = data
                .problem
                .projects
                .iter()
                .map(|p| u64::from(p.release))
                .min()
                .unwrap();
            // A checkpoint saves a scan once the prefix spans at least one
            // block. Require a substantial share of jobs with later earliest
            // starts to amortize the prefix updates on earlier insertions.
            let late_queries = (data.earliest.len() / 4).max(EVENTS_PER_BLOCK);
            let has_late_queries = data
                .earliest
                .iter()
                .filter(|&&t| t > origin)
                .nth(late_queries - 1)
                .is_some();
            if has_late_queries {
                Self::Indexed((0..resources).map(|_| EventIndex::default()).collect())
            } else {
                Self::Sparse(vec![BTreeMap::new(); resources])
            }
        }
    }

    fn earliest(&self, mut start: u64, mode: &Mode, capacities: &[u32]) -> u64 {
        let duration = u64::from(mode.duration);
        if duration == 0 {
            return start;
        }
        match self {
            Self::Dense(profile) => {
                let mut time = start;
                while time - start < duration {
                    let blocked = mode.renewable.iter().enumerate().any(|(r, &qty)| {
                        qty > 0 && profile[r][time as usize] > capacities[r] - qty
                    });
                    time += 1;
                    if blocked {
                        start = time;
                    }
                }
            }
            sparse => {
                // A conflict lasting through time t eliminates every start up to t.
                loop {
                    let mut next = start;
                    for (r, &qty) in mode
                        .renewable
                        .iter()
                        .enumerate()
                        .filter(|(_, qty)| **qty != 0)
                    {
                        let limit = i64::from(capacities[r] - qty);
                        let finish = start + duration;
                        let end = match sparse {
                            Self::Sparse(profile) => conflict_end(
                                start,
                                finish,
                                limit,
                                0,
                                profile[r].iter().map(|(&time, &delta)| (time, delta)),
                            ),
                            Self::Indexed(profile) => {
                                let (used, events) = profile[r].after(start);
                                conflict_end(start, finish, limit, used, events.copied())
                            }
                            Self::Dense(_) => unreachable!(),
                        };
                        next = next.max(end);
                    }
                    if next == start {
                        break;
                    }
                    start = next;
                }
            }
        }
        start
    }

    fn update(&mut self, start: u64, mode: &Mode, insert: bool) {
        let finish = start + u64::from(mode.duration);
        if finish == start {
            return;
        }
        for (r, &qty) in mode
            .renewable
            .iter()
            .enumerate()
            .filter(|(_, qty)| **qty != 0)
        {
            match self {
                Self::Dense(profile) => {
                    for used in &mut profile[r][start as usize..finish as usize] {
                        if insert {
                            *used += qty;
                        } else {
                            *used -= qty;
                        }
                    }
                }
                Self::Indexed(profile) => {
                    let delta = i64::from(qty) * if insert { 1 } else { -1 };
                    profile[r].add(start, delta);
                    profile[r].add(finish, -delta);
                }
                Self::Sparse(profile) => {
                    let delta = if insert {
                        i64::from(qty)
                    } else {
                        -i64::from(qty)
                    };
                    for (time, change) in [(start, delta), (finish, -delta)] {
                        let entry = profile[r].entry(time).or_default();
                        *entry += change;
                        if *entry == 0 {
                            profile[r].remove(&time);
                        }
                    }
                }
            }
        }
    }
}

fn make_solution(data: &Prepared<'_>, assignments: Vec<Assignment>) -> Solution {
    let makespan = data
        .problem
        .projects
        .iter()
        .map(|project| assignments[project.sink].start)
        .max()
        .unwrap();
    Solution {
        assignments,
        makespan,
    }
}

fn schedule(
    data: &Prepared<'_>,
    modes: &[usize],
    priorities: &[f64],
    parallel: bool,
    budget: &Budget,
) -> Option<Solution> {
    let p = data.problem;
    let mut profile = Profile::new(data);
    let mut left: Vec<_> = data.pred.iter().map(Vec::len).collect();
    let mut eligible: Vec<_> = data
        .order
        .iter()
        .copied()
        .filter(|&i| left[i] == 0)
        .collect();
    let mut est: Vec<_> = p
        .jobs
        .iter()
        .map(|job| u64::from(p.projects[job.project].release))
        .collect();
    let mut assignments = vec![Assignment { mode: 0, start: 0 }; p.jobs.len()];
    for step in 0..p.jobs.len() {
        if step.is_multiple_of(32) && interrupted(budget) {
            return None;
        }
        let mut selected = 0usize;
        let mut start = u64::MAX;
        if parallel {
            // Earliest feasible start first, then dispatch priority.
            for (pos, &i) in eligible.iter().enumerate() {
                if est[i] > start {
                    continue;
                }
                let time =
                    profile.earliest(est[i], &p.jobs[i].modes[modes[i]], &p.renewable_capacities);
                if time < start || (time == start && priorities[i] > priorities[eligible[selected]])
                {
                    start = time;
                    selected = pos;
                }
            }
        } else {
            selected = eligible
                .iter()
                .enumerate()
                .max_by(|&(_, &a), &(_, &b)| {
                    priorities[a]
                        .total_cmp(&priorities[b])
                        .then_with(|| b.cmp(&a))
                })
                .map(|(pos, _)| pos)
                .unwrap();
        }
        let i = eligible.swap_remove(selected);
        let mode = &p.jobs[i].modes[modes[i]];
        if !parallel {
            start = profile.earliest(est[i], mode, &p.renewable_capacities);
        }
        assignments[i] = Assignment {
            mode: modes[i],
            start,
        };
        profile.update(start, mode, true);
        for &j in &p.jobs[i].successors {
            est[j] = est[j].max(start + u64::from(mode.duration));
            left[j] -= 1;
            if left[j] == 0 {
                eligible.push(j);
            }
        }
    }
    Some(make_solution(data, assignments))
}

fn interrupted(budget: &Budget) -> bool {
    matches!(budget.stop_reason(), "time_limit" | "cancelled")
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn index(&mut self, len: usize) -> usize {
        (self.next() % len as u64) as usize
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

fn nonrenewable_usage(p: &Problem, modes: &[usize]) -> Vec<u64> {
    let mut usage = vec![0; p.nonrenewable_capacities.len()];
    for (job, &m) in p.jobs.iter().zip(modes) {
        for (u, &quantity) in usage.iter_mut().zip(&job.modes[m].nonrenewable) {
            *u += u64::from(quantity);
        }
    }
    usage
}

fn excess(used: u64, capacity: u32) -> f64 {
    used.saturating_sub(u64::from(capacity)) as f64 / f64::from(capacity.max(1))
}

fn slack(data: &Prepared<'_>, i: usize) -> u64 {
    data.baseline[data.problem.jobs[i].project] - data.earliest[i] - data.tail[i]
}

fn repair(data: &Prepared<'_>, modes: &mut [usize], random: &mut Random, budget: &Budget) -> bool {
    let p = data.problem;
    let caps = &p.nonrenewable_capacities;
    let mut usage = nonrenewable_usage(p, modes);
    for step in 0..=p.jobs.len().saturating_mul(2) {
        let penalty: f64 = usage
            .iter()
            .zip(caps)
            .map(|(&used, &cap)| excess(used, cap))
            .sum();
        if penalty == 0.0 {
            return true;
        }
        if step.is_multiple_of(8) && interrupted(budget) {
            return false;
        }
        let mut best = None;
        let mut best_gain = 0.0;
        for (i, job) in p.jobs.iter().enumerate() {
            let current = &job.modes[modes[i]];
            for &m in &data.modes[i] {
                if m == modes[i] {
                    continue;
                }
                let candidate = &job.modes[m];
                let remaining: f64 = usage
                    .iter()
                    .zip(caps)
                    .zip(current.nonrenewable.iter().zip(&candidate.nonrenewable))
                    .map(|((&used, &cap), (&from, &to))| {
                        excess(used - u64::from(from) + u64::from(to), cap)
                    })
                    .sum();
                if remaining + 1e-12 >= penalty {
                    continue;
                }
                let duration_cost = (f64::from(candidate.duration) - f64::from(current.duration))
                    / (1.0 + (slack(data, i) as f64).sqrt());
                let energy_cost =
                    0.2 * (data.resource_costs[i][m] - data.resource_costs[i][modes[i]]);
                let gain = (penalty - remaining) * (0.9 + 0.2 * random.unit())
                    / (0.5 + (duration_cost + energy_cost).max(0.0));
                if gain > best_gain {
                    best_gain = gain;
                    best = Some((i, m));
                }
            }
        }
        let Some((i, m)) = best else {
            return false;
        };
        let job = &p.jobs[i];
        for ((used, &from), &to) in usage
            .iter_mut()
            .zip(&job.modes[modes[i]].nonrenewable)
            .zip(&job.modes[m].nonrenewable)
        {
            *used = *used - u64::from(from) + u64::from(to);
        }
        modes[i] = m;
    }
    false
}

fn choose_modes(data: &Prepared<'_>, trial: usize, random: &mut Random) -> Vec<usize> {
    let p = data.problem;
    let prices: Vec<_> = p
        .nonrenewable_capacities
        .iter()
        .map(|&cap| {
            let weight = if trial == 0 {
                0.0
            } else {
                0.15 + 2.5 * random.unit()
            };
            weight * p.jobs.len() as f64 / f64::from(cap.max(1))
        })
        .collect();
    let energy_weight = if trial == 0 {
        0.15
    } else {
        random.unit() * 2.0
    };
    data.modes
        .iter()
        .enumerate()
        .map(|(i, modes)| {
            modes
                .iter()
                .copied()
                .map(|m| {
                    let mode = &p.jobs[i].modes[m];
                    let cost = f64::from(mode.duration)
                        + energy_weight * data.resource_costs[i][m]
                        + mode
                            .nonrenewable
                            .iter()
                            .zip(&prices)
                            .map(|(&qty, &price)| f64::from(qty) * price)
                            .sum::<f64>()
                        + if trial == 0 { 0.0 } else { 2.0 * random.unit() };
                    (m, cost)
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0
        })
        .collect()
}

fn priorities(data: &Prepared<'_>, modes: &[usize], offsets: &[f64]) -> Vec<f64> {
    let p = data.problem;
    let mut tail = vec![0; p.jobs.len()];
    for &i in data.order.iter().rev() {
        tail[i] = u64::from(p.jobs[i].modes[modes[i]].duration)
            + p.jobs[i]
                .successors
                .iter()
                .map(|&j| tail[j])
                .max()
                .unwrap_or(0);
    }
    data.order
        .iter()
        .fold(vec![0.0; p.jobs.len()], |mut priority, &i| {
            priority[i] = tail[i] as f64 - 0.20 * slack(data, i) as f64
                + 0.30 * data.resource_costs[i][modes[i]]
                + offsets[i];
            priority
        })
}

struct Candidate {
    modes: Vec<usize>,
    offsets: Vec<f64>,
    score: Score,
}

fn remember(
    data: &Prepared<'_>,
    solution: Solution,
    best: &mut Option<(Score, Solution)>,
    budget: &mut Budget,
) -> Score {
    let value = score(data, &solution);
    if best.as_ref().is_none_or(|(old, _)| value < *old) {
        if let Ok(checked) = check_prepared(data, &solution) {
            budget.record(checked.0 as f64);
            *best = Some((checked, solution));
        }
    }
    value
}

fn completion_bound(data: &Prepared<'_>, finishes: &[Option<u64>]) -> Score {
    let p = data.problem;
    let mut starts = data.earliest.clone();
    for &i in &data.order {
        let end = finishes[i].unwrap_or(starts[i] + data.shortest[i]);
        for &j in &p.jobs[i].successors {
            starts[j] = starts[j].max(end);
        }
    }
    let mut value = (0, 0);
    for (pid, project) in p.projects.iter().enumerate() {
        let end = finishes[project.sink].unwrap_or(starts[project.sink]);
        value.0 += u128::from(end - data.baseline[pid]);
        value.1 = value.1.max(end);
    }
    value
}

struct Enumeration<'a, 'p> {
    data: &'a Prepared<'p>,
    profile: Profile,
    modes: Vec<Vec<usize>>,
    assignments: Vec<Assignment>,
    finishes: Vec<Option<u64>>,
    remaining: Vec<u64>,
}

impl Enumeration<'_, '_> {
    fn search(&mut self, depth: usize, best: &mut Option<(Score, Solution)>, budget: &mut Budget) {
        if !budget.tick() {
            return;
        }
        if best
            .as_ref()
            .is_some_and(|(incumbent, _)| completion_bound(self.data, &self.finishes) >= *incumbent)
        {
            return;
        }
        let p = self.data.problem;
        if depth == p.jobs.len() {
            remember(
                self.data,
                make_solution(self.data, self.assignments.clone()),
                best,
                budget,
            );
            return;
        }
        for idx in 0..self.data.order.len() {
            let i = self.data.order[idx];
            if self.finishes[i].is_some() {
                continue;
            }
            let mut start_bound = u64::from(p.projects[p.jobs[i].project].release);
            let ready = self.data.pred[i].iter().all(|&j| {
                if let Some(finish) = self.finishes[j] {
                    start_bound = start_bound.max(finish);
                    true
                } else {
                    false
                }
            });
            if !ready {
                continue;
            }

            for k in 0..self.modes[i].len() {
                if budget.stopped() {
                    return;
                }
                let m = self.modes[i][k];
                let mode = &p.jobs[i].modes[m];
                if !self
                    .remaining
                    .iter()
                    .zip(&mode.nonrenewable)
                    .all(|(&left, &qty)| left >= u64::from(qty))
                {
                    continue;
                }
                let start = self
                    .profile
                    .earliest(start_bound, mode, &p.renewable_capacities);
                self.profile.update(start, mode, true);
                self.assignments[i] = Assignment { mode: m, start };
                self.finishes[i] = Some(start + u64::from(mode.duration));
                for (left, &qty) in self.remaining.iter_mut().zip(&mode.nonrenewable) {
                    *left -= u64::from(qty);
                }
                self.search(depth + 1, best, budget);
                for (left, &qty) in self.remaining.iter_mut().zip(&mode.nonrenewable) {
                    *left += u64::from(qty);
                }
                self.finishes[i] = None;
                self.profile.update(start, mode, false);
                if budget.construct_only() && best.is_some() {
                    return;
                }
            }
        }
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let data = prepare(p)?;
    let mut best = initial
        .map(|s| check_prepared(&data, s).map(|value| (value, s.clone())))
        .transpose()?;
    if let Some((value, _)) = &best {
        budget.record(value.0 as f64);
    }
    if (budget.construct_only() && best.is_some()) || data.modes.iter().any(Vec::is_empty) {
        return Ok(best.map(|(_, solution)| solution));
    }

    let mut rng = Random(budget.seed());
    let n = p.jobs.len();
    let global_bound = completion_bound(&data, &vec![None; n]);
    let scale = (data.tail.iter().copied().max().unwrap_or(0) as f64).max(4.0);
    let movable: Vec<_> = data
        .modes
        .iter()
        .enumerate()
        .filter(|(_, modes)| modes.len() > 1)
        .map(|(i, _)| i)
        .collect();
    let mut walk: Option<Candidate> = None;
    let mut elite: Option<Candidate> = None;
    let mut trial = 0usize;

    while best.as_ref().is_none_or(|(value, _)| *value > global_bound) && budget.tick() {
        let restart = walk.is_none() || trial.is_multiple_of(191);
        let (mut modes, mut offsets) = if restart {
            if !trial.is_multiple_of(3) {
                if let Some(base) = &elite {
                    (
                        base.modes.clone(),
                        base.offsets
                            .iter()
                            .map(|&off| off + (rng.unit() - 0.5) * scale / 2.0)
                            .collect(),
                    )
                } else {
                    (choose_modes(&data, trial, &mut rng), vec![0.0; n])
                }
            } else {
                let offsets = if trial == 0 {
                    vec![0.0; n]
                } else {
                    (0..n).map(|_| (rng.unit() - 0.5) * scale).collect()
                };
                (choose_modes(&data, trial, &mut rng), offsets)
            }
        } else {
            let base = walk.as_ref().unwrap();
            (base.modes.clone(), base.offsets.clone())
        };
        if !restart || (elite.is_some() && !trial.is_multiple_of(3)) {
            if !movable.is_empty() && rng.unit() < 0.72 {
                let mutations = if trial.is_multiple_of(7) {
                    1 + rng.index(5)
                } else {
                    1 + rng.index(2)
                };
                for _ in 0..mutations {
                    let i = movable[rng.index(movable.len())];
                    let options = &data.modes[i];
                    modes[i] = options[rng.index(options.len())];
                }
            }
            if rng.unit() < 0.7 {
                let magnitude = if trial.is_multiple_of(13) {
                    scale
                } else {
                    scale / 4.0
                };
                for _ in 0..1 + rng.index(3) {
                    let offset = &mut offsets[rng.index(n)];
                    *offset = (*offset + (rng.unit() - 0.5) * magnitude).clamp(-scale, scale);
                }
            }
        }

        if repair(&data, &mut modes, &mut rng, budget) {
            let priority = priorities(&data, &modes, &offsets);
            let parallel = n <= 200 && trial % 17 == 1;
            if let Some(solution) = schedule(&data, &modes, &priority, parallel, budget) {
                let value = remember(&data, solution, &mut best, budget);
                if budget.construct_only() {
                    break;
                }
                if elite.as_ref().is_none_or(|e| value < e.score) {
                    elite = Some(Candidate {
                        modes: modes.clone(),
                        offsets: offsets.clone(),
                        score: value,
                    });
                }
                if restart || walk.as_ref().is_none_or(|c| value <= c.score) {
                    walk = Some(Candidate {
                        modes,
                        offsets,
                        score: value,
                    });
                }
            }
        }
        trial += 1;
        if n <= 16 && trial >= 256 {
            break;
        }
    }

    if n <= 16
        && !budget.stopped()
        && (!budget.construct_only() || best.is_none())
        && best.as_ref().is_none_or(|(value, _)| *value > global_bound)
    {
        let mut modes = data.modes.clone();
        for (i, options) in modes.iter_mut().enumerate() {
            options.sort_by_key(|&m| p.jobs[i].modes[m].duration);
        }
        Enumeration {
            data: &data,
            profile: Profile::new(&data),
            modes,
            assignments: vec![Assignment { mode: 0, start: 0 }; n],
            finishes: vec![None; n],
            remaining: p
                .nonrenewable_capacities
                .iter()
                .map(|&x| u64::from(x))
                .collect(),
        }
        .search(0, &mut best, budget);
    }
    Ok(best.map(|(_, solution)| solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(duration: u32, renewable: u32, nonrenewable: u32) -> Mode {
        Mode {
            duration,
            renewable: vec![renewable],
            nonrenewable: vec![nonrenewable],
        }
    }

    fn two_projects() -> Problem {
        let marker = mode(0, 0, 0);
        Problem {
            projects: vec![
                Project {
                    release: 0,
                    source: 0,
                    sink: 2,
                },
                Project {
                    release: 1,
                    source: 3,
                    sink: 5,
                },
            ],
            jobs: vec![
                Job {
                    project: 0,
                    successors: vec![1],
                    modes: vec![marker.clone()],
                },
                Job {
                    project: 0,
                    successors: vec![2],
                    modes: vec![mode(2, 1, 3), mode(3, 0, 1)],
                },
                Job {
                    project: 0,
                    successors: vec![],
                    modes: vec![marker.clone()],
                },
                Job {
                    project: 1,
                    successors: vec![4],
                    modes: vec![marker.clone()],
                },
                Job {
                    project: 1,
                    successors: vec![5],
                    modes: vec![mode(3, 1, 1)],
                },
                Job {
                    project: 1,
                    successors: vec![],
                    modes: vec![marker],
                },
            ],
            renewable_capacities: vec![1],
            nonrenewable_capacities: vec![4],
        }
    }

    fn brute_force(p: &Problem) -> (u64, u64) {
        let mut best = (u64::MAX, u64::MAX);
        let second = &p.jobs[4].modes[0];
        for first in &p.jobs[1].modes {
            if first.nonrenewable[0] + second.nonrenewable[0] > p.nonrenewable_capacities[0] {
                continue;
            }
            for start_a in 0..=8u64 {
                for start_b in 1..=8u64 {
                    let end_a = start_a + u64::from(first.duration);
                    let end_b = start_b + u64::from(second.duration);
                    if (0..end_a.max(end_b)).any(|time| {
                        (if start_a <= time && time < end_a {
                            first.renewable[0]
                        } else {
                            0
                        }) + (if start_b <= time && time < end_b {
                            second.renewable[0]
                        } else {
                            0
                        }) > p.renewable_capacities[0]
                    }) {
                        continue;
                    }
                    best = best.min((end_a + end_b - 6, end_a.max(end_b)));
                }
            }
        }
        best
    }

    fn fast_first() -> Solution {
        Solution {
            assignments: [0, 0, 2, 1, 2, 5]
                .into_iter()
                .map(|start| Assignment { mode: 0, start })
                .collect(),
            makespan: 5,
        }
    }

    #[test]
    fn agrees_with_independent_enumeration_and_breaks_ties() {
        let p = two_projects();
        let warm = fast_first();
        assert_eq!(check(&p, &warm).unwrap(), 1.0);
        let found = solve(&p, Some(&warm), &mut Budget::new(1.0, 3_000, 41))
            .unwrap()
            .unwrap();
        let objective = check(&p, &found).unwrap();
        assert_eq!((objective as u64, found.makespan), brute_force(&p));
        assert_eq!(found.makespan, 4);
        assert_eq!(objective, 1.0);
    }

    #[test]
    fn warm_start_and_construction_respect_work_limits() {
        let p = two_projects();
        let warm = fast_first();
        let unchanged = solve(&p, Some(&warm), &mut Budget::new(0.0, 0, 0))
            .unwrap()
            .unwrap();
        assert_eq!(unchanged.makespan, warm.makespan);
        assert!(solve(&p, None, &mut Budget::new(0.0, 0, 0))
            .unwrap()
            .is_none());
        let constructed = solve(&p, None, &mut Budget::new(1.0, 1, 41).construction())
            .unwrap()
            .unwrap();
        assert!(check(&p, &constructed).is_ok());
    }

    #[test]
    fn bad_assignments_and_models_are_rejected() {
        let p = two_projects();
        let mut s = fast_first();
        s.assignments[4].start = 1;
        assert!(check(&p, &s).unwrap_err().contains("renewable"));
        s.assignments[4].start = 0;
        assert!(check(&p, &s).unwrap_err().contains("release"));
        s = fast_first();
        s.assignments[2].start = 1;
        assert!(check(&p, &s).unwrap_err().contains("predecessor"));
        s = fast_first();
        s.makespan += 1;
        assert!(check(&p, &s).unwrap_err().contains("makespan"));
        assert!(solve(&p, Some(&s), &mut Budget::new(0.0, 0, 0)).is_err());

        let mut constrained = p.clone();
        constrained.nonrenewable_capacities[0] = 3;
        assert!(check(&constrained, &fast_first())
            .unwrap_err()
            .contains("nonrenewable"));
        let feasible = solve(&constrained, None, &mut Budget::new(1.0, 1_000, 41))
            .unwrap()
            .unwrap();
        assert_eq!(feasible.assignments[1].mode, 1);

        constrained.jobs[1].modes[0].renewable.clear();
        assert!(validate(&constrained)
            .unwrap_err()
            .contains("vector length"));
        let mut bad = p.clone();
        bad.jobs[0].successors.push(4);
        assert!(validate(&bad).unwrap_err().contains("invalid successor"));
        let mut bad = p.clone();
        bad.jobs[1].modes.clear();
        assert!(validate(&bad).unwrap_err().contains("no modes"));
    }

    #[test]
    fn sparse_renewable_profile_handles_large_release_times() {
        let mut p = two_projects();
        for project in &mut p.projects {
            project.release += 1_000_000_000;
        }
        let found = solve(&p, None, &mut Budget::new(1.0, 3_000, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &found).unwrap(), 1.0);
        assert_eq!(found.makespan, 1_000_000_004);
    }

    #[test]
    fn zero_duration_consumes_nonrenewable_resources_only() {
        let mut p = two_projects();
        p.jobs[1].modes = vec![mode(0, u32::MAX, 3)];
        let found = solve(&p, None, &mut Budget::new(1.0, 1_000, 41))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &found).unwrap(), 0.0);
        p.nonrenewable_capacities[0] = 3;
        assert!(check(&p, &found).unwrap_err().contains("nonrenewable"));
        assert!(solve(&p, None, &mut Budget::new(1.0, 1_000, 41))
            .unwrap()
            .is_none());
    }
    #[test]
    fn indexed_sparse_events_match_ordered_map_through_removals() {
        let mut baseline = Profile::Sparse(vec![BTreeMap::new()]);
        let mut indexed = Profile::Indexed(vec![EventIndex::default()]);
        let mut activity = mode(5, 1, 0);
        for i in 0..165 {
            let start = 1_000_000_000 + (i / 3) * 12 + i % 3;
            baseline.update(start, &activity, true);
            indexed.update(start, &activity, true);
        }
        for i in (1..165).step_by(7) {
            let start = 1_000_000_000 + (i / 3) * 12 + i % 3;
            baseline.update(start, &activity, false);
            indexed.update(start, &activity, false);
        }
        activity.renewable[0] = 3;
        for release in 999_999_999..1_000_000_680 {
            assert_eq!(
                indexed.earliest(release, &activity, &[4]),
                baseline.earliest(release, &activity, &[4]),
            );
        }
    }
}
