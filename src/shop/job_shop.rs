//! Fixed-route job shops with release dates and total weighted tardiness.

use crate::Budget;
use serde::{Deserialize, Serialize};

const MAX_OPERATIONS: usize = 20_000;
const NONE: usize = usize::MAX;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub machine_count: usize,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    pub release_date: u64,
    pub due_date: i64,
    pub weight: u64,
    pub operations: Vec<Operation>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Operation {
    pub machine: usize,
    pub duration: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub starts: Vec<Vec<u64>>,
}

fn tardiness(completion: u64, due_date: i64) -> u128 {
    (i128::from(completion) - i128::from(due_date)).max(0) as u128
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

    let mut duration = 0_u64;
    let mut operation_count = 0;
    let mut release_date = 0;
    for (j, job) in p.jobs.iter().enumerate() {
        if job.operations.is_empty() || job.weight == 0 {
            return Err(format!("job {j} needs operations and a positive weight"));
        }
        if job.operations.len() > MAX_OPERATIONS - operation_count {
            return Err(format!("problem has more than {MAX_OPERATIONS} operations"));
        }
        operation_count += job.operations.len();
        release_date = release_date.max(job.release_date);
        for (i, op) in job.operations.iter().enumerate() {
            if op.machine >= p.machine_count || op.duration == 0 {
                return Err(format!(
                    "invalid machine or duration for job {j}, operation {i}"
                ));
            }
            duration = duration
                .checked_add(op.duration)
                .ok_or("total duration overflows u64")?;
        }
    }

    let horizon = release_date
        .checked_add(duration)
        .ok_or("planning horizon overflows u64")?;
    let mut weighted_tardiness = 0_u128;
    let mut weighted_completion = 0_u128;
    for job in &p.jobs {
        weighted_tardiness = (job.weight as u128)
            .checked_mul(tardiness(horizon, job.due_date))
            .and_then(|value| weighted_tardiness.checked_add(value))
            .ok_or("weighted tardiness bound overflows u128")?;
        weighted_completion = weighted_completion
            .checked_add(u128::from(job.weight) * u128::from(horizon))
            .ok_or("weighted completion bound overflows u128")?;
    }
    Ok(())
}

fn checked_objective(p: &Problem, s: &Solution) -> Result<u128, String> {
    if s.starts.len() != p.jobs.len() {
        return Err("wrong number of rows in starts".into());
    }
    let mut intervals = vec![Vec::new(); p.machine_count];
    let mut value = 0_u128;
    for (j, (job, row)) in p.jobs.iter().zip(&s.starts).enumerate() {
        if row.len() != job.operations.len() {
            return Err(format!("wrong number of start times for job {j}"));
        }
        let mut completion = job.release_date;
        for (i, (&start, op)) in row.iter().zip(&job.operations).enumerate() {
            if start < completion {
                return Err(format!("job {j}, operation {i} starts before it is ready"));
            }
            completion = start
                .checked_add(op.duration)
                .ok_or_else(|| format!("job {j}, operation {i} completion overflows u64"))?;
            intervals[op.machine].push((start, completion));
        }
        value = (job.weight as u128)
            .checked_mul(tardiness(completion, job.due_date))
            .and_then(|cost| value.checked_add(cost))
            .ok_or("weighted tardiness overflows u128")?;
    }

    for (machine, sequence) in intervals.iter_mut().enumerate() {
        sequence.sort_unstable();
        if sequence.windows(2).any(|pair| pair[0].1 > pair[1].0) {
            return Err(format!("overlapping operations on machine {machine}"));
        }
    }
    Ok(value)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    checked_objective(p, s).map(|value| value as f64)
}

#[derive(Clone, Copy)]
struct Task {
    job: usize,
    machine: usize,
    duration: u64,
    remaining: u64,
    prior: usize,
    next: usize,
}

struct Shop<'a> {
    problem: &'a Problem,
    tasks: Vec<Task>,
    ranges: Vec<std::ops::Range<usize>>,
    mean_duration: f64,
}

