use super::calendar_project::{
    check_times, interpolate, validate_times, Bounds, Lag, Random, Temporal,
};
use crate::Budget;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub durations: Vec<i64>,
    pub demands: Vec<Vec<u64>>,
    pub lags: Vec<Lag>,
    pub deadline: i64,
    pub costs: Vec<u64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub start_times: Vec<i64>,
    pub provision: Vec<u64>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    validate_times(&p.durations, &p.lags, p.deadline)?;
    if p.demands.len() != p.durations.len()
        || p.demands.iter().any(|row| row.len() != p.costs.len())
    {
        return Err("provide one resource demand per activity and cost".into());
    }
    aggregate_demand(p).ok_or("resource demand exceeds supported arithmetic range")?;
    Ok(())
}

fn aggregate_demand(p: &Problem) -> Option<Vec<u64>> {
    let mut sums = vec![0_u64; p.costs.len()];
    for (&duration, row) in p.durations.iter().zip(&p.demands) {
        if duration == 0 {
            continue;
        }
        for (total, &q) in sums.iter_mut().zip(row) {
            *total = total.checked_add(q)?;
        }
    }
    Some(sums)
}

fn objective(p: &Problem, provision: &[u64]) -> Option<u128> {
    provision
        .iter()
        .zip(&p.costs)
        .try_fold(0_u128, |cost, (&q, &c)| {
            cost.checked_add(u128::from(q) * u128::from(c))
        })
}

fn peaks(p: &Problem, starts: &[i64]) -> Vec<u64> {
    let mut events = Vec::new();
    for (i, (&start, &duration)) in starts.iter().zip(&p.durations).enumerate() {
        if duration > 0 {
            events.push((start, true, i));
            events.push((start + duration, false, i));
        }
    }
    // At a shared boundary, remove finished activities before adding arrivals.
    events.sort_unstable();
    let mut current = vec![0; p.costs.len()];
    let mut peak = current.clone();
    for (_, enters, i) in events {
        for ((u, best), &q) in current.iter_mut().zip(&mut peak).zip(&p.demands[i]) {
            if enters {
                *u += q;
                *best = (*best).max(*u);
            } else {
                *u -= q;
            }
        }
    }
    peak
}

pub fn check(p: &Problem, solution: &Solution) -> Result<f64, String> {
    check_times(&p.durations, &p.lags, p.deadline, &solution.start_times)?;
    if solution.provision.len() != p.costs.len() {
        return Err("provide one provision amount per resource".into());
    }
    for (k, (required, &provision)) in peaks(p, &solution.start_times)
        .into_iter()
        .zip(&solution.provision)
        .enumerate()
    {
        if required > provision {
            return Err(format!(
                "resource {k} provision is below actual peak demand"
            ));
        }
    }
    objective(p, &solution.provision)
        .map(|cost| cost as f64)
        .ok_or_else(|| "provision cost exceeds supported arithmetic range".into())
}

struct Profile {
    loads: Vec<Vec<u64>>,
    horizon: usize,
    scales: Vec<f64>,
    blocks: Option<(usize, Vec<Vec<u64>>)>,
}

impl Profile {
    fn new(p: &Problem, starts: &[i64], horizon: usize, scales: &[f64]) -> Self {
        let mut profile = Self {
            loads: vec![vec![0; horizon]; p.costs.len()],
            horizon,
            scales: scales.to_vec(),
            blocks: (horizon >= 512).then(|| {
                const BLOCK_WIDTH: usize = 64;
                (
                    BLOCK_WIDTH,
                    vec![vec![0; horizon.div_ceil(BLOCK_WIDTH)]; p.costs.len()],
                )
            }),
        };
        for (i, &start) in starts.iter().enumerate() {
            profile.shift(p, i, start, true);
        }
        profile
    }

    fn shift(&mut self, p: &Problem, i: usize, start: i64, add: bool) {
        let span = start as usize..(start + p.durations[i]) as usize;
        for (k, (load, &q)) in self.loads.iter_mut().zip(&p.demands[i]).enumerate() {
            if q != 0 {
                for u in &mut load[span.clone()] {
                    if add {
                        *u += q;
                    } else {
                        *u -= q;
                    }
                }
                if let Some((width, summary)) = self.blocks.as_mut().filter(|_| !span.is_empty()) {
                    let width = *width;
                    let (low, high) = (span.start / width, (span.end - 1) / width);
                    for (block, peak) in summary[k].iter_mut().enumerate().take(high + 1).skip(low)
                    {
                        let first = block * width;
                        let end = (first + width).min(load.len());
                        // A full block changes uniformly. A partial removal can
                        // expose a peak anywhere in the block.
                        if span.start <= first && end <= span.end {
                            if add {
                                *peak += q;
                            } else {
                                *peak -= q;
                            }
                        } else if add {
                            let changed = &load[first.max(span.start)..end.min(span.end)];
                            *peak = (*peak).max(changed.iter().copied().max().unwrap());
                        } else {
                            *peak = load[first..end].iter().copied().max().unwrap();
                        }
                    }
                }
            }
        }
    }

