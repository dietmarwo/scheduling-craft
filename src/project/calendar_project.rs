use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub(super) type Lag = (usize, usize, i64);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub periods: Vec<i64>,
    pub capacity: u64,
    pub demands: Vec<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub durations: Vec<i64>,
    pub lags: Vec<Lag>,
    pub deadline: i64,
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub sink_deadline_only: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub start_times: Vec<i64>,
}

pub(super) fn validate_times(durations: &[i64], lags: &[Lag], deadline: i64) -> Result<(), String> {
    let n = durations.len();
    if n < 2 || deadline < 0 || durations[0] != 0 || durations[n - 1] != 0 {
        return Err("a nonnegative deadline and two zero-duration endpoints are required".into());
    }
    if durations.iter().any(|&d| d < 0) {
        return Err("durations must be nonnegative".into());
    }
    if lags.iter().any(|&(i, j, _)| i >= n || j >= n) {
        return Err("lag refers to an unknown activity".into());
    }
    Ok(())
}

pub(super) fn check_times(
    durations: &[i64],
    lags: &[Lag],
    deadline: i64,
    starts: &[i64],
) -> Result<(), String> {
    if starts.len() != durations.len() || starts.first() != Some(&0) {
        return Err("provide one start per activity, with the first start fixed at zero".into());
    }
    for (i, (&start, &duration)) in starts.iter().zip(durations).enumerate() {
        if start < 0 || start > deadline - duration {
            return Err(format!("activity {i} is outside the project horizon"));
        }
    }
    for &(i, j, lag) in lags {
        if starts[j] - starts[i] < lag {
            return Err(format!("start-to-start lag {i} -> {j} is violated"));
        }
    }
    Ok(())
}

pub fn validate(p: &Problem) -> Result<(), String> {
    validate_times(&p.durations, &p.lags, p.deadline)?;
    for r in &p.resources {
        if r.demands.len() != p.durations.len()
            || r.periods.first().is_some_and(|&t| t < 1)
            || r.periods.last().is_some_and(|&t| t > p.deadline)
            || r.periods.windows(2).any(|w| w[0] >= w[1])
        {
            return Err("resource demands must index every activity and periods must be a sorted subset of 1..=deadline".into());
        }
        let count = r.periods.len() as i128;
        if r.demands
            .iter()
            .zip(&p.durations)
            .try_fold(0_i128, |total, (&q, &d)| {
                total.checked_add(i128::from(q) * count.min(i128::from(d)))
            })
            .is_none()
        {
            return Err("resource consumption exceeds supported arithmetic range".into());
        }
    }
    Ok(())
}

fn count_periods(periods: &[i64], start: i64, finish: i64) -> i128 {
    (periods.partition_point(|&t| t <= finish) - periods.partition_point(|&t| t <= start)) as i128
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let horizon = if p.sink_deadline_only {
        i64::MAX
    } else {
        p.deadline
    };
    check_times(&p.durations, &p.lags, horizon, &s.start_times)?;
    if s.start_times[p.durations.len() - 1] > p.deadline {
        return Err("project sink exceeds its deadline".into());
    }
    for (k, r) in p.resources.iter().enumerate() {
        let used: i128 = s
            .start_times
            .iter()
            .zip(&p.durations)
            .zip(&r.demands)
            .filter(|&((_, &duration), &q)| duration != 0 && q != 0)
            .map(|((&start, &duration), &q)| {
                i128::from(q) * count_periods(&r.periods, start, start + duration)
            })
            .sum();
        if used > i128::from(r.capacity) {
            return Err(format!("partially renewable resource {k} exceeds capacity"));
        }
    }
    Ok(s.start_times[p.durations.len() - 1] as f64)
}

#[derive(Clone)]
pub(super) struct Bounds {
    pub lower: Vec<i64>,
    pub upper: Vec<i64>,
}

impl Bounds {
    pub fn new(durations: &[i64], deadline: i64, target: i64) -> Self {
        let mut upper: Vec<_> = durations.iter().map(|&d| deadline - d).collect();
        upper[0] = 0;
        *upper.last_mut().unwrap() = target;
        Self {
            lower: vec![0; durations.len()],
            upper,
        }
    }
}

pub(super) struct Temporal<'a> {
    arcs: &'a [Lag],
    outgoing: Vec<Vec<(usize, i64)>>,
    incoming: Vec<Vec<(usize, i64)>>,
}

