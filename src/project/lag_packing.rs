use crate::Budget;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::{BTreeMap, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub weights: Vec<u32>,
    pub capacity: u32,
    pub horizon: u32,
    #[serde(default)]
    pub bins_per_period: Option<usize>,
    /// Node indices n and n+1 denote the fixed source and sink.
    pub arcs: Vec<Arc>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arc {
    pub from: usize,
    pub to: usize,
    pub lag: i32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub period: u32,
    pub bin: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub placements: Vec<Placement>,
}

struct Windows {
    earliest: Vec<i64>,
    latest: Vec<i64>,
    forward: Vec<Vec<(usize, i64)>>,
    backward: Vec<Vec<(usize, i64)>>,
}

fn prepare(p: &Problem) -> Result<Windows, String> {
    let n = p.weights.len();
    if n == 0 || p.horizon == 0 || p.capacity == 0 || p.bins_per_period == Some(0) {
        return Err("positive weights, capacity, horizon, and bin limit are required".into());
    }
    if p.weights.iter().any(|&w| w == 0 || w > p.capacity) {
        return Err("item weights must be positive and at most bin capacity".into());
    }
    let finish = i64::from(p.horizon) + 1;
    let mut earliest = vec![1; n + 2];
    let mut latest = vec![finish - 1; n + 2];
    earliest[n] = 0;
    latest[n] = 0;
    earliest[n + 1] = finish;
    latest[n + 1] = finish;
    let mut forward = vec![Vec::new(); n + 2];
    let mut backward = vec![Vec::new(); n + 2];
    for a in &p.arcs {
        if a.from > n + 1 || a.to > n + 1 {
            return Err("temporal arc endpoints reference an unknown node".into());
        }
        forward[a.from].push((a.to, i64::from(a.lag)));
        backward[a.to].push((a.from, -i64::from(a.lag)));
    }

    for _ in 0..n + 2 {
        let mut changed = false;
        for a in &p.arcs {
            let lower = earliest[a.from] + i64::from(a.lag);
            let upper = latest[a.to] - i64::from(a.lag);
            changed |= lower > earliest[a.to] || upper < latest[a.from];
            earliest[a.to] = earliest[a.to].max(lower);
            latest[a.from] = latest[a.from].min(upper);
            if earliest[a.to] > latest[a.to] || earliest[a.from] > latest[a.from] {
                return Err("temporal constraints have an empty window".into());
            }
        }
        if !changed {
            return Ok(Windows {
                earliest,
                latest,
                forward,
                backward,
            });
        }
    }
    Err("temporal constraints contain a positive lag cycle".into())
}

pub fn validate(p: &Problem) -> Result<(), String> {
    prepare(p).map(|_| ())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let n = p.weights.len();
    if s.placements.len() != n {
        return Err("expected one placement per item".into());
    }
    let mut loads = BTreeMap::<(u32, usize), u64>::new();
    let mut time = Vec::with_capacity(n + 2);
    for (item, a) in s.placements.iter().enumerate() {
        if a.period == 0 || a.period > p.horizon {
            return Err(format!("item {item} uses a period outside the horizon"));
        }
        if p.bins_per_period.is_some_and(|limit| a.bin >= limit) {
            return Err(format!("item {item} uses an invalid bin"));
        }
        let load = loads.entry((a.period, a.bin)).or_default();
        *load += u64::from(p.weights[item]);
        if *load > u64::from(p.capacity) {
            return Err(format!(
                "bin {} exceeds capacity in period {}",
                a.bin, a.period
            ));
        }
        time.push(i64::from(a.period));
    }
    time.extend([0, i64::from(p.horizon) + 1]);
    for a in &p.arcs {
        if time[a.from] + i64::from(a.lag) > time[a.to] {
            return Err(format!("lag {} -> {} is violated", a.from, a.to));
        }
    }
    Ok(loads.len() as f64)
}

type Score = (usize, usize, usize);

fn pack(p: &Problem, time: &[i64], order: &[usize]) -> (Solution, Score) {
    let mut placements = vec![Placement { period: 0, bin: 0 }; order.len()];
    let mut bins = BTreeMap::<u32, Vec<u32>>::new();
    for &i in order {
        let period = time[i] as u32;
        let loads = bins.entry(period).or_default();
        let weight = p.weights[i];
        let bin = loads
            .iter()
            .enumerate()
            .filter(|(_, load)| **load <= p.capacity - weight)
            .max_by_key(|&(k, load)| (*load, Reverse(k)))
            .map_or(loads.len(), |(k, _)| k);
        if bin == loads.len() {
            loads.push(0);
        }
        loads[bin] += weight;
        placements[i] = Placement { period, bin };
    }
    let mut score = (0, 0, bins.len());
    for loads in bins.values() {
        score.0 += loads
            .len()
            .saturating_sub(p.bins_per_period.unwrap_or(usize::MAX));
        score.1 += loads.len();
    }
    (Solution { placements }, score)
}

struct BinSearch<'a> {
    p: &'a Problem,
    items: &'a [usize],
    bins: Vec<u32>,
    assignment: Vec<usize>,
    end: u64,
}