    fn peaks(&self) -> Vec<u64> {
        let rows = self
            .blocks
            .as_ref()
            .map_or(&self.loads, |(_, blocks)| blocks);
        rows.iter()
            .map(|load| load.iter().copied().max().unwrap_or(0))
            .collect()
    }

    fn key(&self, p: &Problem, i: usize, base: &[u64], start: i64) -> (u128, f64) {
        let span = start as usize..(start + p.durations[i]) as usize;
        let mut cost = 0_u128;
        let mut crowding = 0.;
        for (k, (&cap, &q)) in base.iter().zip(&p.demands[i]).enumerate() {
            let (peak, overlap) = if span.is_empty() || q == 0 {
                (cap, 0.)
            } else {
                let (mut maximum, mut overlap) = (0_u64, 0.);
                for &u in &self.loads[k][span.clone()] {
                    maximum = maximum.max(u);
                    overlap += u as f64;
                }
                (cap.max(maximum + q), overlap)
            };
            cost = cost.saturating_add(u128::from(peak) * u128::from(p.costs[k]));
            crowding += self.scales[k] * q as f64 * overlap;
        }
        (cost, crowding)
    }
}

fn better(p: &Problem, starts: &[i64], best: &mut Option<Solution>, budget: &mut Budget) -> bool {
    let provision = peaks(p, starts);
    let Some(cost) = objective(p, &provision) else {
        return false;
    };
    if best
        .as_ref()
        .and_then(|s| objective(p, &s.provision))
        .is_none_or(|value| cost < value)
    {
        budget.record(cost as f64);
        *best = Some(Solution {
            start_times: starts.to_vec(),
            provision,
        });
        return true;
    }
    false
}

fn sweep(
    p: &Problem,
    temporal: &Temporal<'_>,
    bounds: &Bounds,
    starts: &mut [i64],
    profile: &mut Profile,
    rng: &mut Random,
    budget: &mut Budget,
) -> bool {
    let mut order: Vec<_> = (1..p.durations.len()).collect();
    rng.shuffle(&mut order);
    let mut changed = false;
    for i in order {
        if !budget.tick() {
            break;
        }
        let (lo, hi) = temporal.window(starts, bounds, i);
        if lo == hi || p.durations[i] == 0 {
            continue;
        }
        let previous = starts[i];
        profile.shift(p, i, previous, false);
        let base = profile.peaks();
        let mut key = profile.key(p, i, &base, previous);
        let count = (hi - lo).min(127) + 1;
        for step in 0..count {
            let start = if hi - lo <= 127 {
                lo + step
            } else {
                match step {
                    0 => lo,
                    1 => hi,
                    _ => rng.range(lo, hi),
                }
            };
            let score = profile.key(p, i, &base, start);
            if score < key {
                starts[i] = start;
                key = score;
            }
        }
        profile.shift(p, i, starts[i], true);
        changed |= starts[i] != previous;
    }
    changed
}