impl<'a> Temporal<'a> {
    pub fn new(arcs: &'a [Lag], n: usize) -> Self {
        let mut outgoing = vec![Vec::new(); n];
        let mut incoming = vec![Vec::new(); n];
        for &(i, j, lag) in arcs {
            if i != j {
                outgoing[i].push((j, lag));
                incoming[j].push((i, lag));
            }
        }
        Self {
            arcs,
            outgoing,
            incoming,
        }
    }

    pub fn propagate(&self, bounds: &mut Bounds) -> bool {
        if bounds
            .lower
            .iter()
            .zip(&bounds.upper)
            .any(|(lo, hi)| lo > hi)
        {
            return false;
        }
        for _ in 0..bounds.lower.len() {
            let mut changed = false;
            for &(i, j, lag) in self.arcs {
                let lo = i128::from(bounds.lower[i]) + i128::from(lag);
                let hi = i128::from(bounds.upper[j]) - i128::from(lag);
                if lo > i128::from(bounds.upper[j]) || hi < i128::from(bounds.lower[i]) {
                    return false;
                }
                if lo > i128::from(bounds.lower[j]) {
                    bounds.lower[j] = lo as i64;
                    changed = true;
                }
                if hi < i128::from(bounds.upper[i]) {
                    bounds.upper[i] = hi as i64;
                    changed = true;
                }
            }
            if !changed {
                return true;
            }
        }
        false
    }

    pub fn window(&self, starts: &[i64], bounds: &Bounds, i: usize) -> (i64, i64) {
        let mut lo = i128::from(bounds.lower[i]);
        let mut hi = i128::from(bounds.upper[i]);
        for &(j, lag) in &self.incoming[i] {
            lo = lo.max(i128::from(starts[j]) + i128::from(lag));
        }
        for &(j, lag) in &self.outgoing[i] {
            hi = hi.min(i128::from(starts[j]) - i128::from(lag));
        }
        (lo as i64, hi as i64)
    }

    pub fn force(&self, starts: &[i64], bounds: &Bounds, i: usize, value: i64) -> Option<Vec<i64>> {
        let increase = value > starts[i];
        let mut new = starts.to_vec();
        new[i] = value;
        let mut queue = VecDeque::from([i]);
        while let Some(k) = queue.pop_front() {
            let neighbors = if increase {
                &self.outgoing[k]
            } else {
                &self.incoming[k]
            };
            for &(j, lag) in neighbors {
                let bound = if increase {
                    i128::from(new[k]) + i128::from(lag)
                } else {
                    i128::from(new[k]) - i128::from(lag)
                };
                if bound < i128::from(bounds.lower[j]) && !increase
                    || bound > i128::from(bounds.upper[j]) && increase
                {
                    return None;
                }
                if (increase && bound > i128::from(new[j]))
                    || (!increase && bound < i128::from(new[j]))
                {
                    new[j] = bound as i64;
                    queue.push_back(j);
                }
            }
        }
        Some(new)
    }
}

pub(super) struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut x = self.0;
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
        x ^ (x >> 31)
    }

    pub fn range(&mut self, lower: i64, upper: i64) -> i64 {
        lower + (self.next() % ((upper - lower) as u64 + 1)) as i64
    }

    pub fn shuffle(&mut self, indices: &mut [usize]) {
        for i in (1..indices.len()).rev() {
            indices.swap(i, (self.next() % (i as u64 + 1)) as usize);
        }
    }
}

struct Calendar<'a> {
    p: &'a Problem,
    prefix: Vec<Option<Vec<usize>>>,
    active: Vec<Vec<(usize, i128)>>,
}