type Orders = Vec<Vec<usize>>;

impl<'a> Shop<'a> {
    fn new(problem: &'a Problem) -> Self {
        let mut tasks = Vec::new();
        let mut ranges = Vec::with_capacity(problem.jobs.len());
        let mut total = 0;
        for (job, row) in problem.jobs.iter().enumerate() {
            let first = tasks.len();
            let end = first + row.operations.len();
            let mut remaining = row.operations.iter().map(|op| op.duration).sum::<u64>();
            total += remaining;
            for (index, op) in (first..end).zip(&row.operations) {
                tasks.push(Task {
                    job,
                    machine: op.machine,
                    duration: op.duration,
                    remaining,
                    prior: if index == first { NONE } else { index - 1 },
                    next: if index + 1 == end { NONE } else { index + 1 },
                });
                remaining -= op.duration;
            }
            ranges.push(first..end);
        }
        let mean_duration = total as f64 / tasks.len() as f64;
        Self {
            problem,
            tasks,
            ranges,
            mean_duration,
        }
    }

    fn witness(&self, finishes: &[u64]) -> Solution {
        Solution {
            starts: self
                .ranges
                .iter()
                .map(|range| {
                    range
                        .clone()
                        .map(|i| finishes[i] - self.tasks[i].duration)
                        .collect()
                })
                .collect(),
        }
    }

    fn orders_from(&self, solution: &Solution) -> Orders {
        let mut orders = vec![Vec::new(); self.problem.machine_count];
        for (j, range) in self.ranges.iter().enumerate() {
            for (i, id) in range.clone().enumerate() {
                orders[self.tasks[id].machine].push((solution.starts[j][i], id));
            }
        }
        orders
            .into_iter()
            .map(|mut order| {
                order.sort_unstable();
                order.into_iter().map(|(_, id)| id).collect()
            })
            .collect()
    }

    fn priority(&self, id: usize, start: u64, slack_scale: f64, length_power: f64) -> f64 {
        let task = self.tasks[id];
        let job = &self.problem.jobs[task.job];
        let length = task.remaining as f64 / self.mean_duration;
        let slack = (job.due_date as f64 - start as f64 - task.remaining as f64).max(0.0);
        let urgency = 1.0 / (1.0 + slack / (self.mean_duration * slack_scale));
        job.weight as f64 * urgency / length.powf(length_power)
    }

    fn dispatch_serial(&self, rng: &mut Random, variant: u64) -> Orders {
        let mut jobs = Vec::with_capacity(self.ranges.len());
        let slack_scale = if variant == 0 {
            4.0
        } else {
            1.5 + 14.0 * rng.fraction()
        };
        let length_power = if variant == 0 {
            0.6
        } else {
            0.25 + 1.20 * rng.fraction()
        };
        for (j, range) in self.ranges.iter().enumerate() {
            let mut priority = self.priority(
                range.start,
                self.problem.jobs[j].release_date,
                slack_scale,
                length_power,
            );
            if variant != 0 {
                priority *= 0.65 + 0.7 * rng.fraction();
            }
            jobs.push((priority, j));
        }
        jobs.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

        let mut slots = vec![Vec::<(u64, u64, usize)>::new(); self.problem.machine_count];
        // Insert into existing gaps on small shops. For larger inputs,
        // appending bounds the work to one pass after sorting jobs.
        let insert = self.tasks.len() <= 2_000;
        for (_, j) in jobs {
            let mut ready = self.problem.jobs[j].release_date;
            for id in self.ranges[j].clone() {
                let task = self.tasks[id];
                let sequence = &mut slots[task.machine];
                let mut index = sequence.len();
                if insert {
                    index = sequence.partition_point(|&(_, end, _)| end <= ready);
                    while let Some(&(start, end, _)) = sequence.get(index) {
                        if start - ready.min(start) >= task.duration {
                            break;
                        }
                        ready = end;
                        index += 1;
                    }
                } else if let Some(&(_, end, _)) = sequence.last() {
                    ready = ready.max(end);
                }
                let end = ready + task.duration;
                sequence.insert(index, (ready, end, id));
                ready = end;
            }
        }
        slots
            .into_iter()
            .map(|sequence| sequence.into_iter().map(|(_, _, id)| id).collect())
            .collect()
    }