fn test_provision(
    p: &Problem,
    temporal: &Temporal<'_>,
    mut bounds: Bounds,
    capacities: &[u64],
    budget: &mut Budget,
) -> Option<Vec<i64>> {
    if !budget.tick() || !temporal.propagate(&mut bounds) {
        return None;
    }
    if peaks(p, &bounds.lower)
        .iter()
        .zip(capacities)
        .all(|(u, cap)| u <= cap)
    {
        return Some(bounds.lower);
    }
    let mut mandatory = vec![vec![0_u64; p.deadline as usize]; p.costs.len()];
    let mut next = None;
    for (i, &duration) in p.durations.iter().enumerate() {
        let lo = bounds.lower[i];
        let hi = bounds.upper[i];
        for (k, load) in mandatory.iter_mut().enumerate() {
            if hi < lo + duration {
                for u in &mut load[hi as usize..(lo + duration) as usize] {
                    *u += p.demands[i][k];
                    if *u > capacities[k] {
                        return None;
                    }
                }
            }
        }
        if lo < hi && next.is_none_or(|j| hi - lo < bounds.upper[j] - bounds.lower[j]) {
            next = Some(i);
        }
    }
    let i = next?;
    for start in bounds.lower[i]..=bounds.upper[i] {
        let mut child = bounds.clone();
        child.lower[i] = start;
        child.upper[i] = start;
        if let Some(answer) = test_provision(p, temporal, child, capacities, budget) {
            return Some(answer);
        }
        if budget.stopped() {
            break;
        }
    }
    None
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let temporal = Temporal::new(&p.lags, p.durations.len());
    let mut bounds = Bounds::new(&p.durations, p.deadline, p.deadline);
    if !temporal.propagate(&mut bounds) {
        return Ok(None);
    }
    let mut rng = Random(budget.seed());
    let mut best = None;
    if let Some(s) = initial {
        better(p, &s.start_times, &mut best, budget);
    }
    for step in [0, 8, 4, 6, 2, 7, 3, 5, 1] {
        if !budget.tick() {
            break;
        }
        better(p, &interpolate(&bounds, step, 8), &mut best, budget);
        if budget.construct_only() {
            return Ok(best);
        }
    }
    let Some(horizon) = usize::try_from(p.deadline)
        .ok()
        .filter(|&h| h.saturating_mul(p.costs.len().max(1)) <= 2_000_000)
    else {
        return Ok(best);
    };
    let mut scales = vec![0.; p.costs.len()];
    for (scale, (&q, &cost)) in scales
        .iter_mut()
        .zip(aggregate_demand(p).unwrap().iter().zip(&p.costs))
    {
        *scale = cost as f64 / (q.max(1) as f64).powi(2);
    }
    let mut starts = best
        .as_ref()
        .map_or_else(|| bounds.lower.clone(), |s| s.start_times.clone());
    let mut profile = Profile::new(p, &starts, horizon, &scales);
    for cycle in 0..160 {
        if budget.stopped() {
            break;
        }
        let changed = sweep(
            p,
            &temporal,
            &bounds,
            &mut starts,
            &mut profile,
            &mut rng,
            budget,
        );
        better(p, &starts, &mut best, budget);
        if !changed || cycle % 12 == 11 {
            if p.durations.len() <= 16 && p.deadline <= 128 {
                if let Some(s) = &best {
                    let mut caps = s.provision.clone();
                    let k = cycle % caps.len().max(1);
                    if !caps.is_empty() && caps[k] > 0 && p.costs[k] > 0 {
                        caps[k] -= 1;
                        if let Some(candidate) =
                            test_provision(p, &temporal, bounds.clone(), &caps, budget)
                        {
                            better(p, &candidate, &mut best, budget);
                        }
                    }
                }
            }
            let step = (rng.next() % 17) as i64;
            starts = interpolate(&bounds, step, 16);
            if cycle % 4 != 0 {
                if let Some(s) = &best {
                    starts.clone_from(&s.start_times);
                    for _ in 0..(p.durations.len() / 15).max(1) {
                        let i = (rng.next() % starts.len() as u64) as usize;
                        let step = rng.range(bounds.lower[i], bounds.upper[i]);
                        if let Some(trial) = temporal.force(&starts, &bounds, i, step) {
                            starts = trial;
                        }
                    }
                }
            }
            profile = Profile::new(p, &starts, profile.horizon, &scales);
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Problem {
        Problem {
            durations: vec![0, 2, 2, 0],
            demands: vec![vec![0, 0], vec![3, 2], vec![2, 1], vec![0, 0]],
            lags: vec![(0, 1, 0), (0, 2, 0), (1, 3, 2), (2, 3, 2)],
            deadline: 4,
            costs: vec![7, 3],
        }
    }

    #[test]
    fn sparse_peaks_match_dense_renewable_walk() {
        let p = fixture();
        for a in 0..=2 {
            for b in 0..=2 {
                let starts = vec![0, a, b, a.max(b) + 2];
                let expected: Vec<_> = (0..p.costs.len())
                    .map(|k| {
                        (0..p.deadline)
                            .map(|t| {
                                starts
                                    .iter()
                                    .enumerate()
                                    .filter(|&(i, &start)| start <= t && t < start + p.durations[i])
                                    .map(|(i, _)| p.demands[i][k])
                                    .sum::<u64>()
                            })
                            .max()
                            .unwrap()
                    })
                    .collect();
                assert_eq!(peaks(&p, &starts), expected);
            }
        }
    }

    #[test]
    fn profile_blocks_match_sparse_peaks_after_moves() {
        let mut p = fixture();
        p.deadline = 517;
        p.durations[1] = 130;
        p.durations[2] = 66;
        p.demands[1] = vec![5, 0];
        p.demands[2] = vec![5, 0];
        let mut starts = vec![0, 61, 110, 517];
        let mut profile = Profile::new(&p, &starts, p.deadline as usize, &[1., 1.]);
        assert_eq!(profile.peaks(), vec![10, 0]);
        for (task, target) in [(1, 387), (2, 0), (1, 64), (2, 95), (1, 240)] {
            let mut without = p.clone();
            without.durations[task] = 0;
            profile.shift(&p, task, starts[task], false);
            assert_eq!(profile.peaks(), peaks(&without, &starts));
            starts[task] = target;
            profile.shift(&p, task, target, true);
            assert_eq!(profile.peaks(), peaks(&p, &starts));
        }
    }

    #[test]
    fn fixed_provision_cost_includes_one_period_peaks() {
        let p = fixture();
        let short = Solution {
            start_times: vec![0, 0, 1, 3],
            provision: vec![5, 3],
        };
        let long = Solution {
            start_times: vec![0, 0, 2, 4],
            provision: vec![3, 2],
        };
        assert_eq!(check(&p, &short), Ok(44.));
        assert_eq!(check(&p, &long), Ok(27.));
        let mut under = short;
        under.provision[0] -= 1;
        assert!(check(&p, &under).is_err());
        let mut budget = Budget::new(2., 10_000, 7);
        let solved = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &solved), Ok(27.));
        let mut invalid = p;
        invalid.lags.push((3, 4, 0));
        assert!(validate(&invalid).is_err());
    }
}