impl<'a> Calendar<'a> {
    fn new(p: &'a Problem) -> Self {
        let dense = usize::try_from(p.deadline)
            .ok()
            .and_then(|d| d.checked_add(1))
            .filter(|&d| d.saturating_mul(p.resources.len()) <= 4_000_000);
        let prefix = p
            .resources
            .iter()
            .map(|r| {
                dense.map(|n| {
                    let mut result = vec![0; n];
                    for &t in &r.periods {
                        result[t as usize] = 1;
                    }
                    for i in 1..result.len() {
                        result[i] += result[i - 1];
                    }
                    result
                })
            })
            .collect();
        let active = p
            .durations
            .iter()
            .enumerate()
            .map(|(i, &duration)| {
                p.resources
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| duration != 0 && r.demands[i] != 0 && !r.periods.is_empty())
                    .map(|(k, r)| (k, i128::from(r.demands[i])))
                    .collect()
            })
            .collect();
        Self { p, prefix, active }
    }

    fn periods(&self, i: usize, k: usize, start: i64) -> i128 {
        let finish = start + self.p.durations[i];
        self.prefix[k].as_ref().map_or_else(
            || count_periods(&self.p.resources[k].periods, start, finish),
            |prefix| {
                let lo = start.min(self.p.deadline) as usize;
                let hi = finish.min(self.p.deadline) as usize;
                (prefix[hi] - prefix[lo]) as i128
            },
        )
    }

    fn usage(&self, starts: &[i64]) -> Vec<i128> {
        let mut used = vec![0; self.p.resources.len()];
        for (i, &start) in starts.iter().enumerate() {
            self.replace(&mut used, i, None, start);
        }
        used
    }

    fn replace(&self, used: &mut [i128], i: usize, old: Option<i64>, new: i64) {
        for &(k, demand) in &self.active[i] {
            let before = old.map_or(0, |s| self.periods(i, k, s));
            used[k] += demand * (self.periods(i, k, new) - before);
        }
    }

    fn feasible(&self, used: &[i128]) -> bool {
        used.iter()
            .zip(&self.p.resources)
            .all(|(&u, r)| u <= i128::from(r.capacity))
    }

    fn penalty(&self, k: usize, usage: i128) -> f64 {
        let capacity = self.p.resources[k].capacity;
        let excess = (usage - i128::from(capacity)).max(0) as f64 / (capacity.max(1) as f64).sqrt();
        excess * (1.0 + excess)
    }

    fn loss(&self, used: &[i128]) -> f64 {
        used.iter()
            .enumerate()
            .map(|(k, &u)| self.penalty(k, u))
            .sum()
    }
}

pub(super) fn interpolate(bounds: &Bounds, numerator: i64, denominator: i64) -> Vec<i64> {
    bounds
        .lower
        .iter()
        .zip(&bounds.upper)
        .map(|(&lo, &hi)| {
            lo + (i128::from(hi - lo) * i128::from(numerator) / i128::from(denominator)) as i64
        })
        .collect()
}

fn repair(
    calendar: &Calendar<'_>,
    temporal: &Temporal<'_>,
    bounds: &Bounds,
    initial: Vec<i64>,
    rng: &mut Random,
    budget: &mut Budget,
    sweeps: usize,
) -> Option<Vec<i64>> {
    let mut starts = initial;
    let mut used = calendar.usage(&starts);
    let mut indices: Vec<_> = (1..starts.len() - 1)
        .filter(|&i| bounds.lower[i] != bounds.upper[i])
        .collect();
    if indices.is_empty() {
        return calendar.feasible(&used).then_some(starts);
    }
    let mut best_loss = calendar.loss(&used);
    let mut best = starts.clone();
    let mut idle_sweeps = 0;
    for sweep in 0..sweeps {
        if calendar.feasible(&used) {
            return Some(starts);
        }
        if budget.stopped() {
            break;
        }
        rng.shuffle(&mut indices);
        for &i in &indices {
            if !budget.tick() {
                return None;
            }
            let (lo, hi) = temporal.window(&starts, bounds, i);
            if lo == hi || calendar.active[i].is_empty() {
                continue;
            }
            let old = starts[i];
            let before: Vec<_> = calendar.active[i]
                .iter()
                .map(|&(k, q)| used[k] - q * calendar.periods(i, k, old))
                .collect();
            let mut choice = old;
            let mut loss: f64 = calendar.active[i]
                .iter()
                .map(|&(k, _)| calendar.penalty(k, used[k]))
                .sum();
            let candidate_count = (hi - lo).min(47) + 1;
            for step in 0..candidate_count {
                let start = if hi - lo <= 47 {
                    lo + step
                } else {
                    match step {
                        0 => lo,
                        1 => hi,
                        _ => rng.range(lo, hi),
                    }
                };
                let trial = calendar.active[i]
                    .iter()
                    .zip(&before)
                    .map(|(&(k, q), &u)| calendar.penalty(k, u + q * calendar.periods(i, k, start)))
                    .sum();
                if trial < loss || (trial == loss && rng.next().is_multiple_of(5)) {
                    choice = start;
                    loss = trial;
                }
            }
            starts[i] = choice;
            calendar.replace(&mut used, i, Some(old), choice);
        }
        if calendar.feasible(&used) {
            return Some(starts);
        }

        // Move an activity together with any neighbors whose lags would be broken.
        let mut loss = calendar.loss(&used);
        for _ in 0..indices.len().min(100) {
            if !budget.tick() {
                return None;
            }
            let i = indices[(rng.next() % indices.len() as u64) as usize];
            let start = if (sweep % 5) == 0 {
                rng.range(bounds.lower[i], bounds.upper[i])
            } else {
                let lo = bounds.lower[i].max(starts[i].saturating_sub(12));
                let hi = bounds.upper[i].min(starts[i].saturating_add(12));
                rng.range(lo, hi)
            };
            if start == starts[i] {
                continue;
            }
            if let Some(trial) = temporal.force(&starts, bounds, i, start) {
                let mut trial_usage = used.clone();
                for (j, (&old, &new)) in starts.iter().zip(&trial).enumerate() {
                    if old != new {
                        calendar.replace(&mut trial_usage, j, Some(old), new);
                    }
                }
                let trial_loss = calendar.loss(&trial_usage);
                let draw = (rng.next() >> 11) as f64 / ((1_u64 << 53) as f64);
                let temperature = idle_sweeps.min(16) as f64 * 0.0125;
                if trial_loss <= loss
                    || (temperature > 0. && draw < ((loss - trial_loss) / temperature).exp())
                {
                    starts = trial;
                    used = trial_usage;
                    loss = trial_loss;
                    if calendar.feasible(&used) {
                        return Some(starts);
                    }
                }
            }
        }
        if loss < best_loss {
            best_loss = loss;
            best.clone_from(&starts);
            idle_sweeps = 0;
        } else {
            idle_sweeps += 1;
            if idle_sweeps % 20 == 0 {
                starts.clone_from(&best);
                used = calendar.usage(&starts);
            }
        }
    }
    None
}

