use crate::Budget;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub horizon: usize,
    pub steps_per_shift: usize,
    pub crane_capacity: usize,
    pub berth_windows: Vec<[usize; 2]>,
    pub vessels: Vec<Vessel>,
    pub berth_weight: f64,
    pub time_weight: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Vessel {
    pub start_window: [usize; 2],
    pub preferred_berth: usize,
    pub preferred_start: usize,
    /// Entries give the crane count in each successive shift.
    pub profiles: Vec<Vec<usize>>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub placements: Vec<Placement>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub berth: usize,
    pub start: usize,
    pub profile: usize,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.horizon == 0
        || p.steps_per_shift == 0
        || !p.horizon.is_multiple_of(p.steps_per_shift)
        || p.berth_windows.is_empty()
        || p.vessels.is_empty()
        || [p.berth_weight, p.time_weight]
            .iter()
            .any(|v| !v.is_finite() || *v < 0.)
    {
        return Err("invalid horizon, shift length, counts or weights".into());
    }
    for &[start, end] in p
        .berth_windows
        .iter()
        .chain(p.vessels.iter().map(|v| &v.start_window))
    {
        if start >= end || end > p.horizon {
            return Err("invalid half-open time window".into());
        }
    }
    for v in &p.vessels {
        if v.preferred_berth >= p.berth_windows.len()
            || v.profiles.is_empty()
            || v.profiles.iter().any(Vec::is_empty)
        {
            return Err("invalid preferred berth or crane profiles".into());
        }
    }
    Ok(())
}

fn end(p: &Problem, start: usize, profile: &[usize]) -> Option<usize> {
    (start / p.steps_per_shift)
        .checked_add(profile.len())?
        .checked_mul(p.steps_per_shift)
}

fn usage(p: &Problem, start: usize, profile: &[usize], t: usize) -> usize {
    profile[t / p.steps_per_shift - start / p.steps_per_shift]
}

fn cost(p: &Problem, vessel: &Vessel, berth: usize, start: usize) -> f64 {
    p.berth_weight * berth.abs_diff(vessel.preferred_berth) as f64
        + p.time_weight * start.abs_diff(vessel.preferred_start) as f64
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.placements.len() != p.vessels.len() {
        return Err("expected one placement per vessel".into());
    }
    let mut berth_intervals = vec![Vec::new(); p.berth_windows.len()];
    let mut events = Vec::new();
    let mut objective = 0.;
    for (v, a) in p.vessels.iter().zip(&s.placements) {
        let &[open, close] = p.berth_windows.get(a.berth).ok_or("unknown berth")?;
        let profile = v.profiles.get(a.profile).ok_or("unknown profile")?;
        let finish = end(p, a.start, profile).ok_or("invalid service end")?;
        if a.start < v.start_window[0].max(open) || a.start >= v.start_window[1] || finish > close {
            return Err("placement outside a vessel or berth window".into());
        }
        berth_intervals[a.berth].push((a.start, finish));
        let mut start = a.start;
        for &cranes in profile {
            let next = (start / p.steps_per_shift + 1) * p.steps_per_shift;
            events.push((start, true, cranes));
            events.push((next, false, cranes));
            start = next;
        }
        objective += cost(p, v, a.berth, a.start);
    }
    for intervals in &mut berth_intervals {
        intervals.sort_unstable();
        if intervals.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err("vessels overlap at a berth".into());
        }
    }
    events.sort_unstable();
    let mut cranes = 0_u128;
    for (_, enter, amount) in events {
        if enter {
            cranes += amount as u128;
            if cranes > p.crane_capacity as u128 {
                return Err("shared crane capacity exceeded".into());
            }
        } else {
            cranes -= amount as u128;
        }
    }
    Ok(objective)
}

struct Resources {
    berth: Vec<Vec<bool>>,
    cranes: Vec<usize>,
}

impl Resources {
    fn new(p: &Problem) -> Self {
        Self {
            berth: vec![vec![false; p.horizon]; p.berth_windows.len()],
            cranes: vec![0; p.horizon],
        }
    }

    fn update(&mut self, p: &Problem, v: usize, a: Placement, insert: bool) {
        let profile = &p.vessels[v].profiles[a.profile];
        let finish = end(p, a.start, profile).unwrap();
        for t in a.start..finish {
            self.berth[a.berth][t] = insert;
            let cranes = usage(p, a.start, profile, t);
            if insert {
                self.cranes[t] += cranes;
            } else {
                self.cranes[t] -= cranes;
            }
        }
    }

