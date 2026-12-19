use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "cyclic-berth-search")]
mod search;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub crane_capacity: Vec<usize>,
    pub loading_distances: Vec<Vec<f64>>,
    pub unloading_distances: Vec<f64>,
    pub transport_weight: f64,
    pub vessels: Vec<Vessel>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Vessel {
    pub feasible_window: [usize; 2],
    pub expected_window: [usize; 2],
    pub time_weight: f64,
    pub loading: f64,
    pub unloading: f64,
    pub yard_blocks: usize,
    pub profiles: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub placements: Vec<Placement>,
    pub yard: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub berth: usize,
    pub start: usize,
    pub profile: usize,
}

fn nonnegative(x: f64) -> bool {
    x.is_finite() && x >= 0.
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let horizon = p.crane_capacity.len();
    let berths = p.unloading_distances.len();
    if horizon == 0 || horizon > usize::MAX / 2 || berths == 0 || p.vessels.is_empty() {
        return Err("invalid period, berth or vessel count".into());
    }
    if !nonnegative(p.transport_weight)
        || p.unloading_distances.iter().any(|&d| !nonnegative(d))
        || p.loading_distances
            .iter()
            .any(|row| row.len() != berths || row.iter().any(|&d| !nonnegative(d)))
    {
        return Err("invalid transport weights or distance dimensions".into());
    }
    let mut total_blocks = 0_usize;
    for v in &p.vessels {
        total_blocks = total_blocks
            .checked_add(v.yard_blocks)
            .ok_or("yard count overflow")?;
        if v.feasible_window[0] >= v.feasible_window[1]
            || v.feasible_window[0] >= horizon
            || v.feasible_window[1] > 2 * horizon
            || v.expected_window[0] >= v.expected_window[1]
            || !nonnegative(v.time_weight)
            || !nonnegative(v.loading)
            || !nonnegative(v.unloading)
            || v.profiles.is_empty()
            || v.profiles.iter().any(|c| c.is_empty() || c.len() > horizon)
            || (v.loading > 0. && v.yard_blocks == 0)
        {
            return Err("invalid vessel windows, profiles or yard blocks".into());
        }
    }
    if total_blocks > p.loading_distances.len() {
        return Err("insufficient yard blocks".into());
    }
    Ok(())
}

fn timing(v: &Vessel, start: usize, end: usize) -> f64 {
    v.time_weight
        * (v.expected_window[0].saturating_sub(start) as f64
            + end.saturating_sub(v.expected_window[1]) as f64)
}

fn unloading(p: &Problem, v: &Vessel, berth: usize) -> f64 {
    p.transport_weight * p.unloading_distances[berth] * v.unloading
}

fn loading(p: &Problem, v: &Vessel, berth: usize, block: usize) -> f64 {
    p.transport_weight * p.loading_distances[block][berth] * v.loading / v.yard_blocks as f64
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.placements.len() != p.vessels.len() || s.yard.len() != p.vessels.len() {
        return Err("expected one berth placement and yard reservation for every vessel".into());
    }
    let horizon = p.crane_capacity.len();
    let mut intervals = vec![Vec::new(); p.unloading_distances.len()];
    let mut crane = vec![0_u128; horizon];
    let mut used_yard = vec![false; p.loading_distances.len()];
    let mut objective = 0.;
    for ((v, a), blocks) in p.vessels.iter().zip(&s.placements).zip(&s.yard) {
        let profile = v.profiles.get(a.profile).ok_or("unknown profile")?;
        let at_berth = intervals.get_mut(a.berth).ok_or("unknown berth")?;
        if a.start >= horizon || a.start < v.feasible_window[0] {
            return Err("start outside period or vessel window".into());
        }
        let end = a.start + profile.len();
        if end > v.feasible_window[1] || blocks.len() != v.yard_blocks {
            return Err("completion outside vessel window or wrong reservation count".into());
        }
        at_berth.push((a.start, end));
        for (offset, &usage) in profile.iter().enumerate() {
            let t = (a.start + offset) % horizon;
            crane[t] += usage as u128;
            if crane[t] > p.crane_capacity[t] as u128 {
                return Err("cyclic crane capacity exceeded".into());
            }
        }
        objective += timing(v, a.start, end) + unloading(p, v, a.berth);
        for &block in blocks {
            let used = used_yard.get_mut(block).ok_or("unknown yard block")?;
            if std::mem::replace(used, true) {
                return Err("yard block reserved more than once".into());
            }
            objective += loading(p, v, a.berth, block);
        }
    }
    for at_berth in &mut intervals {
        at_berth.sort_unstable();
        if at_berth.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err("vessels overlap at a berth".into());
        }
        if let Some((first, last)) = at_berth.first().zip(at_berth.last()) {
            if last.1 - first.0 > horizon {
                return Err("vessels overlap at a berth across the period boundary".into());
            }
        }
    }
    Ok(objective)
}