// Resource lower bounds use every distinct contiguous consumption signature.
// Adjacent equal signatures can share a bound but retain all their time values.
fn enumerate(
    calendar: &Calendar<'_>,
    temporal: &Temporal<'_>,
    mut bounds: Bounds,
    budget: &mut Budget,
    group_signatures: bool,
) -> Option<Vec<i64>> {
    if !budget.tick() || !temporal.propagate(&mut bounds) {
        return None;
    }
    if calendar.feasible(&calendar.usage(&bounds.lower)) {
        return Some(bounds.lower);
    }
    let n = bounds.lower.len();
    let mut required = vec![0; calendar.p.resources.len()];
    let mut selected = None;
    let mut groups = Vec::new();
    for i in 0..n {
        let lo = bounds.lower[i];
        let hi = bounds.upper[i];
        let mut minima = vec![i128::MAX; calendar.active[i].len()];
        let mut previous = vec![0; minima.len()];
        let mut partitions: Vec<(i64, i64)> = Vec::new();
        for start in lo..=hi {
            if budget.stopped() {
                return None;
            }
            let mut same = group_signatures && !partitions.is_empty();
            for (j, &(k, q)) in calendar.active[i].iter().enumerate() {
                let usage = q * calendar.periods(i, k, start);
                same &= previous[j] == usage;
                previous[j] = usage;
                minima[j] = minima[j].min(usage);
            }
            if same {
                partitions.last_mut().unwrap().1 = start;
            } else {
                partitions.push((start, start));
            }
        }
        for (&(k, _), minimum) in calendar.active[i].iter().zip(minima) {
            required[k] += minimum;
        }
        if lo < hi && selected.is_none_or(|j| hi - lo < bounds.upper[j] - bounds.lower[j]) {
            selected = Some(i);
            groups = partitions;
        }
    }
    if !calendar.feasible(&required) {
        return None;
    }
    let i = selected?;
    // A single partition leaves this domain unchanged, so branch on its starts.
    if groups.len() == 1 {
        groups = (bounds.lower[i]..=bounds.upper[i])
            .map(|start| (start, start))
            .collect();
    }
    for (lo, hi) in groups {
        let mut child = bounds.clone();
        child.lower[i] = lo;
        child.upper[i] = hi;
        if let Some(starts) = enumerate(calendar, temporal, child, budget, group_signatures) {
            return Some(starts);
        }
        if budget.stopped() {
            break;
        }
    }
    None
}

