use crate::Budget;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{HashSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub processing_times: Vec<u32>,
    pub stations: usize,
    pub cycle_time: u32,
    pub precedence: Vec<[usize; 2]>,
    /// Inclusive zero-based station bounds for each task.
    #[serde(default)]
    pub station_windows: Option<Vec<[usize; 2]>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub assignment: Vec<usize>,
}

struct Line {
    earliest: Vec<usize>,
    latest: Vec<usize>,
    pred: Vec<Vec<usize>>,
    succ: Vec<Vec<usize>>,
    order: Vec<usize>,
    total: u64,
}

fn prepare(p: &Problem) -> Result<Line, String> {
    let n = p.processing_times.len();
    if n == 0 || p.stations == 0 || p.cycle_time == 0 {
        return Err("at least one task and station and a positive cycle time are required".into());
    }
    if p.processing_times.contains(&0) {
        return Err("task times must be positive".into());
    }
    let mut pred = vec![vec![]; n];
    let mut succ = vec![vec![]; n];
    for &[i, j] in &p.precedence {
        if i >= n || j >= n || i == j {
            return Err("precedence references an invalid task".into());
        }
        succ[i].push(j);
        pred[j].push(i);
    }
    let mut degrees: Vec<_> = pred.iter().map(Vec::len).collect();
    let mut ready: VecDeque<_> = (0..n).filter(|&i| degrees[i] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while let Some(i) = ready.pop_front() {
        order.push(i);
        for &j in &succ[i] {
            degrees[j] -= 1;
            if degrees[j] == 0 {
                ready.push_back(j);
            }
        }
    }
    if order.len() != n {
        return Err("precedence graph must be acyclic".into());
    }

    let mut earliest = vec![0; n];
    let mut latest = vec![p.stations - 1; n];
    if let Some(windows) = &p.station_windows {
        if windows.len() != n {
            return Err("expected a station window for each task".into());
        }
        for (i, &[lo, hi]) in windows.iter().enumerate() {
            if lo > hi || hi >= p.stations {
                return Err(format!("invalid station window for task {i}"));
            }
            earliest[i] = lo;
            latest[i] = hi;
        }
    }
    for &i in &order {
        for &j in &succ[i] {
            earliest[j] = earliest[j].max(earliest[i]);
        }
    }
    for &i in order.iter().rev() {
        for &j in &succ[i] {
            latest[i] = latest[i].min(latest[j]);
        }
    }
    let total = p.processing_times.iter().map(|&t| u64::from(t)).sum();
    Ok(Line {
        earliest,
        latest,
        pred,
        succ,
        order,
        total,
    })
}

pub fn validate(p: &Problem) -> Result<(), String> {
    prepare(p).map(|_| ())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.assignment.len() != p.processing_times.len() {
        return Err("expected one station per task".into());
    }
    let mut loads = std::collections::BTreeMap::<usize, u64>::new();
    for (i, &station) in s.assignment.iter().enumerate() {
        if station >= p.stations
            || p.station_windows
                .as_ref()
                .is_some_and(|w| station < w[i][0] || station > w[i][1])
        {
            return Err(format!("task {i} is outside its station window"));
        }
        let load = loads.entry(station).or_default();
        *load += u64::from(p.processing_times[i]);
        if *load > u64::from(p.cycle_time) {
            return Err(format!("station {station} exceeds the cycle time"));
        }
    }
    for &[i, j] in &p.precedence {
        if s.assignment[i] > s.assignment[j] {
            return Err(format!("precedence {i} -> {j} is violated"));
        }
    }
    let minimum = if loads.len() == p.stations {
        loads.values().copied().min().unwrap_or(0)
    } else {
        0
    };
    Ok((u64::from(p.cycle_time) - minimum) as f64)
}

struct Direction<'a> {
    p: &'a Problem,
    line: &'a Line,
    reversed: bool,
}

impl Direction<'_> {
    fn bounds(&self, i: usize) -> (usize, usize) {
        if self.reversed {
            (
                self.p.stations - 1 - self.line.latest[i],
                self.p.stations - 1 - self.line.earliest[i],
            )
        } else {
            (self.line.earliest[i], self.line.latest[i])
        }
    }

    fn dependencies(&self, i: usize) -> &[usize] {
        if self.reversed {
            &self.line.succ[i]
        } else {
            &self.line.pred[i]
        }
    }

    fn station(&self, station: usize) -> usize {
        if self.reversed {
            self.p.stations - 1 - station
        } else {
            station
        }
    }
}