    fn choose<const CACHE: bool>(
        &self,
        p: &Problem,
        index: usize,
        profiles: &[usize],
        time_bias: f64,
        work: Option<&[Option<u128>]>,
    ) -> Option<Placement> {
        let v = &p.vessels[index];
        let mut best = None;
        let mut best_score = f64::INFINITY;
        for (berth, &[open, close]) in p.berth_windows.iter().enumerate() {
            for start in v.start_window[0].max(open)..v.start_window[1].min(close) {
                if self.berth[berth][start] {
                    continue;
                }
                let score = cost(p, v, berth, start);
                if score > best_score {
                    continue;
                }
                for &profile in profiles {
                    let cranes = &v.profiles[profile];
                    let Some(finish) = end(p, start, cranes) else {
                        continue;
                    };
                    if finish > close {
                        continue;
                    }
                    let work = (if CACHE { work } else { None })
                        .and_then(|work| work[profile])
                        .map(|work| {
                            (work - (start % p.steps_per_shift) as u128 * cranes[0] as u128) as f64
                        })
                        .unwrap_or_else(|| {
                            (start..finish)
                                .map(|t| usage(p, start, cranes, t) as f64)
                                .sum()
                        });
                    let candidate = score + time_bias * (finish - start) as f64 + 1e-7 * work;
                    if candidate < best_score
                        && (start..finish).all(|t| {
                            !self.berth[berth][t]
                                && usage(p, start, cranes, t) <= p.crane_capacity - self.cranes[t]
                        })
                    {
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

fn undominated(v: &Vessel) -> Vec<usize> {
    v.profiles
        .iter()
        .enumerate()
        .filter(|(j, b)| {
            !v.profiles.iter().enumerate().any(|(i, a)| {
                (a.len() < b.len() || (a.len() == b.len() && (a != *b || i < *j)))
                    && a.iter().zip(*b).all(|(a, b)| a <= b)
            })
        })
        .map(|(index, _)| index)
        .collect()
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
    if p.steps_per_shift < 6 {
        solve_impl::<false>(p, initial, budget)
    } else {
        solve_impl::<true>(p, initial, budget)
    }
}

// Keep the short-shift hot loop free of the optional work lookup.
fn solve_impl<const CACHE: bool>(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut incumbent = initial
        .map(|s| check(p, s).map(|v| (v, s.clone())))
        .transpose()?;
    let n = p.vessels.len();
    let profiles: Vec<_> = p.vessels.iter().map(undominated).collect();
    let full_work: Option<Vec<Vec<_>>> = CACHE.then(|| {
        p.vessels
            .iter()
            .map(|v| {
                v.profiles
                    .iter()
                    .map(|profile| {
                        let total = profile
                            .iter()
                            .try_fold(0_u128, |sum, &count| sum.checked_add(count as u128))?;
                        let work = total.checked_mul(p.steps_per_shift as u128)?;
                        (work <= 1_u128 << 53).then_some(work)
                    })
                    .collect()
            })
            .collect()
    });
    let mut state = budget.seed();
    let mut iteration = 0;
    let mut last_improvement = 0;
    while iteration - last_improvement < 2048 + 32 * n && budget.tick() {
        let mut resources = Resources::new(p);
        let mut removed: Vec<_> = (0..n).collect();
        let previous = incumbent.as_ref();
        let mut placements = if let Some((_, s)) = previous.filter(|_| iteration % 12 != 0) {
            let center = s.placements[random(&mut state) as usize % n].start;
            removed.sort_by_cached_key(|&i| {
                2 * s.placements[i].start.abs_diff(center) as u128
                    + (random(&mut state) % 11) as u128
            });
            let count = 1 + random(&mut state) as usize % n.min(14);
            for &i in &removed[count..] {
                resources.update(p, i, s.placements[i], true);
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
            let noise = if iteration == 0 {
                0
            } else {
                random(&mut state) % 65
            };
            let slack = v.start_window[1] - v.start_window[0];
            (2 * slack as u128 + noise as u128, v.start_window[0])
        });
        let time_bias = if iteration == 0 {
            0.01
        } else {
            (iteration % 4) as f64 * p.time_weight / 6.
        };
        let placed = removed.into_iter().all(|i| {
            if budget.tick() {
                if let Some(a) = resources.choose::<CACHE>(
                    p,
                    i,
                    &profiles[i],
                    time_bias,
                    full_work.as_ref().map(|work| work[i].as_slice()),
                ) {
                    placements[i] = a;
                    resources.update(p, i, a, true);
                    return true;
                }
            }
            false
        });
        if placed {
            let solution = Solution { placements };
            let objective = check(p, &solution)?;
            if incumbent.as_ref().is_none_or(|(best, _)| objective < *best) {
                budget.record(objective);
                incumbent = Some((objective, solution));
                last_improvement = iteration;
            }
            if objective == 0. || budget.construct_only() {
                break;
            }
        }
        iteration += 1;
    }
    Ok(incumbent.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_boundary_and_crane_sweep_match_grid() {
        let v = Vessel {
            start_window: [0, 6],
            preferred_berth: 0,
            preferred_start: 2,
            profiles: vec![vec![1, 2], vec![2]],
        };
        let p = Problem {
            horizon: 9,
            steps_per_shift: 3,
            crane_capacity: 3,
            berth_windows: vec![[0, 9], [0, 9]],
            vessels: vec![v.clone(), v],
            berth_weight: 2.,
            time_weight: 1.,
        };
        for a in 0..6 {
            for b in 0..6 {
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
                    };
                    let finish_a = (a / 3 + 2) * 3;
                    let finish_b = (b / 3 + 1) * 3;
                    let feasible = (0..9).all(|t| {
                        let aa = a <= t && t < finish_a;
                        let bb = b <= t && t < finish_b;
                        let cranes_a = if !aa {
                            0
                        } else if t / 3 == a / 3 {
                            1
                        } else {
                            2
                        };
                        (berth != 0 || !aa || !bb) && cranes_a + if bb { 2 } else { 0 } <= 3
                    });
                    assert_eq!(check(&p, &s).is_ok(), feasible);
                }
            }
        }
        let solution = solve(&p, None, &mut Budget::new(1., 500, 41))
            .unwrap()
            .unwrap();
        assert!(check(&p, &solution).is_ok());
    }
}