fn choose(
    calendar: &Calendar<'_>,
    temporal: &Temporal<'_>,
    target: i64,
    horizon: i64,
    budget: &mut Budget,
    rng: &mut Random,
    sweeps: usize,
) -> Option<Vec<i64>> {
    let p = calendar.p;
    let mut bounds = Bounds::new(&p.durations, horizon, target);
    if !temporal.propagate(&mut bounds) {
        return None;
    }
    let mut candidates = Vec::new();
    for step in 0..=16 {
        if !budget.tick() {
            return None;
        }
        let starts = interpolate(&bounds, step, 16);
        let used = calendar.usage(&starts);
        if calendar.feasible(&used) {
            return Some(starts);
        }
        candidates.push((calendar.loss(&used), starts));
    }
    candidates.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    for (_, starts) in candidates.into_iter().take(2) {
        if let Some(answer) = repair(calendar, temporal, &bounds, starts, rng, budget, sweeps) {
            return Some(answer);
        }
    }
    if p.durations.len() <= 16 && horizon <= 128 {
        return enumerate(calendar, temporal, bounds, budget, true);
    }
    None
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let calendar = Calendar::new(p);
    let temporal = Temporal::new(&p.lags, p.durations.len());
    let max_lag = p
        .lags
        .iter()
        .map(|&(_, _, lag)| lag)
        .max()
        .unwrap_or(0)
        .max(0);
    // Starts above the last calendar period have zero consumption. The longest
    // simple path of positive lag increments bounds the extra time needed to
    // preserve any feasible choice of starts at or below that period.
    let last_horizon = if p.sink_deadline_only {
        let max_duration = p.durations.iter().copied().max().unwrap_or(0);
        p.deadline
            .saturating_add(max_lag.saturating_mul(p.durations.len() as i64 - 1))
            .saturating_add(max_duration)
    } else {
        p.deadline
    };
    let mut bounds = Bounds::new(&p.durations, last_horizon, p.deadline);
    if !temporal.propagate(&mut bounds) {
        return Ok(None);
    }
    let sink = p.durations.len() - 1;
    let mut rng = Random(budget.seed());
    let mut best = initial.map(|s| s.start_times.clone());
    let mut horizon = if best.as_ref().is_some_and(|starts| {
        starts
            .iter()
            .zip(&p.durations)
            .any(|(&s, &d)| s > p.deadline - d)
    }) {
        last_horizon
    } else {
        p.deadline
    };
    if best.is_none() {
        let horizons = [
            p.deadline,
            last_horizon.min(
                p.deadline
                    .saturating_add(p.deadline / 3)
                    .saturating_add(max_lag),
            ),
            last_horizon,
        ];
        for (i, &candidate_horizon) in horizons.iter().enumerate() {
            if budget.stopped() || (i > 0 && candidate_horizon == horizons[i - 1]) {
                continue;
            }
            let sweeps = if candidate_horizon == last_horizon {
                320
            } else {
                90
            };
            best = choose(
                &calendar,
                &temporal,
                p.deadline,
                candidate_horizon,
                budget,
                &mut rng,
                sweeps,
            );
            if let Some(answer) = &best {
                horizon = candidate_horizon;
                budget.record(answer[sink] as f64);
                break;
            }
        }
    }
    if let Some(answer) = &best {
        let mut hi = answer[sink];
        let mut lo = bounds.lower[sink];
        while !budget.construct_only() && lo < hi && !budget.stopped() {
            let target = lo + (hi - lo) / 2;
            let mut candidate = choose(&calendar, &temporal, target, horizon, budget, &mut rng, 48);
            if candidate.is_none() && horizon < last_horizon && !budget.stopped() {
                candidate = choose(
                    &calendar,
                    &temporal,
                    target,
                    last_horizon,
                    budget,
                    &mut rng,
                    48,
                );
                if candidate.is_some() {
                    horizon = last_horizon;
                }
            }
            if let Some(answer) = candidate {
                hi = answer[sink];
                budget.record(hi as f64);
                best = Some(answer);
            } else {
                lo = target + 1;
            }
        }
    }
    Ok(best.map(|start_times| Solution { start_times }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Problem {
        Problem {
            durations: vec![0, 2, 1, 0],
            lags: vec![(0, 1, 0), (1, 2, 1), (2, 1, -1), (2, 3, 1), (3, 0, -4)],
            deadline: 4,
            resources: vec![Resource {
                periods: vec![1, 4],
                capacity: 0,
                demands: vec![0, 1, 1, 0],
            }],
            sink_deadline_only: false,
        }
    }

    fn dense_acceptable(p: &Problem, s: &[i64]) -> bool {
        s[0] == 0
            && s[s.len() - 1] <= p.deadline
            && s.iter()
                .zip(&p.durations)
                .all(|(&start, &d)| start >= 0 && (p.sink_deadline_only || start + d <= p.deadline))
            && p.lags.iter().all(|&(i, j, lag)| s[i] + lag <= s[j])
            && p.resources.iter().all(|r| {
                let mut used = 0;
                for t in 1..=p.deadline {
                    if r.periods.contains(&t) {
                        for (i, &start) in s.iter().enumerate() {
                            if start < t && t <= start + p.durations[i] {
                                used += r.demands[i];
                            }
                        }
                    }
                }
                used <= r.capacity
            })
    }

    #[test]
    fn resource_check_and_both_searches_match_dense_optimum() {
        let p = fixture();
        validate(&p).unwrap();
        let mut optimum = p.deadline + 1;
        for a in 0..=p.deadline {
            for b in 0..=p.deadline {
                for sink in 0..=p.deadline {
                    let s = Solution {
                        start_times: vec![0, a, b, sink],
                    };
                    let accepted = dense_acceptable(&p, &s.start_times);
                    assert_eq!(check(&p, &s).is_ok(), accepted);
                    if accepted {
                        optimum = optimum.min(sink);
                    }
                }
            }
        }
        assert_eq!(optimum, 3);
        let calendar = Calendar::new(&p);
        let temporal = Temporal::new(&p.lags, p.durations.len());
        for grouped in [false, true] {
            for target in 0..=p.deadline {
                let mut budget = Budget::new(2., 10_000, 7);
                let bounds = Bounds::new(&p.durations, p.deadline, target);
                let answer = enumerate(&calendar, &temporal, bounds, &mut budget, grouped);
                assert_eq!(answer.is_some(), target >= optimum);
                if let Some(answer) = answer {
                    assert!(dense_acceptable(&p, &answer));
                }
            }
        }

        let mut budget = Budget::new(2., 10_000, 7);
        let solved = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &solved), Ok(optimum as f64));
    }

    #[test]
    fn invalid_periods_and_inconsistent_lag_cycle() {
        let mut p = fixture();
        p.resources[0].periods.insert(1, 1);
        assert!(validate(&p).is_err());
        p.resources[0].periods.remove(1);
        p.lags.push((2, 1, 0));
        validate(&p).unwrap();
        let mut budget = Budget::new(2., 10_000, 7);
        assert!(solve(&p, None, &mut budget).unwrap().is_none());
    }

    #[test]
    fn sink_only_deadline_preserves_unlinked_job_domain() {
        let mut p = Problem {
            durations: vec![0, 2, 0, 0],
            lags: vec![(0, 1, 4), (0, 3, 1)],
            deadline: 3,
            resources: vec![Resource {
                periods: vec![1, 3],
                capacity: 0,
                demands: vec![0, 3, 7, 0],
            }],
            sink_deadline_only: true,
        };
        let mut budget = Budget::new(2., 10_000, 7);
        let solved = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &solved), Ok(1.));
        assert!(dense_acceptable(&p, &solved.start_times));
        assert!(solved.start_times[1] > p.deadline);
        let mut delayed_sink = solved.clone();
        delayed_sink.start_times[3] = 4;
        assert!(check(&p, &delayed_sink).is_err());
        p.sink_deadline_only = false;
        assert!(check(&p, &solved).is_err());
    }

    #[test]
    fn sink_only_improvement_can_extend_the_search_horizon() {
        let p = Problem {
            durations: vec![0, 2, 1, 0],
            lags: vec![(2, 3, 1)],
            deadline: 3,
            resources: vec![Resource {
                periods: vec![1, 2],
                capacity: 1,
                demands: vec![0, 1, 1, 0],
            }],
            sink_deadline_only: true,
        };
        let start = Solution {
            start_times: vec![0, 1, 2, 3],
        };
        assert_eq!(check(&p, &start), Ok(3.));
        let mut budget = Budget::new(2., 10_000, 7);
        let improved = solve(&p, Some(&start), &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &improved), Ok(1.));
        assert!(dense_acceptable(&p, &improved.start_times));
    }
}
