use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "lot-sizing-search")]
mod search;

const EPS: f64 = 1e-7;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    /// Item by period.
    pub demands: Vec<Vec<f64>>,
    pub holding_costs: Vec<f64>,
    pub minimum_lots: Vec<f64>,
    /// Item by period, summed across all machines.
    pub production_limits: Vec<Vec<f64>>,
    pub machines: Vec<Machine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Machine {
    pub periods: Vec<Period>,
    /// Setup matrices indexed by previous and next item.
    pub setup_times: Vec<Vec<f64>>,
    pub setup_costs: Vec<Vec<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Period {
    pub capacity: f64,
    pub processing_times: Vec<f64>,
    /// Per-item limit, counting the opening state as one setup.
    pub setup_limits: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lot {
    pub item: usize,
    pub quantity: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineSchedule {
    pub initial_item: usize,
    pub periods: Vec<Vec<Lot>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub machines: Vec<MachineSchedule>,
}

fn nonnegative(x: f64) -> bool {
    x.is_finite() && x >= 0.0
}

fn vector(values: &[f64], size: usize) -> bool {
    values.len() == size && values.iter().all(|&x| nonnegative(x))
}

fn matrix(values: &[Vec<f64>], rows: usize, columns: usize) -> bool {
    values.len() == rows && values.iter().all(|row| vector(row, columns))
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let n = p.demands.len();
    let horizon = p.demands.first().map_or(0, Vec::len);
    let m = p.machines.len();
    if !(1..=256).contains(&n)
        || !(1..=256).contains(&horizon)
        || m == 0
        || m.saturating_mul(n).saturating_mul(horizon + n) > 4_000_000
    {
        return Err("unsupported item, period, or machine dimensions".into());
    }
    if !matrix(&p.demands, n, horizon)
        || !matrix(&p.production_limits, n, horizon)
        || !vector(&p.holding_costs, n)
        || !vector(&p.minimum_lots, n)
    {
        return Err("invalid demand, cost, or lot dimensions or values".into());
    }
    for (k, machine) in p.machines.iter().enumerate() {
        if !matrix(&machine.setup_times, n, n)
            || !matrix(&machine.setup_costs, n, n)
            || machine.periods.len() != horizon
        {
            return Err(format!("invalid setup data or horizon for machine {k}"));
        }
        for (t, period) in machine.periods.iter().enumerate() {
            if !nonnegative(period.capacity)
                || period.setup_limits.len() != n
                || !vector(&period.processing_times, n)
            {
                return Err(format!("invalid machine {k} period {t}"));
            }
        }
    }
    let max_inventory_cost: f64 = p
        .demands
        .iter()
        .zip(&p.holding_costs)
        .map(|(row, &cost)| row.iter().sum::<f64>() * cost * horizon as f64)
        .sum();
    if !max_inventory_cost.is_finite() {
        return Err("aggregate demand or holding cost exceeds supported limits".into());
    }
    Ok(())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    let n = p.demands.len();
    let horizon = p.demands[0].len();
    if s.machines.len() != p.machines.len() {
        return Err("expected one schedule per machine".into());
    }
    let mut produced = vec![vec![0.0; n]; horizon];
    let mut objective = 0.0;
    for (k, (machine, schedule)) in p.machines.iter().zip(&s.machines).enumerate() {
        if schedule.periods.len() != horizon || schedule.initial_item >= n {
            return Err(format!(
                "invalid opening item or period count on machine {k}"
            ));
        }
        let mut state = schedule.initial_item;
        let mut run = 0.0;
        // The freely chosen opening state has no changeover requirement.
        let mut required = 0.0;
        for (t, (period, lots)) in machine.periods.iter().zip(&schedule.periods).enumerate() {
            let mut counts = vec![0usize; n];
            if period.setup_limits[state] == 0 {
                return Err(format!("ineligible opening item on machine {k} period {t}"));
            }
            counts[state] = 1;
            let mut use_time = 0.0;
            for lot in lots {
                let item = lot.item;
                if item >= n || !nonnegative(lot.quantity) {
                    return Err(format!("invalid lot on machine {k} period {t}"));
                }
                if state != item {
                    if run + EPS < required {
                        return Err(format!(
                            "minimum lot violated for item {state} on machine {k}"
                        ));
                    }
                    counts[item] += 1;
                    if counts[item] > period.setup_limits[item] {
                        return Err(format!(
                            "setup limit exceeded for item {item} on machine {k} period {t}"
                        ));
                    }
                    use_time += machine.setup_times[state][item];
                    objective += machine.setup_costs[state][item];
                    state = item;
                    required = p.minimum_lots[item];
                    run = 0.0;
                }
                use_time += lot.quantity * period.processing_times[item];
                run += lot.quantity;
                produced[t][item] += lot.quantity;
            }
            if use_time > period.capacity + EPS {
                return Err(format!("capacity exceeded on machine {k} period {t}"));
            }
        }
        if run + EPS < required {
            return Err(format!(
                "minimum lot violated for final item {state} on machine {k}"
            ));
        }
    }
    for item in 0..n {
        let mut stock = 0.0;
        for (t, row) in produced.iter().enumerate().take(horizon) {
            if row[item] > p.production_limits[item][t] + EPS {
                return Err(format!(
                    "production limit exceeded for item {item} period {t}"
                ));
            }
            stock += row[item] - p.demands[item][t];
            if stock < -EPS {
                return Err(format!("unfilled demand for item {item} period {t}"));
            }
            objective += stock.max(0.0) * p.holding_costs[item];
        }
        if stock > EPS {
            return Err(format!("surplus stock for item {item} after the horizon"));
        }
    }
    objective
        .is_finite()
        .then_some(objective)
        .ok_or("objective overflow".into())
}

fn mixed(mut value: u64) -> u64 {
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
    value ^ (value >> 31)
}

fn random_unit(value: u64) -> f64 {
    (mixed(value) >> 11) as f64 / (1u64 << 53) as f64
}

fn transition(matrix: &[Vec<f64>], from: usize, to: usize) -> f64 {
    if from == to {
        0.0
    } else {
        matrix[from][to]
    }
}

#[derive(Clone, Copy)]
struct Placement {
    machine: usize,
    position: usize,
    quantity: f64,
    time: f64,
    score: f64,
    merge: bool,
}

struct PeriodBuilder<'a> {
    p: &'a Problem,
    t: usize,
    states: &'a [usize],
    routes: Vec<Vec<Lot>>,
    slack: Vec<f64>,
    produced: Vec<f64>,
}

impl<'a> PeriodBuilder<'a> {
    fn new(p: &'a Problem, t: usize, states: &'a [usize]) -> Self {
        Self {
            p,
            t,
            states,
            routes: vec![Vec::new(); p.machines.len()],
            slack: p.machines.iter().map(|m| m.periods[t].capacity).collect(),
            produced: vec![0.0; p.demands.len()],
        }
    }

    fn place(&self, item: usize, due: f64, remaining: f64, key: u64) -> Option<Placement> {
        let mut best: Option<Placement> = None;
        for (k, machine) in self.p.machines.iter().enumerate() {
            let period = &machine.periods[self.t];
            if period.setup_limits[item] == 0 {
                continue;
            }
            let route = &self.routes[k];
            let active = route.iter().position(|lot| lot.item == item);
            let positions = active.map_or(0..route.len() + 1, |at| at..at + 1);
            for position in positions {
                let merge = active.is_some();
                let previous = if position == 0 {
                    self.states[k]
                } else {
                    route[position - 1].item
                };
                if !merge
                    && self.states[k] == item
                    && previous != item
                    && period.setup_limits[item] < 2
                {
                    continue;
                }
                let following = route.get(position).map(|lot| lot.item);
                if !merge
                    && following.is_none()
                    && machine
                        .periods
                        .get(self.t + 1)
                        .is_some_and(|next| next.setup_limits[item] == 0)
                {
                    continue;
                }
                let delta = |matrix: &[Vec<f64>]| -> f64 {
                    if merge {
                        0.0
                    } else {
                        transition(matrix, previous, item)
                            + following.map_or(0.0, |next| {
                                transition(matrix, item, next) - transition(matrix, previous, next)
                            })
                    }
                };
                let setup_time = delta(&machine.setup_times);
                if self.slack[k] + EPS < setup_time {
                    continue;
                }
                let rate = period.processing_times[item];
                let capacity = if rate > 0.0 {
                    ((self.slack[k] - setup_time) / rate).max(0.0)
                } else {
                    f64::INFINITY
                };
                let upper = capacity
                    .min(remaining)
                    .min(self.p.production_limits[item][self.t] - self.produced[item]);
                let min = if merge || previous == item {
                    0.0
                } else {
                    self.p.minimum_lots[item]
                };
                let quantity = due.max(min).min(upper);
                if quantity <= EPS || quantity + EPS < min {
                    continue;
                }
                let shortfall = (due - quantity).max(0.0);
                let consumed = setup_time + rate * quantity;
                let scarce = if period.capacity > EPS {
                    4.0 * (consumed / period.capacity)
                } else {
                    0.0
                };
                // Prefer a complete assignment, then price the setup and
                // available production time, with seed-dependent ties.
                let noise = random_unit(key ^ ((k as u64) << 32) ^ position as u64);
                let score = 10_000.0 * (shortfall / due)
                    + delta(&machine.setup_costs)
                    + scarce
                    + 0.1 * noise;
                if best.is_none_or(|chosen| score < chosen.score) {
                    best = Some(Placement {
                        machine: k,
                        position,
                        quantity,
                        time: consumed,
                        score,
                        merge,
                    });
                }
            }
        }
        best
    }

    fn apply(&mut self, item: usize, chosen: Placement) {
        let route = &mut self.routes[chosen.machine];
        if chosen.merge {
            route[chosen.position].quantity += chosen.quantity;
        } else {
            route.insert(
                chosen.position,
                Lot {
                    item,
                    quantity: chosen.quantity,
                },
            );
        }
        self.slack[chosen.machine] -= chosen.time;
        self.produced[item] += chosen.quantity;
    }

    fn prebuild(&mut self, item: usize, amount: f64) {
        let mut remaining = amount;
        for (k, (route, machine)) in self.routes.iter_mut().zip(&self.p.machines).enumerate() {
            let Some(lot) = route.iter_mut().find(|lot| lot.item == item) else {
                continue;
            };
            let rate = machine.periods[self.t].processing_times[item];
            let cap = if rate > 0.0 {
                self.slack[k].max(0.0) / rate
            } else {
                f64::INFINITY
            };
            let quantity = cap
                .min(remaining)
                .min(self.p.production_limits[item][self.t] - self.produced[item]);
            if quantity > 0.0 {
                lot.quantity += quantity;
                self.slack[k] -= quantity * rate;
                self.produced[item] += quantity;
                remaining -= quantity;
            }
            if remaining <= EPS {
                break;
            }
        }
    }
}

fn construct(
    p: &Problem,
    key: u64,
    lookahead: usize,
    randomized: bool,
    budget: &Budget,
) -> Option<Solution> {
    let n = p.demands.len();
    let horizon = p.demands[0].len();
    let mut remaining: Vec<f64> = p.demands.iter().map(|row| row.iter().sum()).collect();
    let mut inventory = vec![0.0; n];
    let mut index: Vec<_> = (0..n).collect();
    let mut initial = Vec::with_capacity(p.machines.len());
    let mut claimed = vec![false; n];
    for (k, machine) in p.machines.iter().enumerate() {
        let opening = (0..n)
            .filter(|&i| machine.periods[0].setup_limits[i] > 0)
            .max_by(|&i, &j| {
                let score = |item: usize| {
                    let distinct = if claimed[item] { 0.4 } else { 1.0 };
                    let noise = if randomized {
                        0.5 + random_unit(key ^ ((k as u64) << 32) ^ item as u64)
                    } else {
                        1.0
                    };
                    p.demands[item][0] * distinct * noise
                };
                score(i).total_cmp(&score(j))
            })?;
        claimed[opening] = true;
        initial.push(opening);
    }
    let mut states = initial.clone();
    let mut solution = Solution {
        machines: initial
            .into_iter()
            .map(|initial_item| MachineSchedule {
                initial_item,
                periods: Vec::with_capacity(horizon),
            })
            .collect(),
    };
    for t in 0..horizon {
        if budget.remaining() <= 0.0 {
            return None;
        }
        if p.machines
            .iter()
            .zip(&states)
            .any(|(m, &item)| m.periods[t].setup_limits[item] == 0)
        {
            return None;
        }
        index.sort_unstable_by(|&i, &j| {
            let rank = |item: usize| {
                let eligibility = p
                    .machines
                    .iter()
                    .filter(|m| m.periods[t].setup_limits[item] > 0)
                    .count();
                let demand = (p.demands[item][t] - inventory[item]).max(0.0);
                let noise = if randomized {
                    random_unit(key ^ ((t as u64) << 32) ^ item as u64)
                } else {
                    0.0
                };
                (eligibility, -demand * (1.0 - 0.9 * noise), item)
            };
            let a = rank(i);
            let b = rank(j);
            a.0.cmp(&b.0)
                .then_with(|| a.1.total_cmp(&b.1))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut builder = PeriodBuilder::new(p, t, &states);
        for &item in &index {
            let mut due = (p.demands[item][t] - inventory[item]).max(0.0);
            while due > EPS {
                let chosen = builder.place(item, due, remaining[item], key ^ item as u64)?;
                builder.apply(item, chosen);
                remaining[item] -= chosen.quantity;
                due -= chosen.quantity;
            }
        }
        for &item in &index {
            let stock = inventory[item] + builder.produced[item] - p.demands[item][t];
            let count = if randomized {
                (mixed(key ^ ((t as u64) << 32) ^ item as u64) as usize) % (lookahead + 1)
            } else {
                lookahead
            };
            let future: f64 = p.demands[item][t + 1..(t + 1 + count).min(horizon)]
                .iter()
                .sum();
            let ahead = (future - stock).max(0.0).min(remaining[item]);
            let before = builder.produced[item];
            builder.prebuild(item, ahead);
            remaining[item] -= builder.produced[item] - before;
        }
        let mut next_states = states.clone();
        for (k, route) in builder.routes.into_iter().enumerate() {
            if let Some(last) = route.last() {
                next_states[k] = last.item;
            }
            solution.machines[k].periods.push(route);
        }
        for (i, balance) in inventory.iter_mut().enumerate() {
            *balance += builder.produced[i] - p.demands[i][t];
        }
        states = next_states;
    }
    Some(solution)
}

fn select(key: u64, len: usize) -> usize {
    mixed(key) as usize % len
}

fn transfer(s: &mut Solution, from: (usize, usize, usize), to: (usize, usize), key: u64) -> bool {
    let (k, t, a) = from;
    let (other_k, other_t) = to;
    if (k, t) == to {
        return false;
    }
    let lot = s.machines[k].periods[t][a];
    let destination = &s.machines[other_k].periods[other_t];
    let existing = destination.iter().position(|other| other.item == lot.item);
    if other_t != t && existing.is_none() {
        return false;
    }
    let amount = if existing.is_some() && key.is_multiple_of(4) {
        lot.quantity * 0.5
    } else {
        lot.quantity
    };
    let position = existing.unwrap_or_else(|| select(key, destination.len() + 1));
    let source = &mut s.machines[k].periods[t];
    if amount == lot.quantity {
        source.remove(a);
    } else {
        source[a].quantity -= amount;
    }
    let destination = &mut s.machines[other_k].periods[other_t];
    if existing.is_some() {
        destination[position].quantity += amount;
    } else {
        destination.insert(position, lot);
    }
    true
}

// The full checker re-evaluates the affected inventory and setup states
// after any change to a machine-period block.
fn perturb(p: &Problem, s: &mut Solution, key: u64) -> bool {
    let k = select(key, s.machines.len());
    let horizon = s.machines[k].periods.len();
    let t = select(key ^ 1, horizon);
    let len = s.machines[k].periods[t].len();
    if len == 0 {
        return false;
    }
    let a = select(key ^ 2, len);
    let b = select(key ^ 3, len);
    let other_k = select(key ^ 4, s.machines.len());
    let nearby = (t + select(key ^ 5, 7)).saturating_sub(3).min(horizon - 1);
    let picked = s.machines[k].periods[t][a];
    let action = key % 10;
    if matches!(action, 4 | 5) {
        return p.machines[other_k].periods[t].setup_limits[picked.item] > 0
            && transfer(s, (k, t, a), (other_k, t), key);
    }
    if matches!(action, 6 | 7) {
        return transfer(s, (k, t, a), (other_k, nearby), key);
    }
    let schedule = &mut s.machines[k];
    let route = &mut schedule.periods[t];
    match action {
        0 if a != b => route.swap(a, b),
        1 if a != b => {
            let lot = route.remove(a);
            route.insert(b, lot);
        }
        2 if a != b => route[a.min(b)..=a.max(b)].reverse(),
        3 if t == 0 && schedule.initial_item != picked.item => schedule.initial_item = picked.item,
        8 if len > 1 => {
            let item = select(key ^ 6, p.demands.len());
            if p.minimum_lots[item] > 0.0 || p.machines[k].periods[t].setup_limits[item] == 0 {
                return false;
            }
            let left = route[a].item;
            let Some(right) = route.get(a + 1).map(|lot| lot.item) else {
                return false;
            };
            let costs = &p.machines[k].setup_costs;
            let before = transition(costs, left, right);
            let after = transition(costs, left, item) + transition(costs, item, right);
            if after >= before {
                return false;
            }
            route.insert(
                a + 1,
                Lot {
                    item,
                    quantity: 0.0,
                },
            );
        }
        9 if picked.quantity == 0.0 => {
            route.remove(a);
        }
        _ => return false,
    }
    true
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let mut best = start.cloned();
    let mut best_cost = start.map_or(Ok(f64::INFINITY), |s| check(p, s))?;
    let mut trial = 0u64;
    let mut working = best.clone();
    let mut working_cost = best_cost;
    #[cfg(feature = "lot-sizing-search")]
    let mut reoptimize = false;
    loop {
        #[cfg(feature = "lot-sizing-search")]
        if trial == 1 && !budget.construct_only() {
            let before = best_cost;
            reoptimize = !search::paths(p, &mut best, &mut best_cost, budget);
            if best_cost <= EPS {
                break;
            }
            // Leave the default trajectory untouched unless the enumeration improved it.
            if best_cost < before {
                working.clone_from(&best);
                working_cost = best_cost;
            }
        }
        if !budget.tick() {
            break;
        }
        let key = mixed(budget.seed().wrapping_add(trial));
        let restart = working.is_none() || trial.is_multiple_of(64);
        let candidate = if best.is_some() && trial % 384 == 192 {
            best.clone()
        } else if restart {
            let lookahead = if trial == 0 {
                0
            } else {
                1 + (key as usize % 4)
            };
            construct(p, key, lookahead, trial > 0, budget)
        } else {
            working.as_ref().and_then(|last| {
                let mut varied = last.clone();
                perturb(p, &mut varied, key).then_some(varied)
            })
        };
        trial += 1;
        let Some(candidate) = candidate else {
            continue;
        };
        #[cfg(feature = "lot-sizing-search")]
        let candidate = if reoptimize && trial % 64 == 2 {
            search::quantities(p, &candidate, budget)
                .filter(|optimized| {
                    check(p, optimized).is_ok_and(|cost| {
                        check(p, &candidate).map_or(true, |original| cost + EPS < original)
                    })
                })
                .unwrap_or(candidate)
        } else {
            candidate
        };
        let Ok(cost) = check(p, &candidate) else {
            continue;
        };
        if cost + EPS < best_cost {
            budget.record(cost);
            best = Some(candidate.clone());
            best_cost = cost;
            if budget.construct_only() || cost <= EPS {
                break;
            }
        }
        if restart || cost <= working_cost + EPS {
            working = Some(candidate);
            working_cost = cost;
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Problem {
        Problem {
            demands: vec![vec![0.25, 0.5], vec![0.5, 0.25]],
            holding_costs: vec![2.0, 3.0],
            minimum_lots: vec![0.25, 0.75],
            production_limits: vec![vec![1.0; 2]; 2],
            machines: vec![Machine {
                periods: vec![
                    Period {
                        capacity: 2.0,
                        processing_times: vec![1.0; 2],
                        setup_limits: vec![2; 2],
                    };
                    2
                ],
                setup_times: vec![vec![0.0, 0.5], vec![0.5, 0.0]],
                setup_costs: vec![vec![0.0, 2.0], vec![2.0, 0.0]],
            }],
        }
    }

    #[test]
    fn counts_carried_production_for_minimum_lot() {
        let p = example();
        validate(&p).unwrap();
        let mut s = Solution {
            machines: vec![MachineSchedule {
                initial_item: 0,
                periods: vec![
                    vec![
                        Lot {
                            item: 0,
                            quantity: 0.75,
                        },
                        Lot {
                            item: 1,
                            quantity: 0.5,
                        },
                    ],
                    vec![Lot {
                        item: 1,
                        quantity: 0.25,
                    }],
                ],
            }],
        };
        assert_eq!(check(&p, &s).unwrap(), 3.0);
        s.machines[0].periods[1].insert(
            0,
            Lot {
                item: 0,
                quantity: 0.0,
            },
        );
        assert!(check(&p, &s).is_err());
    }

    #[test]
    fn prices_shortcut_item_and_counts_the_opening_setup() {
        let mut p = Problem {
            demands: vec![vec![1.0]; 3],
            holding_costs: vec![0.0; 3],
            minimum_lots: vec![0.0, 0.0, 1.0],
            production_limits: vec![vec![1.0]; 3],
            machines: vec![Machine {
                periods: vec![Period {
                    capacity: 5.0,
                    processing_times: vec![1.0; 3],
                    setup_limits: vec![1; 3],
                }],
                setup_times: vec![
                    vec![0.0, 4.0, 1.0],
                    vec![1.0, 0.0, 1.0],
                    vec![1.0, 1.0, 0.0],
                ],
                setup_costs: vec![
                    vec![0.0, 9.0, 2.0],
                    vec![1.0, 0.0, 1.0],
                    vec![1.0, 3.0, 0.0],
                ],
            }],
        };
        let mut s = Solution {
            machines: vec![MachineSchedule {
                initial_item: 0,
                periods: vec![vec![
                    Lot {
                        item: 0,
                        quantity: 1.0,
                    },
                    Lot {
                        item: 2,
                        quantity: 1.0,
                    },
                    Lot {
                        item: 1,
                        quantity: 1.0,
                    },
                ]],
            }],
        };
        assert_eq!(check(&p, &s).unwrap(), 5.0);
        s.machines[0].periods[0].swap(1, 2);
        assert!(check(&p, &s).unwrap_err().contains("capacity"));
        s.machines[0].periods[0].swap(1, 2);
        s.machines[0].periods[0].push(Lot {
            item: 0,
            quantity: 0.0,
        });
        p.machines[0].periods[0].capacity += 1.0;
        assert!(check(&p, &s).unwrap_err().contains("setup limit"));
    }

    #[cfg(feature = "lot-sizing-search")]
    #[test]
    fn optimizes_quantities_across_a_carried_setup() {
        let mut p = example();
        p.machines[0].periods[0].capacity = 1.75;
        let path = Solution {
            machines: vec![MachineSchedule {
                initial_item: 0,
                periods: vec![
                    vec![Lot {
                        item: 1,
                        quantity: 0.0,
                    }],
                    Vec::new(),
                ],
            }],
        };
        let budget = Budget::new(1.0, 100, 7);
        let solution = search::quantities(&p, &path, &budget).unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 3.0);
        assert_eq!(solution.machines[0].periods[1][0].quantity, 0.25);
        p.machines[0].periods[0].capacity -= 0.125;
        assert!(search::quantities(&p, &path, &budget).is_none());
    }

    #[cfg(feature = "lot-sizing-search")]
    #[test]
    fn quantity_model_applies_shared_production_limits() {
        let mut p = Problem {
            demands: vec![vec![0.25, 1.25]],
            holding_costs: vec![2.0],
            minimum_lots: vec![0.0],
            production_limits: vec![vec![1.0, 1.0]],
            machines: vec![
                Machine {
                    periods: vec![
                        Period {
                            capacity: 0.75,
                            processing_times: vec![1.0],
                            setup_limits: vec![1],
                        };
                        2
                    ],
                    setup_times: vec![vec![0.0]],
                    setup_costs: vec![vec![0.0]],
                };
                2
            ],
        };
        let path = Solution {
            machines: vec![
                MachineSchedule {
                    initial_item: 0,
                    periods: vec![Vec::new(); 2],
                };
                2
            ],
        };
        let budget = Budget::new(1.0, 100, 7);
        let solution = search::quantities(&p, &path, &budget).unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 0.5);
        p.production_limits[0][0] = 0.375;
        assert!(search::quantities(&p, &path, &budget).is_none());
    }

    #[cfg(feature = "lot-sizing-search")]
    #[test]
    fn search_respects_work_limit_and_improves_checked_start() {
        let p = example();
        let warm = Solution {
            machines: vec![MachineSchedule {
                initial_item: 0,
                periods: vec![
                    vec![
                        Lot {
                            item: 0,
                            quantity: 0.75,
                        },
                        Lot {
                            item: 1,
                            quantity: 0.75,
                        },
                    ],
                    Vec::new(),
                ],
            }],
        };
        let warm_cost = check(&p, &warm).unwrap();
        let mut limited = Budget::new(1.0, 1, 7);
        let solution = solve(&p, Some(&warm), &mut limited).unwrap().unwrap();
        assert!(check(&p, &solution).unwrap() <= warm_cost);
        assert_eq!(limited.moves(), 1);
        // Below the enumeration share the default trajectory runs unchanged.
        let mut small = Budget::new(1.0, 1000, 7);
        let (mut none, mut cost) = (None, f64::INFINITY);
        assert!(search::paths(&p, &mut none, &mut cost, &mut small));
        assert!(none.is_none() && small.moves() == 0);
        let limit = 1 << 17;
        let mut budget = Budget::new(10.0, limit, 7);
        let solution = solve(&p, Some(&warm), &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 2.75);
        assert!(budget.moves() <= limit);
    }

    #[test]
    fn constructs_fractional_schedule() {
        let p = example();
        let mut budget = Budget::new(1.0, 5_000, 7);
        let s = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &s).is_ok());
    }
}