struct Resources {
    crane: Vec<usize>,
    berth: Vec<Vec<(usize, usize)>>,
}

impl Resources {
    fn new(p: &Problem) -> Self {
        Self {
            crane: vec![0; p.crane_capacity.len()],
            berth: vec![Vec::new(); p.unloading_distances.len()],
        }
    }

    fn insert(&mut self, p: &Problem, i: usize, a: Placement) {
        let profile = &p.vessels[i].profiles[a.profile];
        let horizon = self.crane.len();
        self.berth[a.berth].push((a.start, a.start + profile.len()));
        for (offset, &amount) in profile.iter().enumerate() {
            self.crane[(a.start + offset) % horizon] += amount;
        }
    }

    fn remove_last(&mut self, p: &Problem, i: usize, a: Placement) {
        let profile = &p.vessels[i].profiles[a.profile];
        let horizon = self.crane.len();
        self.berth[a.berth].pop();
        for (offset, &usage) in profile.iter().enumerate() {
            self.crane[(a.start + offset) % horizon] -= usage;
        }
    }

    fn fits(&self, p: &Problem, i: usize, a: Placement) -> bool {
        let profile = &p.vessels[i].profiles[a.profile];
        let horizon = self.crane.len();
        let end = a.start + profile.len();
        self.berth[a.berth].iter().all(|&(lo, hi)| {
            (hi <= a.start || end <= lo) && end.max(hi) - a.start.min(lo) <= horizon
        }) && profile.iter().enumerate().all(|(offset, &usage)| {
            let t = (a.start + offset) % horizon;
            usage <= p.crane_capacity[t] - self.crane[t]
        })
    }

    fn choose(
        &self,
        p: &Problem,
        i: usize,
        transport: &[f64],
        congestion: f64,
        noise: &mut u64,
    ) -> Option<Placement> {
        let v = &p.vessels[i];
        let horizon = p.crane_capacity.len();
        let mut best = None;
        let mut best_score = f64::INFINITY;
        for (profile, load) in v.profiles.iter().enumerate() {
            for start in v.feasible_window[0]..v.feasible_window[1].min(horizon) {
                let end = start + load.len();
                if end > v.feasible_window[1] {
                    continue;
                }
                let mut pressure = 0.;
                let fits = load.iter().enumerate().all(|(offset, &usage)| {
                    let t = (start + offset) % horizon;
                    if usage > p.crane_capacity[t] - self.crane[t] {
                        return false;
                    }
                    if usage != 0 {
                        pressure += usage as f64 * (2. * self.crane[t] as f64 + usage as f64)
                            / (p.crane_capacity[t] as f64).powi(2);
                    }
                    true
                });
                if !fits {
                    continue;
                }
                let score =
                    timing(v, start, end) + congestion * pressure + 1e-4 * load.len() as f64;
                for (berth, at_berth) in self.berth.iter().enumerate() {
                    let candidate = score + transport[berth] + (random(noise) % 1000) as f64 * 1e-7;
                    if candidate >= best_score {
                        continue;
                    }
                    if at_berth.iter().all(|&(a, b)| {
                        (b <= start || end <= a) && (end.max(b) - start.min(a) <= horizon)
                    }) {
                        best = Some(Placement {
                            berth,
                            start,
                            profile,
                        });
                        best_score = candidate;
                    }
                }
            }
        }
        best
    }
}

/// A bounded fail-first search recovers placements when greedy insertion
/// strands a vessel in a tight window.
struct FeasibilitySearch<'a> {
    problem: &'a Problem,
    proposals: Vec<Vec<Placement>>,
    resources: Resources,
    budget: &'a mut Budget,
    nodes_left: usize,
}