    fn dispatch_conflicts(
        &self,
        rng: &mut Random,
        variant: u64,
        budget: &Budget,
    ) -> Option<Orders> {
        let deterministic = variant == 1;
        let slack_scale = if deterministic {
            4.0
        } else {
            1.5 + 14.0 * rng.fraction()
        };
        let length_power = if deterministic {
            0.6
        } else {
            0.25 + 1.20 * rng.fraction()
        };
        let wait_allowance = if deterministic {
            0
        } else {
            (rng.fraction().powi(3) * self.mean_duration) as u64
        };
        let mut ready = self
            .ranges
            .iter()
            .enumerate()
            .map(|(j, range)| (range.start, self.problem.jobs[j].release_date))
            .collect::<Vec<_>>();
        let mut machine_ready = vec![0; self.problem.machine_count];
        let mut orders = vec![Vec::new(); self.problem.machine_count];
        let mut positions = Vec::with_capacity(ready.len());

        while !ready.is_empty() {
            if budget.stopped() {
                return None;
            }
            let mut first_finish = u64::MAX;
            let mut conflict_machine = NONE;
            positions.clear();
            for &(id, job_ready) in &ready {
                let task = self.tasks[id];
                let start = job_ready.max(machine_ready[task.machine]);
                let finish = start + task.duration;
                positions.push(start);
                if conflict_machine == NONE || finish < first_finish {
                    first_finish = finish;
                    conflict_machine = task.machine;
                }
            }
            let threshold = first_finish.saturating_add(wait_allowance);
            let mut best = f64::NEG_INFINITY;
            let mut position = NONE;
            for (i, &(id, _)) in ready.iter().enumerate() {
                let task = self.tasks[id];
                if task.machine == conflict_machine && positions[i] < threshold {
                    let mut priority = self.priority(id, positions[i], slack_scale, length_power);
                    if !deterministic {
                        priority *= 0.55 + 0.90 * rng.fraction();
                    }
                    if priority > best {
                        best = priority;
                        position = i;
                    }
                }
            }
            let (id, _) = ready[position];
            let task = self.tasks[id];
            let finish = positions[position] + task.duration;
            orders[task.machine].push(id);
            machine_ready[task.machine] = finish;
            if task.next == NONE {
                ready.swap_remove(position);
            } else {
                ready[position] = (task.next, finish);
            }
        }
        Some(orders)
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Score {
    tardiness: u128,
    completion: u128,
}

struct Evaluation {
    finishes: Vec<u64>,
    machine_prior: Vec<usize>,
    machine_next: Vec<usize>,
    indegree: Vec<u8>,
    queue: Vec<usize>,
    critical: Vec<bool>,
}

impl Evaluation {
    fn new(n: usize) -> Self {
        Self {
            finishes: vec![0; n],
            machine_prior: vec![NONE; n],
            machine_next: vec![NONE; n],
            indegree: vec![0; n],
            queue: Vec::with_capacity(n),
            critical: vec![false; n],
        }
    }

    fn score(&mut self, shop: &Shop<'_>, orders: &Orders) -> Option<Score> {
        for order in orders {
            let mut prior = NONE;
            for &id in order {
                self.machine_prior[id] = prior;
                if prior != NONE {
                    self.machine_next[prior] = id;
                }
                prior = id;
            }
            if prior != NONE {
                self.machine_next[prior] = NONE;
            }
        }

        self.queue.clear();
        for (id, task) in shop.tasks.iter().enumerate() {
            let deps = u8::from(task.prior != NONE) + u8::from(self.machine_prior[id] != NONE);
            self.indegree[id] = deps;
            if deps == 0 {
                self.queue.push(id);
            }
        }

        let mut head = 0;
        while head < self.queue.len() {
            let id = self.queue[head];
            head += 1;
            let task = shop.tasks[id];
            let job_ready = if task.prior == NONE {
                shop.problem.jobs[task.job].release_date
            } else {
                self.finishes[task.prior]
            };
            let machine_ready = if self.machine_prior[id] == NONE {
                0
            } else {
                self.finishes[self.machine_prior[id]]
            };
            self.finishes[id] = job_ready.max(machine_ready) + task.duration;
            for next in [task.next, self.machine_next[id]] {
                if next != NONE {
                    self.indegree[next] -= 1;
                    if self.indegree[next] == 0 {
                        self.queue.push(next);
                    }
                }
            }
        }
        if head != shop.tasks.len() {
            return None;
        }
        let mut score = Score {
            tardiness: 0,
            completion: 0,
        };
        for (job, range) in shop.problem.jobs.iter().zip(&shop.ranges) {
            let completion = self.finishes[range.end - 1];
            score.tardiness += u128::from(job.weight) * tardiness(completion, job.due_date);
            score.completion += u128::from(job.weight) * u128::from(completion);
        }
        Some(score)
    }

    fn mark_critical(&mut self, shop: &Shop<'_>) {
        self.critical.fill(false);
        for (job, range) in shop.problem.jobs.iter().zip(&shop.ranges) {
            let last = range.end - 1;
            self.critical[last] = tardiness(self.finishes[last], job.due_date) > 0;
        }
        for &id in self.queue.iter().rev() {
            if !self.critical[id] {
                continue;
            }
            let task = shop.tasks[id];
            let start = self.finishes[id] - task.duration;
            for prior in [task.prior, self.machine_prior[id]] {
                if prior != NONE && self.finishes[prior] == start {
                    self.critical[prior] = true;
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Move {
    machine: usize,
    from: usize,
    to: usize,
}

impl Move {
    fn apply(self, orders: &mut Orders) {
        let order = &mut orders[self.machine];
        if self.from < self.to {
            order[self.from..=self.to].rotate_left(1);
        } else {
            order[self.to..=self.from].rotate_right(1);
        }
    }

    fn undo(self, orders: &mut Orders) {
        Self {
            machine: self.machine,
            from: self.to,
            to: self.from,
        }
        .apply(orders);
    }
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

    fn fraction(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1_u64 << 53) as f64
    }

    fn index(&mut self, len: usize) -> usize {
        (self.next() % len as u64) as usize
    }

    fn shuffle<T>(&mut self, values: &mut [T]) {
        for end in (1..values.len()).rev() {
            values.swap(end, self.index(end + 1));
        }
    }
}

struct Incumbent {
    value: Option<u128>,
    solution: Option<Solution>,
}

impl Incumbent {
    fn update(
        &mut self,
        shop: &Shop<'_>,
        evaluation: &Evaluation,
        score: Score,
        budget: &mut Budget,
    ) -> Result<(), String> {
        if self.value.is_some_and(|value| value <= score.tardiness) {
            return Ok(());
        }
        let solution = shop.witness(&evaluation.finishes);
        let value = checked_objective(shop.problem, &solution)?;
        debug_assert_eq!(value, score.tardiness);
        self.value = Some(value);
        self.solution = Some(solution);
        budget.record(value as f64);
        Ok(())
    }
}

fn adjacent_moves(shop: &Shop<'_>, orders: &Orders, evaluation: &Evaluation) -> Vec<Move> {
    let mut moves = Vec::new();
    for (machine, order) in orders.iter().enumerate() {
        for (i, pair) in order.windows(2).enumerate() {
            let [left, right] = [pair[0], pair[1]];
            if (evaluation.critical[left] || evaluation.critical[right])
                && shop.tasks[left].job != shop.tasks[right].job
            {
                moves.push(Move {
                    machine,
                    from: i,
                    to: i + 1,
                });
            }
        }
    }
    moves
}

fn insertion_moves(orders: &Orders, evaluation: &Evaluation, radius: usize) -> Vec<Move> {
    let mut moves = Vec::new();
    for (machine, order) in orders.iter().enumerate() {
        for (from, &id) in order.iter().enumerate() {
            if evaluation.critical[id] {
                let first = from.saturating_sub(radius);
                let last = (from + radius).min(order.len() - 1);
                for to in first..=last {
                    if from.abs_diff(to) > 1 {
                        moves.push(Move { machine, from, to });
                    }
                }
            }
        }
    }
    moves
}

fn improve(
    shop: &Shop<'_>,
    orders: &mut Orders,
    evaluation: &mut Evaluation,
    incumbent: &mut Incumbent,
    rng: &mut Random,
    budget: &mut Budget,
    radius: usize,
) -> Result<(), String> {
    let mut score = evaluation
        .score(shop, orders)
        .ok_or("cyclic machine order")?;
    incumbent.update(shop, evaluation, score, budget)?;

    'search: while !budget.stopped() && score.tardiness > 0 {
        evaluation.mark_critical(shop);
        for use_insertions in [false, true] {
            let mut moves = if use_insertions {
                insertion_moves(orders, evaluation, radius)
            } else {
                adjacent_moves(shop, orders, evaluation)
            };
            rng.shuffle(&mut moves);
            for step in moves {
                if !budget.tick() {
                    return Ok(());
                }
                step.apply(orders);
                if let Some(trial) = evaluation.score(shop, orders) {
                    if trial < score {
                        score = trial;
                        incumbent.update(shop, evaluation, score, budget)?;
                        continue 'search;
                    }
                }
                step.undo(orders);
            }
        }
        break;
    }
    Ok(())
}

fn perturb(
    shop: &Shop<'_>,
    orders: &mut Orders,
    busy: &[usize],
    evaluation: &mut Evaluation,
    rng: &mut Random,
    budget: &mut Budget,
    strength: usize,
) {
    for _ in 0..strength {
        // Retry a few orientations if job arcs block a sampled move.
        for _ in 0..8 {
            if !budget.tick() {
                return;
            }
            let machine = busy[rng.index(busy.len())];
            let len = orders[machine].len();
            let from = rng.index(len);
            let mut to = rng.index(len - 1);
            if to >= from {
                to += 1;
            }
            let step = Move { machine, from, to };
            step.apply(orders);
            if evaluation.score(shop, orders).is_some() {
                break;
            }
            step.undo(orders);
        }
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let initial_value = initial
        .map(|solution| checked_objective(p, solution))
        .transpose()?;
    let mut incumbent = Incumbent {
        value: initial_value,
        solution: initial.cloned(),
    };
    if let Some(value) = incumbent.value {
        budget.record(value as f64);
        if value == 0 || budget.construct_only() || budget.stopped() {
            return Ok(incumbent.solution);
        }
    }
    if !budget.tick() {
        return Ok(incumbent.solution);
    }

    let shop = Shop::new(p);
    let mut rng = Random(budget.seed());
    let mut evaluation = Evaluation::new(shop.tasks.len());
    let mut elite = match initial {
        Some(solution) => shop.orders_from(solution),
        None => shop.dispatch_serial(&mut rng, 0),
    };
    let mut elite_score = evaluation
        .score(&shop, &elite)
        .ok_or("cyclic machine order")?;
    incumbent.update(&shop, &evaluation, elite_score, budget)?;

    if budget.construct_only() || elite_score.tardiness == 0 {
        return Ok(incumbent.solution);
    }

    let busy = elite
        .iter()
        .enumerate()
        .filter(|(_, order)| {
            order
                .windows(2)
                .any(|pair| shop.tasks[pair[0]].job != shop.tasks[pair[1]].job)
        })
        .map(|(machine, _)| machine)
        .collect::<Vec<_>>();
    if busy.is_empty() {
        return Ok(incumbent.solution);
    }

    // Construct a small pool before spending work on the local neighborhood.
    for variant in 1..=16 {
        if !budget.tick() || shop.tasks.len() > 2_000 {
            break;
        }
        let orders = if variant % 3 == 0 {
            shop.dispatch_serial(&mut rng, variant)
        } else if let Some(orders) = shop.dispatch_conflicts(&mut rng, variant, budget) {
            orders
        } else {
            break;
        };
        let score = evaluation
            .score(&shop, &orders)
            .ok_or("cyclic machine order")?;
        incumbent.update(&shop, &evaluation, score, budget)?;
        if score < elite_score {
            elite_score = score;
            elite = orders;
        }
        if elite_score.tardiness == 0 {
            return Ok(incumbent.solution);
        }
    }

    improve(
        &shop,
        &mut elite,
        &mut evaluation,
        &mut incumbent,
        &mut rng,
        budget,
        6,
    )?;
    elite_score = evaluation
        .score(&shop, &elite)
        .ok_or("cyclic machine order")?;
    let mut iteration = 0_u64;
    let mut stale = 0_usize;

    while elite_score.tardiness > 0 && budget.tick() {
        iteration = iteration.wrapping_add(1);
        let expanded_search = iteration.is_multiple_of(3);
        let mut orders = if iteration.is_multiple_of(7) && shop.tasks.len() <= 2_000 {
            if expanded_search {
                shop.dispatch_serial(&mut rng, iteration)
            } else if let Some(orders) = shop.dispatch_conflicts(&mut rng, iteration, budget) {
                orders
            } else {
                break;
            }
        } else {
            let mut orders = elite.clone();
            let strength = 1 + rng.index(3 + (stale / 5).min(6));
            perturb(
                &shop,
                &mut orders,
                &busy,
                &mut evaluation,
                &mut rng,
                budget,
                strength,
            );
            orders
        };

        improve(
            &shop,
            &mut orders,
            &mut evaluation,
            &mut incumbent,
            &mut rng,
            budget,
            if expanded_search { 12 } else { 6 },
        )?;
        let score = evaluation
            .score(&shop, &orders)
            .ok_or("cyclic machine order")?;
        if score < elite_score {
            elite_score = score;
            elite = orders;
            stale = 0;
        } else {
            stale = stale.saturating_add(1);
        }
    }

    Ok(incumbent.solution)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(machine: usize, duration: u64) -> Operation {
        Operation { machine, duration }
    }

    fn job(release_date: u64, due_date: i64, weight: u64, operations: Vec<Operation>) -> Job {
        Job {
            release_date,
            due_date,
            weight,
            operations,
        }
    }

    // Enumerate integer start times independently of machine orders and the
    // production checker. The duration of a serial schedule bounds the optimum.
    fn oracle(p: &Problem) -> u128 {
        fn visit(
            p: &Problem,
            horizon: u64,
            occupations: &mut [Vec<bool>],
            position: (usize, usize),
            ready: u64,
            value: u128,
            best: &mut u128,
        ) {
            let (j, i) = position;
            if j == p.jobs.len() {
                *best = (*best).min(value);
                return;
            }
            let job = &p.jobs[j];
            if i == job.operations.len() {
                let cost = (i128::from(ready) - i128::from(job.due_date)).max(0) as u128;
                let next_ready = p.jobs.get(j + 1).map_or(0, |next| next.release_date);
                visit(
                    p,
                    horizon,
                    occupations,
                    (j + 1, 0),
                    next_ready,
                    value + cost * u128::from(job.weight),
                    best,
                );
                return;
            }
            let task = &job.operations[i];
            for start in ready..=(horizon - task.duration) {
                let times = start as usize..(start + task.duration) as usize;
                if occupations[task.machine][times.clone()]
                    .iter()
                    .any(|&busy| busy)
                {
                    continue;
                }
                occupations[task.machine][times.clone()].fill(true);
                visit(
                    p,
                    horizon,
                    occupations,
                    (j, i + 1),
                    start + task.duration,
                    value,
                    best,
                );
                occupations[task.machine][times].fill(false);
            }
        }

        let releases = p.jobs.iter().map(|job| job.release_date).max().unwrap();
        let duration = p
            .jobs
            .iter()
            .flat_map(|job| &job.operations)
            .map(|op| op.duration)
            .sum::<u64>();
        let horizon = releases + duration;
        let mut occupations = vec![vec![false; horizon as usize]; p.machine_count];
        let mut best = u128::MAX;
        visit(
            p,
            horizon,
            &mut occupations,
            (0, 0),
            p.jobs[0].release_date,
            0,
            &mut best,
        );
        best
    }

    #[test]
    fn tiny_oracle_and_machine_revisit() {
        let p = Problem {
            machine_count: 2,
            jobs: vec![
                job(0, 3, 1, vec![op(0, 2), op(1, 1), op(0, 1)]),
                job(1, 3, 4, vec![op(1, 1), op(0, 2)]),
                job(0, 4, 2, vec![op(1, 2)]),
            ],
        };
        let mut budget = Budget::new(2.0, 2_000, 41);
        let s = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &s).unwrap(), oracle(&p) as f64);
    }

    #[test]
    fn prefers_weighted_tardiness_to_makespan() {
        let p = Problem {
            machine_count: 1,
            jobs: vec![job(0, 4, 1, vec![op(0, 4)]), job(1, 3, 5, vec![op(0, 2)])],
        };
        let shorter_makespan = Solution {
            starts: vec![vec![0], vec![4]],
        };
        let longer_makespan = Solution {
            starts: vec![vec![3], vec![1]],
        };
        assert_eq!(check(&p, &shorter_makespan).unwrap(), 15.0);
        assert_eq!(check(&p, &longer_makespan).unwrap(), 3.0);
        let mut budget = Budget::new(2.0, 400, 41);
        let s = solve(&p, Some(&shorter_makespan), &mut budget)
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 3.0);
    }

    #[test]
    fn rejects_cycles_even_when_other_jobs_are_unaffected() {
        let p = Problem {
            machine_count: 3,
            jobs: vec![
                job(0, 4, 1, vec![op(0, 1), op(1, 1)]),
                job(0, 4, 1, vec![op(1, 1), op(0, 1)]),
                job(0, 0, 1, vec![op(2, 1)]),
            ],
        };
        let shop = Shop::new(&p);
        let mut eval = Evaluation::new(shop.tasks.len());
        assert!(eval
            .score(&shop, &vec![vec![3, 0], vec![1, 2], vec![4]])
            .is_none());
        assert!(eval
            .score(&shop, &vec![vec![0, 3], vec![2, 1], vec![4]])
            .is_some());
    }

    #[test]
    fn invalid_inputs_and_interrupted_warm_start() {
        let mut p = Problem {
            machine_count: 1,
            jobs: vec![job(2, -1, 3, vec![op(0, 3)])],
        };
        let delayed = Solution {
            starts: vec![vec![10]],
        };
        let released_too_early = Solution {
            starts: vec![vec![1]],
        };
        let overflow = Solution {
            starts: vec![vec![u64::MAX]],
        };
        let missing = Solution {
            starts: vec![vec![]],
        };
        let mut budget = Budget::new(0.0, 0, 41);
        assert!(solve(&p, Some(&released_too_early), &mut budget).is_err());
        assert_eq!(
            solve(&p, Some(&delayed), &mut budget)
                .unwrap()
                .unwrap()
                .starts,
            delayed.starts
        );
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
        assert!(check(&p, &overflow).is_err());
        assert!(check(&p, &missing).is_err());
        p.jobs[0].operations[0].machine = 1;
        assert!(validate(&p).is_err());
        p.jobs[0].operations[0].machine = 0;
        p.jobs[0].operations[0].duration = u64::MAX;
        assert!(validate(&p).is_err());
    }
}
