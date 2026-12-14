use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const EPS: f64 = 1e-8;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ship {
    pub width: f64,
    pub length: f64,
    pub arrival: f64,
    pub penalty: f64,
    pub lock_allowed: bool,
    pub moor_to: Vec<usize>,
    pub berth_times: Vec<Option<f64>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Berth {
    pub open: f64,
    pub close: f64,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BerthObjective {
    #[default]
    FlowTime,
    PositionWeighted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub chamber_width: f64,
    pub chamber_length: f64,
    pub lock_open: f64,
    pub lock_duration: f64,
    pub lock_spacing: f64,
    pub horizon: f64,
    #[serde(default)]
    pub berth_objective: BerthObjective,
    pub ships: Vec<Ship>,
    pub berths: Vec<Berth>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mooring {
    LeftWall,
    RightWall,
    LeftOf(usize),
    RightOf(usize),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub ship: usize,
    pub x: f64,
    pub y: f64,
    pub mooring: Mooring,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lockage {
    pub completion: f64,
    pub placements: Vec<Placement>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub lockages: Vec<Lockage>,
    pub berth_orders: Vec<Vec<usize>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let nonnegative = |x: f64| x.is_finite() && x >= 0.0;
    let positive = |x: f64| nonnegative(x) && x > 0.0;
    if !positive(p.chamber_width)
        || !positive(p.chamber_length)
        || !positive(p.lock_duration)
        || !nonnegative(p.lock_open)
        || !nonnegative(p.lock_spacing)
        || !positive(p.horizon)
        || p.berths
            .iter()
            .any(|b| !nonnegative(b.open) || !nonnegative(b.close) || b.close < b.open)
        || p.ships.iter().enumerate().any(|(i, s)| {
            !positive(s.width)
                || !positive(s.length)
                || !nonnegative(s.arrival)
                || !nonnegative(s.penalty)
                || s.berth_times.len() != p.berths.len()
                || s.berth_times.iter().flatten().any(|&t| !positive(t))
                || s.moor_to.iter().any(|&j| i == j || j >= p.ships.len())
        })
    {
        return Err("invalid lock geometry, ship data or operating windows".into());
    }
    Ok(())
}

fn overlap(p: &Problem, a: &Placement, b: &Placement) -> bool {
    let sa = &p.ships[a.ship];
    let sb = &p.ships[b.ship];
    a.x + sa.width > b.x + EPS
        && b.x + sb.width > a.x + EPS
        && a.y + sa.length > b.y + EPS
        && b.y + sb.length > a.y + EPS
}

fn check_placement(p: &Problem, placements: &[Placement]) -> Result<(), String> {
    for (i, a) in placements.iter().enumerate() {
        let s = p.ships.get(a.ship).ok_or("unknown ship in lockage")?;
        if !s.lock_allowed
            || !a.x.is_finite()
            || !a.y.is_finite()
            || a.x < -EPS
            || a.y < -EPS
            || a.x + s.width > p.chamber_width + EPS
            || a.y + s.length > p.chamber_length + EPS
        {
            return Err("ship cannot use the lock or extends beyond the chamber".into());
        }
        if placements[..i]
            .iter()
            .any(|b| b.ship == a.ship || overlap(p, a, b))
        {
            return Err("duplicate ship or overlap in lockage".into());
        }
        let touches = match a.mooring {
            Mooring::LeftWall => a.x.abs() <= EPS,
            Mooring::RightWall => (a.x + s.width - p.chamber_width).abs() <= EPS,
            Mooring::LeftOf(j) | Mooring::RightOf(j) => {
                let b = placements
                    .iter()
                    .find(|b| b.ship == j)
                    .ok_or("mooring ship absent")?;
                let other = p.ships.get(j).ok_or("unknown mooring ship")?;
                let (gap, reciprocal) = if a.mooring == Mooring::LeftOf(j) {
                    (b.x - a.x - s.width, Mooring::RightOf(a.ship))
                } else {
                    (a.x - b.x - other.width, Mooring::LeftOf(a.ship))
                };
                s.moor_to.contains(&j)
                    && gap.abs() <= EPS
                    && b.mooring != reciprocal
                    && a.y + EPS >= b.y
                    && a.y + s.length <= b.y + other.length + EPS
            }
        };
        if !touches {
            return Err("invalid side mooring or wall contact".into());
        }
    }
    Ok(())
}

fn berth_cost(
    p: &Problem,
    ship: &Ship,
    berth: usize,
    position: usize,
    free: f64,
    duration: f64,
) -> f64 {
    let idle = (ship.arrival - free).max(0.0);
    ship.penalty
        + match p.berth_objective {
            BerthObjective::FlowTime => free + idle + duration - ship.arrival,
            BerthObjective::PositionWeighted => {
                (p.ships.len() - position + 1) as f64 * (duration + idle) + p.berths[berth].open
                    - ship.arrival
            }
        }
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.berth_orders.len() != p.berths.len() {
        return Err("berth order must be present for each berth".into());
    }
    let mut seen = vec![false; p.ships.len()];
    let mut previous: Option<f64> = None;
    let mut previous_arrival = 0.0;
    let mut cost = 0.0;
    for lockage in &s.lockages {
        let end = lockage.completion;
        let start = end - p.lock_duration;
        if lockage.placements.is_empty()
            || !end.is_finite()
            || end > p.horizon + EPS
            || previous.is_some_and(|t| end + EPS < t + p.lock_spacing)
            || start + EPS < p.lock_open
        {
            return Err("invalid lockage time or spacing".into());
        }
        check_placement(p, &lockage.placements)?;
        let mut latest: f64 = previous_arrival;
        for a in &lockage.placements {
            let arrival = p.ships[a.ship].arrival;
            if seen[a.ship] || arrival > start + EPS || arrival + EPS < previous_arrival {
                return Err("duplicate or out-of-order lock service".into());
            }
            seen[a.ship] = true;
            latest = latest.max(arrival);
            cost += end - arrival;
        }
        previous = Some(end);
        previous_arrival = latest;
    }
    for (berth, order) in s.berth_orders.iter().enumerate() {
        let mut end = p.berths[berth].open;
        for (position, &i) in order.iter().enumerate() {
            let ship = p.ships.get(i).ok_or("unknown berth ship")?;
            if seen[i] {
                return Err("ship served twice".into());
            }
            seen[i] = true;
            let duration = ship.berth_times[berth].ok_or("ship cannot use berth")?;
            cost += berth_cost(p, ship, berth, position, end, duration);
            end = end.max(ship.arrival) + duration;
            if end > p.berths[berth].close + EPS || end > p.horizon + EPS {
                return Err("berth handling exceeds availability".into());
            }
        }
    }
    if seen.contains(&false) || !cost.is_finite() {
        return Err("incomplete schedule or unrepresentable cost".into());
    }
    Ok(cost)
}

fn pack(p: &Problem, group: &[usize], budget: &Budget) -> Option<Vec<Placement>> {
    fn place(
        p: &Problem,
        remaining: &[usize],
        placed: &mut Vec<Placement>,
        work: &mut usize,
        budget: &Budget,
    ) -> bool {
        if remaining.is_empty() {
            return true;
        }
        if *work == 0 || budget.stopped() {
            return false;
        }
        *work -= 1;
        let i = remaining[0];
        let s = &p.ships[i];
        let mut sides = vec![
            (0.0, 0.0, p.chamber_length, Mooring::LeftWall),
            (
                p.chamber_width - s.width,
                0.0,
                p.chamber_length,
                Mooring::RightWall,
            ),
        ];
        for a in placed.iter().filter(|a| s.moor_to.contains(&a.ship)) {
            let other = &p.ships[a.ship];
            if other.length + EPS >= s.length {
                let top = a.y + other.length;
                sides.push((a.x - s.width, a.y, top, Mooring::LeftOf(a.ship)));
                sides.push((a.x + other.width, a.y, top, Mooring::RightOf(a.ship)));
            }
        }
        let mut bottoms = Vec::with_capacity(placed.len());
        for a in placed.iter() {
            bottoms.push(a.y + p.ships[a.ship].length);
        }
        for (x, bottom, top, mooring) in sides {
            if x < -EPS || x + s.width > p.chamber_width + EPS {
                continue;
            }
            for y in std::iter::once(bottom).chain(bottoms.iter().copied()) {
                if y < bottom - EPS || y + s.length > top + EPS {
                    continue;
                }
                let candidate = Placement {
                    ship: i,
                    x: x.max(0.0),
                    y,
                    mooring: mooring.clone(),
                };
                if placed.iter().any(|a| overlap(p, a, &candidate)) {
                    continue;
                }
                placed.push(candidate);
                if place(p, &remaining[1..], placed, work, budget) {
                    return true;
                }
                placed.pop();
            }
        }
        false
    }
    if group
        .iter()
        .map(|&i| p.ships[i].width * p.ships[i].length)
        .sum::<f64>()
        > p.chamber_width * p.chamber_length + EPS
    {
        return None;
    }
    let mut ids = group.to_vec();
    ids.sort_by(|&a, &b| p.ships[b].length.total_cmp(&p.ships[a].length));
    let mut placements = Vec::new();
    place(p, &ids, &mut placements, &mut 1800, budget).then_some(placements)
}

struct Search<'a> {
    p: &'a Problem,
    ids: Vec<usize>,
    bound: Vec<f64>,
    cache: HashMap<Vec<usize>, Option<Vec<Placement>>>,
    solution: Solution,
    free: Vec<f64>,
    best: Option<Solution>,
    best_value: f64,
}

#[derive(Clone)]
enum Move {
    Extend(f64, Vec<Placement>),
    New(Lockage),
    Berth(usize, f64),
}

impl Search<'_> {
    fn recurse(&mut self, next: usize, cost: f64, budget: &mut Budget) {
        if cost + self.bound[next] >= self.best_value - EPS || !budget.tick() {
            return;
        }
        let Some(&i) = self.ids.get(next) else {
            if let Ok(value) = check(self.p, &self.solution) {
                self.best_value = value;
                self.best = Some(self.solution.clone());
                budget.record(value);
            }
            return;
        };
        let p = self.p;
        let s = &p.ships[i];
        let mut moves = Vec::new();
        if s.lock_allowed && s.width <= p.chamber_width + EPS && s.length <= p.chamber_length + EPS
        {
            let first_finish = s.arrival.max(p.lock_open) + p.lock_duration;
            let last = self.solution.lockages.last();
            let finish = last.map_or(first_finish, |l| {
                (l.completion + p.lock_spacing).max(first_finish)
            });
            if finish <= p.horizon + EPS {
                moves.push((
                    finish - s.arrival,
                    Move::New(Lockage {
                        completion: finish,
                        placements: vec![Placement {
                            ship: i,
                            x: 0.0,
                            y: 0.0,
                            mooring: Mooring::LeftWall,
                        }],
                    }),
                ));
            }
            if let Some(last) = last {
                let finish = last.completion.max(first_finish);
                let delta =
                    finish - s.arrival + (finish - last.completion) * last.placements.len() as f64;
                if finish <= p.horizon + EPS
                    && delta + cost + self.bound[next + 1] < self.best_value
                {
                    let mut group: Vec<_> = last.placements.iter().map(|a| a.ship).collect();
                    group.push(i);
                    group.sort_unstable();
                    if self.cache.len() > 8192 {
                        self.cache.clear();
                    }
                    let placement = self
                        .cache
                        .entry(group.clone())
                        .or_insert_with(|| pack(p, &group, budget));
                    if let Some(placement) = placement {
                        moves.push((delta, Move::Extend(finish, placement.clone())));
                    }
                }
            }
        }
        for (k, option) in s.berth_times.iter().enumerate() {
            if let Some(duration) = option {
                let finish = self.free[k].max(s.arrival) + duration;
                if finish <= p.berths[k].close.min(p.horizon) + EPS {
                    let cost = berth_cost(
                        p,
                        s,
                        k,
                        self.solution.berth_orders[k].len(),
                        self.free[k],
                        *duration,
                    );
                    moves.push((cost, Move::Berth(k, finish)));
                }
            }
        }
        moves.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (extra, action) in moves {
            if budget.stopped() || (self.best.is_some() && budget.construct_only()) {
                break;
            }
            match action {
                Move::Extend(completion, placements) => {
                    let last = self.solution.lockages.last_mut().unwrap();
                    let original = std::mem::replace(
                        last,
                        Lockage {
                            completion,
                            placements,
                        },
                    );
                    self.recurse(next + 1, cost + extra, budget);
                    *self.solution.lockages.last_mut().unwrap() = original;
                }
                Move::New(lockage) => {
                    self.solution.lockages.push(lockage);
                    self.recurse(next + 1, cost + extra, budget);
                    self.solution.lockages.pop();
                }
                Move::Berth(k, completion) => {
                    let free = std::mem::replace(&mut self.free[k], completion);
                    self.solution.berth_orders[k].push(i);
                    self.recurse(next + 1, cost + extra, budget);
                    self.free[k] = free;
                    self.solution.berth_orders[k].pop();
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
    validate(p)?;
    let mut ids: Vec<_> = (0..p.ships.len()).collect();
    ids.sort_by(|&a, &b| p.ships[a].arrival.total_cmp(&p.ships[b].arrival));
    let mut bound = vec![0.0; ids.len() + 1];
    for (index, &i) in ids.iter().enumerate().rev() {
        let s = &p.ships[i];
        let lock = if s.lock_allowed {
            p.lock_duration + (p.lock_open - s.arrival).max(0.0)
        } else {
            f64::INFINITY
        };
        let berth = s
            .berth_times
            .iter()
            .zip(&p.berths)
            .filter_map(|(time, b)| {
                time.map(|t| {
                    s.penalty
                        + match p.berth_objective {
                            BerthObjective::FlowTime => (b.open - s.arrival).max(0.0) + t,
                            BerthObjective::PositionWeighted => 2.0 * t + b.open - s.arrival,
                        }
                })
            })
            .fold(f64::INFINITY, f64::min);
        bound[index] = bound[index + 1] + lock.min(berth);
    }
    let mut search = Search {
        p,
        ids,
        bound,
        cache: HashMap::new(),
        solution: Solution {
            lockages: vec![],
            berth_orders: vec![vec![]; p.berths.len()],
        },
        free: p.berths.iter().map(|b| b.open).collect(),
        best: initial.cloned(),
        best_value: initial
            .map(|s| check(p, s))
            .transpose()?
            .unwrap_or(f64::INFINITY),
    };
    search.recurse(0, 0.0, budget);
    Ok(search.best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chamber(width: f64) -> Problem {
        Problem {
            chamber_width: width,
            chamber_length: 10.0,
            lock_open: 0.0,
            lock_duration: 5.0,
            lock_spacing: 5.0,
            horizon: 100.0,
            berth_objective: BerthObjective::FlowTime,
            berths: vec![],
            ships: (0..2)
                .map(|_| Ship {
                    width: 4.0,
                    length: 6.0,
                    arrival: 0.0,
                    penalty: 0.0,
                    lock_allowed: true,
                    moor_to: vec![],
                    berth_times: vec![],
                })
                .collect(),
        }
    }

    #[test]
    fn area_bound_does_not_imply_fit_and_touching_is_allowed() {
        let budget = Budget::new(1.0, 100, 0);
        let narrow = chamber(7.0);
        assert!(48.0 < narrow.chamber_width * narrow.chamber_length);
        assert!(pack(&narrow, &[0, 1], &budget).is_none());
        let exact = chamber(8.0);
        let witness = pack(&exact, &[0, 1], &budget).unwrap();
        assert!(check_placement(&exact, &witness).is_ok());
        assert!(check_placement(&narrow, &witness).is_err());
    }
}