impl BinSearch<'_> {
    fn place(&mut self, depth: usize, budget: &mut Budget) -> bool {
        if depth == self.items.len() {
            return true;
        }
        if budget.moves() >= self.end || !budget.tick() {
            return false;
        }
        let weight = self.p.weights[self.items[depth]];
        let mut tried = Vec::new();
        for i in 0..self.bins.len() {
            let load = self.bins[i];
            if load > self.p.capacity - weight || tried.contains(&load) {
                continue;
            }
            tried.push(load);
            self.bins[i] += weight;
            self.assignment[depth] = i;
            if self.place(depth + 1, budget) {
                return true;
            }
            self.bins[i] = load;
            if load == 0 || budget.stopped() || budget.moves() >= self.end {
                break;
            }
        }
        false
    }
}

fn tighten_bins(
    p: &Problem,
    order: &[usize],
    solution: &mut Solution,
    score: &mut Score,
    budget: &mut Budget,
) {
    let mut groups = BTreeMap::<u32, Vec<usize>>::new();
    for &i in order {
        groups
            .entry(solution.placements[i].period)
            .or_default()
            .push(i);
    }
    let limit = p.bins_per_period.unwrap_or(usize::MAX);
    for items in groups.values() {
        if !(2..=20).contains(&items.len()) || budget.stopped() {
            continue;
        }
        let volume: u64 = items.iter().map(|&i| u64::from(p.weights[i])).sum();
        let lower = volume.div_ceil(u64::from(p.capacity)) as usize;
        let old = items
            .iter()
            .map(|&i| solution.placements[i].bin + 1)
            .max()
            .unwrap();
        let end = budget.moves().saturating_add(1500);
        for count in lower..old {
            let mut search = BinSearch {
                p,
                items,
                bins: vec![0; count],
                assignment: vec![0; items.len()],
                end,
            };
            if search.place(0, budget) {
                for (&i, bin) in items.iter().zip(search.assignment) {
                    solution.placements[i].bin = bin;
                }
                score.0 -= old.saturating_sub(limit) - count.saturating_sub(limit);
                score.1 -= old - count;
                break;
            }
            if budget.stopped() || budget.moves() >= end {
                break;
            }
        }
    }
}

fn shift(w: &Windows, time: &[i64], changes: &[(usize, i64)]) -> Option<Vec<i64>> {
    let mut next = time.to_vec();
    let raise = changes.iter().all(|&(i, chosen)| chosen >= time[i]);
    let (graph, sign) = if raise {
        (&w.forward, 1)
    } else {
        (&w.backward, -1)
    };
    let mut queue = VecDeque::new();
    for &(i, chosen) in changes {
        if (chosen - time[i]) * sign < 0 || chosen < w.earliest[i] || chosen > w.latest[i] {
            return None;
        }
        if next[i] != chosen {
            next[i] = chosen;
            queue.push_back(i);
        }
    }
    while let Some(i) = queue.pop_front() {
        for &(j, lag) in &graph[i] {
            let proposed = next[i] + lag;
            if sign * (proposed - next[j]) <= 0 {
                continue;
            }
            if proposed < w.earliest[j] || proposed > w.latest[j] {
                return None;
            }
            next[j] = proposed;
            queue.push_back(j);
        }
    }
    if changes.iter().any(|&(i, chosen)| next[i] != chosen) {
        return None;
    }
    Some(next)
}