impl FeasibilitySearch<'_> {
    fn place(&mut self, remaining: &mut Vec<usize>, placements: &mut [Placement]) -> bool {
        if remaining.is_empty() {
            return true;
        }
        if self.nodes_left == 0 || !self.budget.tick() {
            return false;
        }
        self.nodes_left -= 1;
        let mut chosen = 0;
        let mut viable = Vec::new();
        let mut fewest = usize::MAX;
        for (j, &i) in remaining.iter().enumerate() {
            let mut options = Vec::new();
            for &a in &self.proposals[i] {
                if self.resources.fits(self.problem, i, a) {
                    options.push(a);
                    if options.len() >= fewest {
                        break;
                    }
                }
            }
            if options.is_empty() {
                return false;
            }
            if options.len() < fewest {
                chosen = j;
                fewest = options.len();
                viable = options;
            }
        }
        let i = remaining.swap_remove(chosen);
        for a in viable {
            self.resources.insert(self.problem, i, a);
            placements[i] = a;
            if self.place(remaining, placements) {
                return true;
            }
            self.resources.remove_last(self.problem, i, a);
            if self.nodes_left == 0 || self.budget.stopped() {
                break;
            }
        }
        remaining.push(i);
        false
    }
}

fn recover(
    p: &Problem,
    transport: &[Vec<f64>],
    placements: &mut [Placement],
    state: &mut u64,
    budget: &mut Budget,
) -> bool {
    let n = p.vessels.len();
    let horizon = p.crane_capacity.len();
    let mut proposals = vec![Vec::new(); n];
    for (i, vessel) in p.vessels.iter().enumerate() {
        let mut ordered = Vec::new();
        for (profile, load) in vessel.profiles.iter().enumerate() {
            for start in vessel.feasible_window[0]..vessel.feasible_window[1].min(horizon) {
                let end = start + load.len();
                if end <= vessel.feasible_window[1] {
                    let penalty = timing(vessel, start, end);
                    for (berth, &transport_cost) in transport[i].iter().enumerate() {
                        let noise = (random(state) % 10000) as f64 * 1e-4;
                        ordered.push((
                            penalty + transport_cost + noise,
                            Placement {
                                berth,
                                start,
                                profile,
                            },
                        ));
                    }
                }
            }
        }
        ordered.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        proposals[i] = ordered.into_iter().map(|(_, a)| a).collect();
    }
    let mut search = FeasibilitySearch {
        problem: p,
        proposals,
        resources: Resources::new(p),
        budget,
        nodes_left: 25_000,
    };
    search.place(&mut (0..n).collect(), placements)
}

/// Minimum-cost assignment of identical reservations within each vessel.
/// Rows with unused yard capacity are implicit. Returns a complete reservation.
fn assign_yard(
    p: &Problem,
    placements: &[Placement],
    budget: &mut Budget,
) -> Option<Vec<Vec<usize>>> {
    minimum_yard(p, placements, budget, u64::MAX).map(|(yard, _)| yard)
}

