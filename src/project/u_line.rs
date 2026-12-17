use crate::Budget;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
use std::collections::VecDeque;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub processing_times: Vec<u32>,
    pub stations: usize,
    pub precedence: Vec<[usize; 2]>,
    pub forward_setup_times: Vec<Vec<u32>>,
    pub backward_setup_times: Vec<Vec<u32>>,
    #[serde(default)]
    pub cycle_time_lower_bound: Option<u64>,
    #[serde(default)]
    pub cycle_time_upper_bound: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub station_sequences: Vec<Vec<usize>>,
}

struct Graph {
    pred: Vec<Vec<usize>>,
    succ: Vec<Vec<usize>>,
    order: Vec<usize>,
}

fn prepare(p: &Problem) -> Result<Graph, String> {
    let n = p.processing_times.len();
    if p.stations == 0 || p.stations > n || p.processing_times.contains(&0) {
        return Err("positive task times and one or more tasks per station are required".into());
    }
    if p.cycle_time_lower_bound
        .zip(p.cycle_time_upper_bound)
        .is_some_and(|(a, b)| a > b)
    {
        return Err("cycle time bounds are reversed".into());
    }
    for matrix in [&p.forward_setup_times, &p.backward_setup_times] {
        if matrix.len() != n || matrix.iter().any(|row| row.len() != n) {
            return Err("setup matrices must be square with a row per task".into());
        }
    }
    let mut pred = vec![vec![]; n];
    let mut succ = vec![vec![]; n];
    for &[i, j] in &p.precedence {
        if i >= n || j >= n || i == j {
            return Err("precedence references an invalid task".into());
        }
        pred[j].push(i);
        succ[i].push(j);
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
    Ok(Graph { pred, succ, order })
}

pub fn validate(p: &Problem) -> Result<(), String> {
    prepare(p).map(|_| ())
}

fn station_time(p: &Problem, station: &[usize]) -> u64 {
    let processing: u64 = station
        .iter()
        .map(|&i| u64::from(p.processing_times[i]))
        .sum();
    let setup: u64 = station
        .windows(2)
        .map(|pair| u64::from(p.forward_setup_times[pair[0]][pair[1]]))
        .sum();
    processing + setup + u64::from(p.backward_setup_times[*station.last().unwrap()][station[0]])
}

fn score(p: &Problem, s: &Solution) -> (u64, u128) {
    let times = s.station_sequences.iter().map(|seq| station_time(p, seq));
    times.fold((0, 0), |(peak, sum), t| {
        (peak.max(t), sum.saturating_add(u128::from(t).pow(2)))
    })
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.station_sequences.len() != p.stations {
        return Err("expected one sequence per station".into());
    }
    let mut place = vec![None; p.processing_times.len()];
    for (k, seq) in s.station_sequences.iter().enumerate() {
        if seq.is_empty() {
            return Err(format!("station {k} is empty"));
        }
        for (pos, &i) in seq.iter().enumerate() {
            let slot = place
                .get_mut(i)
                .ok_or_else(|| format!("unknown task {i}"))?;
            if slot.replace((k, pos)).is_some() {
                return Err(format!("task {i} occurs more than once"));
            }
        }
    }
    if place.contains(&None) {
        return Err("solution is missing at least one task".into());
    }
    for &[i, j] in &p.precedence {
        if place[i] >= place[j] {
            return Err(format!("precedence {i} -> {j} is violated"));
        }
    }
    let peak = score(p, s).0;
    if p.cycle_time_lower_bound.is_some_and(|bound| peak < bound)
        || p.cycle_time_upper_bound.is_some_and(|bound| peak > bound)
    {
        return Err("recomputed cycle time is outside its bounds".into());
    }
    Ok(peak as f64)
}

#[derive(Clone, Copy)]
struct Split {
    score: (u64, u128),
    start: usize,
    attained: usize,
}

#[derive(Default)]
struct PartitionScratch {
    prefix: Vec<u64>,
    states: Vec<[Split; 2]>,
}

// A linear extension remains feasible under any cut into consecutive, nonempty stations.
fn partition(
    p: &Problem,
    order: &[usize],
    upper: u64,
    budget: &Budget,
    scratch: &mut PartitionScratch,
) -> Option<Solution> {
    let n = order.len();
    let lower = p.cycle_time_lower_bound.unwrap_or(0);
    if upper < lower {
        return None;
    }
    let PartitionScratch { prefix, states } = scratch;
    prefix.resize(n + 1, 0);
    for (i, &task) in order.iter().enumerate() {
        let setup = if i == 0 {
            0
        } else {
            p.forward_setup_times[order[i - 1]][task]
        };
        prefix[i + 1] = prefix[i] + u64::from(setup) + u64::from(p.processing_times[task]);
    }
    let absent = Split {
        score: (u64::MAX, u128::MAX),
        start: 0,
        attained: 0,
    };
    let empty = Split {
        score: (0, 0),
        start: 0,
        attained: 0,
    };
    let width = n + 1;
    states.clear();
    states.resize(width * (p.stations + 1), [absent; 2]);
    states[0][usize::from(lower == 0)] = empty;
    for k in 0..p.stations {
        if budget.remaining() == 0.0 {
            return None;
        }
        let final_layer = k + 1 == p.stations;
        let last = n - (p.stations - k - 1);
        let (current, next) = states.split_at_mut((k + 1) * width);
        let current = &current[k * width..];
        for i in k..last {
            let prev = current[i];
            if prev.iter().all(|s| s.score == absent.score) {
                continue;
            }
            let first = order[i];
            let base = prefix[i]
                + if i == 0 {
                    0
                } else {
                    u64::from(p.forward_setup_times[order[i - 1]][first])
                };
            for end in i + 1..=last {
                let within = prefix[end] - base;
                if within > upper {
                    break;
                }
                if final_layer && end < n {
                    continue;
                }
                let time = within + u64::from(p.backward_setup_times[order[end - 1]][first]);
                if time > upper {
                    continue;
                }
                for (attained, prior) in prev.iter().enumerate() {
                    if prior.score == absent.score {
                        continue;
                    }
                    let new = 1.min(attained + usize::from(time >= lower));
                    let score = (
                        prior.score.0.max(time),
                        prior.score.1.saturating_add(u128::from(time).pow(2)),
                    );
                    if score < next[end][new].score {
                        next[end][new] = Split {
                            score,
                            start: i,
                            attained,
                        };
                    }
                }
            }
        }
    }
    if states[p.stations * width + n][1].score == absent.score {
        return None;
    }
    let mut end = n;
    let mut attained = 1;
    let mut station_sequences = Vec::with_capacity(p.stations);
    for k in (1..=p.stations).rev() {
        let split = states[k * width + end][attained];
        station_sequences.push(order[split.start..end].to_vec());
        end = split.start;
        attained = split.attained;
    }
    station_sequences.reverse();
    Some(Solution { station_sequences })
}

fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn extension(p: &Problem, g: &Graph, seed: u64, rule: usize) -> Vec<usize> {
    if rule == 0 {
        return g.order.clone();
    }
    let mut tail: Vec<_> = p.processing_times.iter().map(|&t| u64::from(t)).collect();
    for &i in g.order.iter().rev() {
        tail[i] += g.succ[i].iter().map(|&j| tail[j]).max().unwrap_or(0);
    }
    let n = p.processing_times.len();
    let mut degrees: Vec<_> = g.pred.iter().map(Vec::len).collect();
    let mut ready: Vec<_> = (0..n).filter(|&i| degrees[i] == 0).collect();
    let mut order = Vec::with_capacity(n);
    while !ready.is_empty() {
        let (k, _) = ready
            .iter()
            .enumerate()
            .min_by_key(|&(_, &i)| {
                let randomness = mix(seed ^ (i as u64));
                let priority = match rule % 5 {
                    0 => tail[i].saturating_mul(1 + randomness % 32),
                    1 => randomness,
                    2 => tail[i],
                    3 => u64::from(p.processing_times[i]).saturating_mul(1 + randomness % 16),
                    _ => {
                        let setup = order
                            .last()
                            .map_or(0, |&j: &usize| p.forward_setup_times[j][i]);
                        (u64::MAX - u64::from(setup) * (1 << 32)) - randomness % (1 << 32)
                    }
                };
                (Reverse(priority), randomness, i)
            })
            .unwrap();
        let i = ready.swap_remove(k);
        order.push(i);
        for &j in &g.succ[i] {
            degrees[j] -= 1;
            if degrees[j] == 0 {
                ready.push(j);
            }
        }
    }
    order
}

fn relocate(g: &Graph, order: &mut Vec<usize>, seed: u64) {
    let n = order.len();
    let old = (mix(seed) % n as u64) as usize;
    let task = order[old];
    let mut positions = vec![0; n];
    for (i, &j) in order.iter().enumerate() {
        positions[j] = i - usize::from(i > old);
    }
    let lo = g.pred[task]
        .iter()
        .map(|&j| positions[j] + 1)
        .max()
        .unwrap_or(0);
    let hi = g.succ[task]
        .iter()
        .map(|&j| positions[j])
        .min()
        .unwrap_or(n - 1);
    let offset = mix(seed.wrapping_add(1)) % (hi - lo + 1) as u64;
    order.remove(old);
    order.insert(lo + offset as usize, task);
}

fn polish_station(p: &Problem, g: &Graph, sequence: &mut Vec<usize>, budget: &mut Budget) {
    let n = sequence.len();
    if !(2..=10).contains(&n) {
        return;
    }
    let pred: Vec<_> = sequence
        .iter()
        .map(|&task| {
            sequence
                .iter()
                .enumerate()
                .filter(|&(_, i)| g.pred[task].contains(i))
                .fold(0, |mask, (i, _)| mask | (1 << i))
        })
        .collect();
    let all = (1 << n) - 1;
    let mut best = sequence.clone();
    let mut best_cost = station_time(p, sequence);
    let processing: u64 = sequence
        .iter()
        .map(|&i| u64::from(p.processing_times[i]))
        .sum();
    for first in 0..n {
        if pred[first] != 0 {
            continue;
        }
        let mut dp = vec![(u64::MAX, usize::MAX); (all + 1) * n];
        dp[(1 << first) * n + first].0 = 0;
        for mask in 1..=all {
            if mask & (1 << first) == 0 {
                continue;
            }
            if !budget.tick() {
                *sequence = best;
                return;
            }
            for last in 0..n {
                let value = dp[mask * n + last].0;
                if value == u64::MAX {
                    continue;
                }
                if mask == all {
                    let cost = processing
                        + value
                        + u64::from(p.backward_setup_times[sequence[last]][sequence[first]]);
                    if cost < best_cost {
                        let mut remaining = all;
                        let mut at = last;
                        for slot in best.iter_mut().rev() {
                            *slot = sequence[at];
                            let prior = dp[remaining * n + at].1;
                            remaining ^= 1 << at;
                            at = prior;
                        }
                        best_cost = cost;
                    }
                }
                for next in 0..n {
                    if mask & (1 << next) != 0 || pred[next] & !mask != 0 {
                        continue;
                    }
                    let new = (mask | (1 << next)) * n + next;
                    let value =
                        value + u64::from(p.forward_setup_times[sequence[last]][sequence[next]]);
                    if value < dp[new].0 {
                        dp[new] = (value, last);
                    }
                }
            }
        }
    }
    *sequence = best;
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let g = prepare(p)?;
    let n = p.processing_times.len();
    let total: u64 = p.processing_times.iter().map(|&t| u64::from(t)).sum();
    let floor = total
        .div_ceil(p.stations as u64)
        .max(u64::from(*p.processing_times.iter().max().unwrap()))
        .max(p.cycle_time_lower_bound.unwrap_or(0));
    let upper = p.cycle_time_upper_bound.unwrap_or(u64::MAX);
    if floor > upper {
        return Ok(None);
    }
    let mut best = initial.cloned();
    let mut best_score = best.as_ref().map_or((u64::MAX, u128::MAX), |s| score(p, s));
    let mut order = best
        .as_ref()
        .map_or_else(|| g.order.clone(), |s| s.station_sequences.concat());
    let mut walk = best_score;
    let mut scratch = PartitionScratch::default();
    for attempt in 0..200_000_usize {
        if best_score.0 == floor || (budget.construct_only() && best.is_some()) || !budget.tick() {
            break;
        }
        let seed = budget
            .seed()
            .wrapping_add((attempt as u64).wrapping_mul(0x9e3779b97f4a7c15));
        let restart = attempt % (n + 1) == 0;
        let candidate_order = if restart {
            extension(p, &g, seed, attempt / (n + 1))
        } else {
            let mut sequence = order.clone();
            relocate(&g, &mut sequence, seed);
            if sequence == order {
                continue;
            }
            sequence
        };
        let limit = if restart {
            upper.min(best_score.0.saturating_add(best_score.0 / 8))
        } else {
            upper.min(walk.0)
        };
        let Some(mut s) = partition(p, &candidate_order, limit, budget, &mut scratch) else {
            continue;
        };
        let mut value = score(p, &s);
        if value < best_score {
            budget.record(value.0 as f64);
            best = Some(s.clone());
            best_score = value;
            if !budget.construct_only() && value.0 > floor {
                for station in &mut s.station_sequences {
                    polish_station(p, &g, station, budget);
                }
                let polished = score(p, &s);
                if polished.0 >= p.cycle_time_lower_bound.unwrap_or(0) && polished < value {
                    value = polished;
                    budget.record(value.0 as f64);
                    best = Some(s.clone());
                    best_score = value;
                }
            }
        }
        if restart || value <= walk {
            order = if score(p, &s) == value {
                s.station_sequences.concat()
            } else {
                candidate_order
            };
            walk = value;
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_reinitializes_attainment_states_and_reconstructs_stations() {
        let mut p = Problem {
            processing_times: vec![2, 1, 4, 2, 3],
            stations: 3,
            precedence: vec![],
            forward_setup_times: (0..5)
                .map(|i| (0..5).map(|j| (i + 2 * j) % 5).collect())
                .collect(),
            backward_setup_times: (0..5)
                .map(|i| (0..5).map(|j| (2 * i + 3 * j) % 7).collect())
                .collect(),
            cycle_time_lower_bound: None,
            cycle_time_upper_bound: None,
        };
        let order = [0, 1, 2, 3, 4];
        let budget = Budget::new(1., 100, 41);
        let mut scratch = PartitionScratch::default();
        for (lower, upper) in [(3, 16), (12, 18), (17, 18), (0, 6), (5, 16)] {
            p.cycle_time_lower_bound = Some(lower);
            let expected = (1..order.len())
                .flat_map(|a| (a + 1..order.len()).map(move |b| (a, b)))
                .map(|(a, b)| Solution {
                    station_sequences: vec![
                        order[..a].to_vec(),
                        order[a..b].to_vec(),
                        order[b..].to_vec(),
                    ],
                })
                .map(|witness| score(&p, &witness))
                .filter(|&(peak, _)| lower <= peak && peak <= upper)
                .min();
            let actual = partition(&p, &order, upper, &budget, &mut scratch);
            assert_eq!(actual.map(|witness| score(&p, &witness)), expected);
        }
    }

    #[test]
    fn directed_internal_and_return_setup() {
        let p = Problem {
            processing_times: vec![3, 4, 5, 4],
            stations: 2,
            precedence: vec![[0, 1], [1, 2]],
            forward_setup_times: vec![vec![0; 4]; 4],
            backward_setup_times: vec![
                vec![0, 2, 9, 9],
                vec![3, 0, 9, 9],
                vec![9, 9, 0, 1],
                vec![9, 9, 1, 0],
            ],
            cycle_time_lower_bound: None,
            cycle_time_upper_bound: Some(10),
        };
        let mut s = solve(&p, None, &mut Budget::new(1., 1000, 0))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 10.);
        s.station_sequences[0] = vec![1, 0];
        assert!(check(&p, &s).is_err());
        let mut bad = p;
        bad.forward_setup_times.pop();
        assert!(validate(&bad).is_err());
    }
}