fn priority(d: &Direction<'_>, seed: u64, rule: u64) -> Vec<(usize, Reverse<u64>, u64, usize)> {
    let p = d.p;
    let mut tail: Vec<_> = p.processing_times.iter().map(|&t| u64::from(t)).collect();
    let mut order = d.line.order.clone();
    if !d.reversed {
        order.reverse();
    }
    for i in order {
        let (pred, dep) = if d.reversed {
            (&d.line.succ, &d.line.pred)
        } else {
            (&d.line.pred, &d.line.succ)
        };
        let longest = dep[i].iter().map(|&j| tail[j]).max().unwrap_or(0);
        tail[i] += longest + pred[i].len() as u64;
    }
    (0..p.processing_times.len())
        .map(|i| {
            let noise = mix(seed.wrapping_add(i as u64));
            let key = match rule % 5 {
                0 => tail[i],
                1 => u64::from(p.processing_times[i]),
                2 => tail[i] * (16 + noise % 64),
                3 => u64::from(p.processing_times[i]) * (16 + noise % 64),
                _ => noise,
            };
            (d.bounds(i).1, Reverse(key), noise, i)
        })
        .collect()
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn greedy(
    d: &Direction<'_>,
    order: &[usize],
    target: u64,
    budget: &mut Budget,
) -> Option<Solution> {
    let p = d.p;
    let cap = u64::from(p.cycle_time);
    let mut left = d.line.total;
    let mut assignment = vec![usize::MAX; order.len()];
    let mut assigned = 0;
    for s in 0..p.stations {
        if assigned == order.len() {
            return (target == 0 || s == p.stations).then_some(Solution { assignment });
        }
        if !budget.tick() {
            return None;
        }
        let mut load = 0;
        let next_count = (p.stations - s - 1) as u128;
        let limit = u64::try_from(u128::from(left).saturating_sub(next_count * u128::from(target)))
            .unwrap_or(u64::MAX)
            .min(cap);
        let required = u64::try_from(u128::from(left).saturating_sub(next_count * u128::from(cap)))
            .unwrap_or(u64::MAX)
            .max(target);
        while let Some(i) = order.iter().copied().find(|&i| {
            let (lo, hi) = d.bounds(i);
            assignment[i] == usize::MAX
                && lo <= s
                && s <= hi
                && load + u64::from(p.processing_times[i]) <= limit
                && d.dependencies(i)
                    .iter()
                    .all(|&j| assignment[j] != usize::MAX)
        }) {
            assignment[i] = d.station(s);
            load += u64::from(p.processing_times[i]);
            assigned += 1;
        }
        if load < required
            || order
                .iter()
                .any(|&i| assignment[i] == usize::MAX && d.bounds(i).1 <= s)
        {
            return None;
        }
        left -= load;
    }
    (assigned == order.len()).then_some(Solution { assignment })
}

struct Search<'a, 'b> {
    d: &'a Direction<'a>,
    order: &'a [usize],
    masks: Vec<u128>,
    assignment: Vec<usize>,
    failed: HashSet<(u128, usize, u64)>,
    target: u64,
    end: u64,
    all: u128,
    budget: &'b mut Budget,
}

impl Search<'_, '_> {
    fn visit(&mut self, done: u128, station: usize, load: u64, left: u64) -> bool {
        if !self.budget.tick() || self.budget.moves() >= self.end {
            return false;
        }
        let p = self.d.p;
        let cap = u64::from(p.cycle_time);
        if done == self.all {
            return load >= self.target && (station + 1 == p.stations || self.target == 0);
        }
        let state = (done, station, load);
        if !self.failed.insert(state) {
            return false;
        }
        let after = (p.stations - station - 1) as u128;
        let mut available = Vec::new();
        let mut mandatory = 0;
        let mut possible = 0;
        for &i in self.order {
            let bit = 1_u128 << i;
            if done & bit != 0 {
                continue;
            }
            let (lo, hi) = self.d.bounds(i);
            if hi < station {
                return false;
            }
            if lo > station {
                continue;
            }
            let duration = u64::from(p.processing_times[i]);
            possible += duration;
            if hi == station {
                mandatory += duration;
            }
            if self.masks[i] & !done == 0 && load + duration <= cap {
                available.push(i);
            }
        }
        if load + mandatory > cap
            || (u128::from(left) + u128::from(load.min(self.target))
                < (after + 1) * u128::from(self.target))
            || u128::from(left) > after * u128::from(cap) + u128::from((cap - load).min(possible))
        {
            return false;
        }

        if load >= self.target
            && mandatory == 0
            && after > 0
            && u128::from(left) <= after * u128::from(cap)
            && self.visit(done, station + 1, 0, left)
        {
            return true;
        }
        for i in available {
            let duration = u64::from(p.processing_times[i]);
            self.assignment[i] = self.d.station(station);
            if self.visit(
                done | (1_u128 << i),
                station,
                load + duration,
                left - duration,
            ) {
                return true;
            }
            self.assignment[i] = usize::MAX;
            if self.budget.stopped() || self.budget.moves() >= self.end {
                break;
            }
        }
        false
    }
}

fn smooth(p: &Problem, line: &Line, solution: &mut Solution, budget: &mut Budget) {
    let n = p.processing_times.len();
    if p.stations > n || budget.construct_only() {
        return;
    }
    let mut loads = vec![0; p.stations];
    for (i, &s) in solution.assignment.iter().enumerate() {
        loads[s] += u64::from(p.processing_times[i]);
    }
    let cap = u64::from(p.cycle_time);
    let key = |loads: &[u64]| {
        let minimum = loads.iter().copied().min().unwrap();
        let variance = loads.iter().map(|&v| u128::from(v).pow(2)).sum::<u128>();
        (minimum, Reverse(variance))
    };
    let mut quality = key(&loads);
    let upper = line.total / p.stations as u64;
    for _ in 0..n.min(20) {
        if quality.0 == upper {
            break;
        }
        let mut selected = None;
        'tasks: for i in 0..n {
            let from = solution.assignment[i];
            let time = u64::from(p.processing_times[i]);
            for j in i + 1..n + p.stations {
                let (to, other) = if j < n {
                    (solution.assignment[j], u64::from(p.processing_times[j]))
                } else {
                    (j - n, 0)
                };
                if to == from || time == other || !budget.tick() {
                    if budget.stopped() {
                        break 'tasks;
                    }
                    continue;
                }
                let new_from = loads[from] - time + other;
                let new_to = loads[to] - other + time;
                if new_to > cap
                    || new_from > cap
                    || new_to.min(new_from) < loads[to].min(loads[from])
                {
                    continue;
                }
                let station = |task| {
                    if task == i {
                        to
                    } else if task == j {
                        from
                    } else {
                        solution.assignment[task]
                    }
                };
                let fits = |task: usize, s| {
                    line.earliest[task] <= s
                        && s <= line.latest[task]
                        && line.pred[task].iter().all(|&pred| station(pred) <= s)
                        && line.succ[task].iter().all(|&succ| s <= station(succ))
                };
                if !fits(i, to) || (j < n && !fits(j, from)) {
                    continue;
                }
                let (a, b) = (loads[from], loads[to]);
                loads[from] = new_from;
                loads[to] = new_to;
                let trial = key(&loads);
                loads[from] = a;
                loads[to] = b;
                if trial > quality {
                    selected = Some((i, j, from, to, new_from, new_to, trial));
                    break 'tasks;
                }
            }
        }
        let Some((i, j, from, to, new_from, new_to, trial)) = selected else {
            break;
        };
        solution.assignment[i] = to;
        if j < n {
            solution.assignment[j] = from;
        }
        loads[from] = new_from;
        loads[to] = new_to;
        quality = trial;
    }
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let line = prepare(p)?;
    let n = p.processing_times.len();
    if p.processing_times.iter().any(|&t| t > p.cycle_time)
        || (line.total as u128) > (p.stations as u128) * u128::from(p.cycle_time)
        || (0..n).any(|i| line.earliest[i] > line.latest[i])
    {
        return Ok(None);
    }

    let mut best = initial.cloned();
    let cap = u64::from(p.cycle_time);
    let upper = line.total / p.stations as u64;
    let mut best_min = if let Some(s) = initial {
        cap - check(p, s)? as u64
    } else {
        0
    };
    for attempt in 0..1024_u64 {
        if budget.stopped() || (best.is_some() && (best_min == upper || budget.construct_only())) {
            break;
        }
        let direction = Direction {
            p,
            line: &line,
            reversed: attempt % 2 != 0,
        };
        let scores = priority(
            &direction,
            budget.seed().wrapping_add(attempt * 0x9e37),
            attempt / 2,
        );
        let mut order: Vec<_> = (0..n).collect();
        order.sort_by_key(|&i| scores[i]);
        let target = if best.is_none() {
            0
        } else if attempt % 4 == 0 {
            upper
        } else {
            best_min + 1
        };
        let mut solution = greedy(&direction, &order, target, budget);
        if solution.is_none()
            && n <= 128
            && p.stations <= 128
            && attempt % 4 <= 1
            && !budget.stopped()
        {
            let masks = (0..n)
                .map(|i| {
                    direction
                        .dependencies(i)
                        .iter()
                        .fold(0, |bits, &j| bits | (1_u128 << j))
                })
                .collect();
            let limit = if n <= 25 { 100_000 } else { 12_000 };
            let end = budget.moves().saturating_add(limit);
            let mut search = Search {
                d: &direction,
                order: &order,
                masks,
                assignment: vec![usize::MAX; n],
                failed: HashSet::new(),
                target,
                end,
                all: u128::MAX >> (128 - n),
                budget,
            };
            if search.visit(0, 0, 0, line.total) {
                solution = Some(Solution {
                    assignment: search.assignment,
                });
            }
        }
        if let Some(mut s) = solution {
            smooth(p, &line, &mut s, budget);
            let value = check(p, &s)?;
            let min = cap - value as u64;
            if best.is_none() || min > best_min {
                budget.record(value);
                best = Some(s);
                best_min = min;
            }
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worst_idle_time_and_windows() {
        let p = Problem {
            processing_times: vec![4, 3, 4, 2],
            stations: 2,
            cycle_time: 10,
            precedence: vec![[0, 1], [1, 2]],
            station_windows: Some(vec![[0, 0], [0, 1], [1, 1], [0, 1]]),
        };
        let s = solve(&p, None, &mut Budget::new(1., 1000, 3))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 4.);
        assert!(check(
            &p,
            &Solution {
                assignment: vec![0, 1, 0, 1]
            }
        )
        .is_err());
        let mut bad = p;
        bad.precedence.push([2, 0]);
        assert!(validate(&bad).is_err());
    }
}