fn minimum_yard(
    p: &Problem,
    placements: &[Placement],
    budget: &mut Budget,
    phase_limit: u64,
) -> Option<(Vec<Vec<usize>>, Vec<f64>)> {
    let mut vessels = Vec::new();
    let mut costs = Vec::new();
    let m = p.loading_distances.len();
    for (i, (v, a)) in p.vessels.iter().zip(placements).enumerate() {
        vessels.extend(std::iter::repeat_n(i, v.yard_blocks));
        costs.push(
            (0..m)
                .map(|j| {
                    if v.yard_blocks == 0 {
                        0.
                    } else {
                        loading(p, v, a.berth, j)
                    }
                })
                .collect::<Vec<_>>(),
        );
    }
    let mut row_potential = vec![0.; vessels.len() + 1];
    let mut col_potential = vec![0.; m + 1];
    let mut owner = vec![0; m + 1];
    let mut predecessor = vec![0; m + 1];
    for row in 1..=vessels.len() {
        if budget.moves() >= phase_limit || !budget.tick() {
            return None;
        }
        owner[0] = row;
        let mut current = 0;
        let mut distance = vec![f64::INFINITY; m + 1];
        let mut visited = vec![false; m + 1];
        loop {
            visited[current] = true;
            let i = owner[current];
            let mut next = None;
            let mut delta = f64::INFINITY;
            for j in 1..=m {
                if !visited[j] {
                    let d = costs[vessels[i - 1]][j - 1] - row_potential[i] - col_potential[j];
                    if d < distance[j] {
                        distance[j] = d;
                        predecessor[j] = current;
                    }
                    if distance[j] < delta {
                        delta = distance[j];
                        next = Some(j);
                    }
                }
            }
            for j in 0..=m {
                if visited[j] {
                    row_potential[owner[j]] += delta;
                    col_potential[j] -= delta;
                } else {
                    distance[j] -= delta;
                }
            }
            current = next?;
            if owner[current] == 0 {
                break;
            }
        }
        while current != 0 {
            let previous = predecessor[current];
            owner[current] = owner[previous];
            current = previous;
        }
    }
    let mut result = vec![Vec::new(); p.vessels.len()];
    for (j, &i) in owner.iter().enumerate().skip(1) {
        if i > 0 {
            result[vessels[i - 1]].push(j - 1);
        }
    }
    Some((result, col_potential))
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut bits = *state;
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
    bits ^ (bits >> 31)
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut incumbent = initial
        .map(|s| check(p, s).map(|v| (v, s.clone())))
        .transpose()?;
    let n = p.vessels.len();
    let horizon = p.crane_capacity.len();
    let m = p.loading_distances.len();
    let berths = p.unloading_distances.len();
    let mut order = (0..n).collect::<Vec<_>>();
    let mut nearest = vec![Vec::new(); berths];
    for (berth, row) in nearest.iter_mut().enumerate() {
        row.extend(0..m);
        row.sort_by(|&a, &b| {
            p.loading_distances[a][berth].total_cmp(&p.loading_distances[b][berth])
        });
    }
    let transport = p
        .vessels
        .iter()
        .map(|v| {
            (0..berths)
                .map(|b| {
                    unloading(p, v, b)
                        + nearest[b]
                            .iter()
                            .take(v.yard_blocks)
                            .map(|&k| loading(p, v, b, k))
                            .sum::<f64>()
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let mut state = budget.seed();
    let mut iteration = 0;
    let mut trouble = None;
    let mut last_improvement = 0;
    while iteration - last_improvement < 1600 + 16 * n && budget.tick() {
        let mut resources = Resources::new(p);
        let mut removed = order.clone();
        let previous = incumbent.as_ref();
        let mut placements = if let Some((_, s)) = previous.filter(|_| iteration % 23 != 0) {
            let center = s.placements[random(&mut state) as usize % n].start;
            removed.sort_by_cached_key(|&i| {
                let distance = s.placements[i].start.abs_diff(center);
                3 * distance.min(horizon - distance) as u128 + (random(&mut state) % 15) as u128
            });
            let count = 1 + random(&mut state) as usize % n.min(16);
            for &i in &removed[count..] {
                resources.insert(p, i, s.placements[i]);
            }
            removed.truncate(count);
            s.placements.clone()
        } else {
            vec![
                Placement {
                    berth: 0,
                    start: 0,
                    profile: 0
                };
                n
            ]
        };
        removed.sort_by_cached_key(|&i| {
            let v = &p.vessels[i];
            let span = v.feasible_window[1] - v.feasible_window[0];
            let duration = v.profiles.iter().map(Vec::len).min().unwrap();
            let options = span.saturating_sub(duration);
            let noise = if iteration == 0 {
                0
            } else {
                random(&mut state) % 31
            };
            (
                trouble != Some(i),
                4 * options as u128 + noise as u128,
                usize::MAX - duration,
            )
        });
        trouble = None;
        let congestion = [3., 1., 6., 12., 0.][iteration % 5];
        for i in removed {
            if !budget.tick() {
                return Ok(incumbent.map(|(_, s)| s));
            }
            let berth_costs;
            let preference = if let Some((_, s)) = previous.filter(|_| iteration % 3 != 0) {
                let v = &p.vessels[i];
                berth_costs = (0..berths)
                    .map(|b| {
                        unloading(p, v, b)
                            + s.yard[i].iter().map(|&k| loading(p, v, b, k)).sum::<f64>()
                    })
                    .collect::<Vec<_>>();
                &berth_costs
            } else {
                &transport[i]
            };
            if let Some(a) = resources.choose(p, i, preference, congestion, &mut state) {
                resources.insert(p, i, a);
                placements[i] = a;
            } else {
                trouble = Some(i);
                break;
            }
        }
        if trouble.is_some()
            && previous.is_none()
            && n <= 32
            && iteration % 17 == 0
            && recover(p, &transport, &mut placements, &mut state, budget)
        {
            trouble = None;
        }
        if trouble.is_none() {
            let mut candidate = Solution {
                placements,
                yard: if let Some((_, s)) = previous {
                    s.yard.clone()
                } else {
                    let mut free = 0;
                    p.vessels
                        .iter()
                        .map(|v| {
                            let blocks = (free..free + v.yard_blocks).collect();
                            free += v.yard_blocks;
                            blocks
                        })
                        .collect()
                },
            };
            let mut value = check(p, &candidate)?;
            if previous.is_none() {
                budget.record(value);
            }
            if previous.is_none()
                || iteration % 17 == 0
                || previous.is_some_and(|(best, _)| value < *best)
            {
                if let Some(yard) = assign_yard(p, &candidate.placements, budget) {
                    let refined = Solution {
                        yard,
                        placements: candidate.placements.clone(),
                    };
                    let refined_value = check(p, &refined)?;
                    if refined_value < value {
                        candidate = refined;
                        value = refined_value;
                    }
                }
            }
            if previous.is_none_or(|(best, _)| value < *best - 1e-9) {
                budget.record(value);
                incumbent = Some((value, candidate));
                last_improvement = iteration;
            }
            if value == 0. || budget.construct_only() {
                break;
            }
        }
        iteration += 1;
        if let Some(i) = trouble {
            let position = order.iter().position(|&j| i == j).unwrap();
            order[..=position].rotate_right(1);
        }
    }
    #[cfg(feature = "cyclic-berth-search")]
    if !budget.construct_only() && !budget.stopped() {
        if let Some(best) = incumbent.as_mut() {
            search::improve(p, best, budget)?;
        }
    }
    Ok(incumbent.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyclic_interval_and_crane_checks_agree_with_small_grid() {
        let v = Vessel {
            feasible_window: [0, 6],
            expected_window: [0, 6],
            time_weight: 1.,
            loading: 2.,
            unloading: 3.,
            yard_blocks: 1,
            profiles: vec![vec![1, 2], vec![1, 1, 1]],
        };
        let p = Problem {
            crane_capacity: vec![2; 4],
            loading_distances: vec![vec![1., 4.], vec![4., 1.]],
            unloading_distances: vec![2., 3.],
            transport_weight: 0.5,
            vessels: vec![v.clone(), v],
        };
        for a in 0..4 {
            for b in 0..4 {
                for berth in 0..2 {
                    let s = Solution {
                        placements: vec![
                            Placement {
                                berth: 0,
                                start: a,
                                profile: 0,
                            },
                            Placement {
                                berth,
                                start: b,
                                profile: 1,
                            },
                        ],
                        yard: vec![vec![0], vec![1]],
                    };
                    let expected = (0..4).all(|t| {
                        let i = (t + 4 - a) % 4;
                        let j = (t + 4 - b) % 4;
                        let overlap = i < 2 && j < 3;
                        (berth != 0 || !overlap) && (i != 1 || j >= 3)
                    });
                    assert_eq!(check(&p, &s).is_ok(), expected);
                }
            }
        }
        let wrapped = Solution {
            placements: vec![
                Placement {
                    berth: 0,
                    start: 0,
                    profile: 0,
                },
                Placement {
                    berth: 1,
                    start: 2,
                    profile: 1,
                },
            ],
            yard: vec![vec![0], vec![1]],
        };
        assert_eq!(check(&p, &wrapped).unwrap(), 9.5);
        let yard = assign_yard(&p, &wrapped.placements, &mut Budget::new(1., 10, 0)).unwrap();
        assert_eq!(yard, wrapped.yard);
        let mut budget = Budget::new(1., 100, 41);
        let mut s = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &s).is_ok());
        s.yard[1] = s.yard[0].clone();
        assert!(check(&p, &s).is_err());
    }
}