fn mixed_seed(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn periods(s: &Solution, finish: i64) -> Vec<i64> {
    s.placements
        .iter()
        .map(|a| i64::from(a.period))
        .chain([0, finish])
        .collect()
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let w = prepare(p)?;
    let n = p.weights.len();
    let finish = i64::from(p.horizon) + 1;
    let mut best = start.cloned();
    let mut best_count = best.as_ref().map_or(usize::MAX, |s| {
        s.placements
            .iter()
            .map(|a| (a.period, a.bin))
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    });
    let total: u128 = p.weights.iter().map(|&x| u128::from(x)).sum();
    let lower = total.div_ceil(u128::from(p.capacity)) as usize;
    let mut order: Vec<_> = (0..n).collect();
    order.sort_by_key(|&i| (Reverse(p.weights[i]), i));
    for pass in 0..32_u64 {
        if !budget.tick() || best_count == lower {
            break;
        }
        let mut time = match pass {
            0 => best
                .as_ref()
                .map_or_else(|| w.earliest.clone(), |s| periods(s, finish)),
            1 => w.latest.clone(),
            _ if pass % 3 == 0 => w.earliest.clone(),
            _ => best
                .as_ref()
                .map_or_else(|| w.earliest.clone(), |s| periods(s, finish)),
        };
        if pass >= 2 {
            let mut jobs: Vec<_> = (0..n).collect();
            jobs.sort_by_key(|&i| mixed_seed(budget.seed() ^ (i as u64).wrapping_add(pass << 32)));
            for &i in jobs.iter().take(n.div_ceil(3)) {
                if !budget.tick() {
                    break;
                }
                let range = (w.latest[i] - w.earliest[i] + 1) as u64;
                let proposed = w.earliest[i] + (mixed_seed(pass ^ (i as u64) << 16) % range) as i64;
                if let Some(next) = shift(&w, &time, &[(i, proposed)]) {
                    time = next;
                }
            }
        }

        let (mut current, mut score) = pack(p, &time, &order);
        loop {
            if score.0 > 0 || !budget.construct_only() {
                tighten_bins(p, &order, &mut current, &mut score, budget);
            }
            if score.0 == 0 && score.1 < best_count {
                best_count = score.1;
                budget.record(best_count as f64);
                best = Some(current.clone());
            }
            if budget.stopped()
                || best_count == lower
                || (budget.construct_only() && best.is_some())
            {
                return Ok(best);
            }
            let mut groups = BTreeMap::<(i64, usize), Vec<usize>>::new();
            for (i, a) in current.placements.iter().enumerate() {
                groups.entry((time[i], a.bin)).or_default().push(i);
            }
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_by_key(|&((t, bin), ref items)| {
                (
                    items.iter().map(|&i| u64::from(p.weights[i])).sum::<u64>(),
                    t,
                    bin,
                )
            });
            let mut active: Vec<_> = time[..n].to_vec();
            active.sort_unstable();
            active.dedup();
            let mut accepted = None;
            'groups: for ((old, _), items) in &groups {
                let mut targets = active.clone();
                if score.0 > 0 {
                    for &i in items {
                        targets.extend([w.earliest[i], w.latest[i], old - 1, old + 1]);
                    }
                    targets.sort_unstable();
                    targets.dedup();
                }
                targets.sort_by_key(|&t| ((t - old).abs(), t));
                for t in targets.into_iter().filter(|&t| t != *old) {
                    if !budget.tick() {
                        break 'groups;
                    }
                    let changes: Vec<_> = items.iter().map(|&i| (i, t)).collect();
                    if let Some(next) = shift(&w, &time, &changes) {
                        let (solution, candidate) = pack(p, &next, &order);
                        if candidate < score {
                            accepted = Some((next, solution, candidate));
                            break 'groups;
                        }
                    }
                    if items.len() == 1 {
                        continue;
                    }
                    for &i in items {
                        if !budget.tick() {
                            break 'groups;
                        }
                        if let Some(next) = shift(&w, &time, &[(i, t)]) {
                            let (solution, candidate) = pack(p, &next, &order);
                            if candidate < score {
                                accepted = Some((next, solution, candidate));
                                break 'groups;
                            }
                        }
                    }
                }
            }
            match accepted {
                Some((next, solution, candidate)) => {
                    time = next;
                    current = solution;
                    score = candidate;
                }
                None => break,
            }
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_and_reverse_lag() {
        let p = Problem {
            weights: vec![4, 3, 2],
            capacity: 6,
            horizon: 6,
            bins_per_period: Some(1),
            arcs: vec![
                Arc {
                    from: 3,
                    to: 0,
                    lag: 3,
                },
                Arc {
                    from: 0,
                    to: 1,
                    lag: 2,
                },
                Arc {
                    from: 1,
                    to: 0,
                    lag: -2,
                },
                Arc {
                    from: 1,
                    to: 4,
                    lag: 1,
                },
            ],
        };
        let mut s = solve(&p, None, &mut Budget::new(1., 1000, 9))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 2.);
        s.placements[1].period = 6;
        assert!(check(&p, &s).is_err());
        let mut bad = p;
        bad.arcs[2].lag = -1;
        assert!(validate(&bad).is_err());
    }

    #[test]
    fn repairs_a_bin_limit_after_greedy_packing() {
        let p = Problem {
            weights: vec![2, 2, 2, 3, 5, 6],
            capacity: 10,
            horizon: 1,
            bins_per_period: Some(2),
            arcs: vec![],
        };
        let s = solve(&p, None, &mut Budget::new(1., 3000, 0))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 2.);
    }
}
