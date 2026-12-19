use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "lot-sizing-search")]
mod search;

const EPS: f64 = 1e-7;

#[cfg(feature = "lot-sizing-search")]
const STAGNATION_MOVES: u64 = 100_000;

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

#[derive(Default)]
struct CheckScratch {
    produced: Vec<f64>,
    counts: Vec<(usize, usize)>,
    epoch: usize,
}

impl CheckScratch {
    fn next_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.counts.fill((0, 0));
            self.epoch = 1;
        }
    }

    fn increment(&mut self, item: usize) -> usize {
        let (epoch, count) = &mut self.counts[item];
        if *epoch != self.epoch {
            *epoch = self.epoch;
            *count = 0;
        }
        *count += 1;
        *count
    }
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    check_with_scratch(p, s, &mut CheckScratch::default())
}

fn check_with_scratch(
    p: &Problem,
    s: &Solution,
    scratch: &mut CheckScratch,
) -> Result<f64, String> {
    let n = p.demands.len();
    let horizon = p.demands[0].len();
    if s.machines.len() != p.machines.len() {
        return Err("expected one schedule per machine".into());
    }
    scratch.produced.resize(n * horizon, 0.0);
    scratch.produced.fill(0.0);
    scratch.counts.resize(n, (0, 0));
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
            scratch.next_epoch();
            if period.setup_limits[state] == 0 {
                return Err(format!("ineligible opening item on machine {k} period {t}"));
            }
            scratch.increment(state);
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
                    if scratch.increment(item) > period.setup_limits[item] {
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
                scratch.produced[t * n + item] += lot.quantity;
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
        for t in 0..horizon {
            let amount = scratch.produced[t * n + item];
            if amount > p.production_limits[item][t] + EPS {
                return Err(format!(
                    "production limit exceeded for item {item} period {t}"
                ));
            }
            stock += amount - p.demands[item][t];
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
        // A two-item list is already cheap to rank.
        if n > 2 {
            // Prebuilding can extend only lots already placed for uncovered demand.
            index.clear();
            index.extend(
                (0..n).filter(|&item| (p.demands[item][t] - inventory[item]).max(0.0) > EPS),
            );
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

type Block = (usize, usize);

enum Action {
    Swap(usize, usize),
    Move(usize, usize),
    Reverse(usize, usize),
    Open(usize),
    Transfer {
        at: usize,
        destination: Block,
        position: usize,
        existing: bool,
        amount: f64,
    },
    Insert(usize, usize),
    Remove(usize),
}

struct Edit {
    block: Block,
    action: Action,
}

impl Edit {
    fn choose(p: &Problem, s: &Solution, key: u64) -> Option<Self> {
        let k = select(key, s.machines.len());
        let schedule = &s.machines[k];
        let horizon = schedule.periods.len();
        let t = select(key ^ 1, horizon);
        let route = &schedule.periods[t];
        let len = route.len();
        if len == 0 {
            return None;
        }
        let a = select(key ^ 2, len);
        let b = select(key ^ 3, len);
        let other_k = select(key ^ 4, s.machines.len());
        let nearby = (t + select(key ^ 5, 7)).saturating_sub(3).min(horizon - 1);
        let picked = route[a];
        let action = match key % 10 {
            0 if a != b => Action::Swap(a, b),
            1 if a != b => Action::Move(a, b),
            2 if a != b => Action::Reverse(a.min(b), a.max(b)),
            3 if t == 0 && schedule.initial_item != picked.item => Action::Open(picked.item),
            code @ 4..=7 => {
                let other_t = if code <= 5 {
                    if p.machines[other_k].periods[t].setup_limits[picked.item] == 0 {
                        return None;
                    }
                    t
                } else {
                    nearby
                };
                let destination = (other_k, other_t);
                if (k, t) == destination {
                    return None;
                }
                let other_route = &s.machines[other_k].periods[other_t];
                let existing = other_route
                    .iter()
                    .position(|other| other.item == picked.item);
                if other_t != t && existing.is_none() {
                    return None;
                }
                let amount = if existing.is_some() && key.is_multiple_of(4) {
                    picked.quantity * 0.5
                } else {
                    picked.quantity
                };
                let position = existing.unwrap_or_else(|| select(key, other_route.len() + 1));
                Action::Transfer {
                    at: a,
                    destination,
                    position,
                    existing: existing.is_some(),
                    amount,
                }
            }
            8 if len > 1 => {
                let item = select(key ^ 6, p.demands.len());
                if p.minimum_lots[item] > 0.0 || p.machines[k].periods[t].setup_limits[item] == 0 {
                    return None;
                }
                let left = route[a].item;
                let right = route.get(a + 1)?.item;
                let costs = &p.machines[k].setup_costs;
                let before = transition(costs, left, right);
                let after = transition(costs, left, item) + transition(costs, item, right);
                if after >= before {
                    return None;
                }
                Action::Insert(a + 1, item)
            }
            9 if picked.quantity == 0.0 => Action::Remove(a),
            _ => return None,
        };
        Some(Self {
            block: (k, t),
            action,
        })
    }

    fn blocks(&self) -> [Option<Block>; 2] {
        [
            Some(self.block),
            match self.action {
                Action::Transfer { destination, .. } => Some(destination),
                _ => None,
            },
        ]
    }

    fn apply(&self, s: &mut Solution) {
        let (k, t) = self.block;
        let schedule = &mut s.machines[k];
        let route = &mut schedule.periods[t];
        match self.action {
            Action::Swap(a, b) => route.swap(a, b),
            Action::Move(a, b) => {
                let lot = route.remove(a);
                route.insert(b, lot);
            }
            Action::Reverse(first, last) => route[first..=last].reverse(),
            Action::Open(item) => schedule.initial_item = item,
            Action::Transfer {
                at,
                destination: (other_k, other_t),
                position,
                existing,
                amount,
            } => {
                let lot = route[at];
                if amount == lot.quantity {
                    route.remove(at);
                } else {
                    route[at].quantity -= amount;
                }
                let destination = &mut s.machines[other_k].periods[other_t];
                if existing {
                    destination[position].quantity += amount;
                } else {
                    destination.insert(position, lot);
                }
            }
            Action::Insert(position, item) => route.insert(
                position,
                Lot {
                    item,
                    quantity: 0.0,
                },
            ),
            Action::Remove(at) => {
                route.remove(at);
            }
        }
    }
}

#[derive(Default)]
struct Undo {
    blocks: [Vec<Lot>; 2],
    initial: usize,
}

impl Undo {
    fn remember(&mut self, s: &Solution, edit: &Edit) {
        self.initial = s.machines[edit.block.0].initial_item;
        if !matches!(edit.action, Action::Open(_)) {
            for (slot, block) in self.blocks.iter_mut().zip(edit.blocks()) {
                if let Some((k, t)) = block {
                    slot.clone_from(&s.machines[k].periods[t]);
                }
            }
        }
    }

    fn restore(&mut self, s: &mut Solution, edit: &Edit) {
        if matches!(edit.action, Action::Open(_)) {
            s.machines[edit.block.0].initial_item = self.initial;
        } else {
            for (slot, block) in self.blocks.iter_mut().zip(edit.blocks()) {
                if let Some((k, t)) = block {
                    std::mem::swap(slot, &mut s.machines[k].periods[t]);
                }
            }
        }
    }
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let mut scratch = CheckScratch::default();
    let mut evaluate = |s: &Solution| check_with_scratch(p, s, &mut scratch);
    let mut best = start.cloned();
    let mut best_cost = start.map_or(Ok(f64::INFINITY), &mut evaluate)?;
    let mut trial = 0u64;
    let mut working = best.clone();
    let mut working_cost = best_cost;
    let mut undo = Undo::default();
    #[cfg(feature = "lot-sizing-search")]
    let mut reoptimize = false;
    #[cfg(feature = "lot-sizing-search")]
    let mut quantity_cache = search::QuantityCache::new(p);
    #[cfg(feature = "lot-sizing-search")]
    let stop_on_stall = p.demands.len() == 2
        && matches!(p.machines.as_slice(), [machine]
            if (3..=4).contains(&machine.periods.len())
                && machine.periods.iter().all(|period| period.setup_limits == [1, 1]))
        && !budget.construct_only();
    #[cfg(feature = "lot-sizing-search")]
    let mut last_change = 0;
    #[cfg(feature = "lot-sizing-search")]
    let mut paths_exhausted = false;
    #[cfg(feature = "lot-sizing-search")]
    {
        // Accounting version 2 charges one move per simplex pivot.
        budget.decision(20, 2, 0);
        if best.is_some() {
            budget.record(best_cost);
            budget.decision(28, 0, 0);
        }
    }
    #[cfg(feature = "lot-sizing-search")]
    let mut stagnated = false;
    #[cfg(feature = "lot-sizing-search")]
    let (mut missing_constructions, mut rejected) = (0, 0);
    loop {
        #[cfg(feature = "lot-sizing-search")]
        if (trial == 1 || trial.is_multiple_of(384) && trial > 0)
            && best.is_none()
            && (p.machines.len() > 1 || p.demands.len() > 2)
        {
            budget.decision(26, 1, trial);
            let start_key = budget.seed().wrapping_add(trial.saturating_sub(1));
            let recovered = search::feasible_start(p, start_key, budget).or_else(|reason| {
                if trial == 384 && budget.remaining_moves() >= 65_536 && !budget.stopped() {
                    budget.decision(26, 6, trial);
                    search::recover(p, budget)
                } else {
                    Err(reason)
                }
            });
            match recovered {
                Ok(candidate) => {
                    let cost = evaluate(&candidate)?;
                    budget.record(cost);
                    last_change = budget.moves();
                    budget.decision(28, 1, trial);
                    best_cost = cost;
                    working_cost = cost;
                    working = Some(candidate.clone());
                    best = Some(candidate);
                    if budget.construct_only() || cost <= EPS {
                        break;
                    }
                }
                Err(reason) => {
                    budget.decision(21, reason.event_code(), 0);
                    budget.decision(22, reason as u64, trial);
                }
            }
        }
        #[cfg(feature = "lot-sizing-search")]
        if trial == 1 && !budget.construct_only() {
            let before = best_cost;
            let paths = search::paths(p, &mut best, &mut best_cost, budget);
            reoptimize = paths == search::PathSearch::Incomplete;
            paths_exhausted = paths == search::PathSearch::Exhausted;
            if best_cost <= EPS {
                break;
            }
            // Preserve a usable working schedule when optional search yields an incumbent.
            if best_cost < before {
                last_change = budget.moves();
                budget.decision(28, 2, trial);
                if working.is_none() {
                    working.clone_from(&best);
                    working_cost = best_cost;
                }
            }
        }
        // Allow a full restart cycle to finish before checking the heuristic.
        #[cfg(feature = "lot-sizing-search")]
        if stop_on_stall
            && paths_exhausted
            && best.is_some()
            && trial.is_multiple_of(384)
            && budget.moves() - last_change >= STAGNATION_MOVES
        {
            stagnated = true;
            break;
        }
        if !budget.tick() {
            break;
        }
        let key = mixed(budget.seed().wrapping_add(trial));
        let restart = working.is_none() || trial.is_multiple_of(64);
        let use_best = best.is_some() && trial % 384 == 192;
        // The optional quantity reoptimization needs the perturbed candidate
        // beside its parent, so that one trial per restart cycle edits a copy.
        #[cfg(feature = "lot-sizing-search")]
        let in_place = !(reoptimize && (trial + 1) % 64 == 2);
        #[cfg(not(feature = "lot-sizing-search"))]
        let in_place = true;
        if !use_best && !restart && in_place {
            trial += 1;
            let current = working.as_mut().unwrap();
            let Some(edit) = Edit::choose(p, current, key) else {
                continue;
            };
            undo.remember(current, &edit);
            edit.apply(current);
            let Ok(cost) = evaluate(current) else {
                #[cfg(feature = "lot-sizing-search")]
                {
                    rejected += 1;
                }
                undo.restore(current, &edit);
                continue;
            };
            if cost + EPS < best_cost {
                budget.record(cost);
                #[cfg(feature = "lot-sizing-search")]
                {
                    last_change = budget.moves();
                    budget.decision(28, 4, trial - 1);
                }
                best = Some(current.clone());
                best_cost = cost;
                if budget.construct_only() || cost <= EPS {
                    break;
                }
            }
            if cost <= working_cost + EPS {
                working_cost = cost;
            } else {
                undo.restore(current, &edit);
            }
            continue;
        }

        #[cfg(feature = "lot-sizing-search")]
        if trial.is_multiple_of(64) || use_best {
            budget.decision(26, if trial == 0 { 0 } else { 3 }, trial);
        }
        let candidate = if use_best {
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
                let edit = Edit::choose(p, last, key)?;
                let mut varied = last.clone();
                edit.apply(&mut varied);
                Some(varied)
            })
        };
        trial += 1;
        let Some(candidate) = candidate else {
            #[cfg(feature = "lot-sizing-search")]
            if restart {
                missing_constructions += 1;
            }
            continue;
        };
        #[cfg(feature = "lot-sizing-search")]
        let (candidate, optimized) = if reoptimize && trial % 64 == 2 {
            budget.decision(26, 5, trial - 1);
            // Preserve the ordinary restart trajectory, including local LP
            // improvements to a working path even before it beats the incumbent.
            let replacement = budget
                .within_share(8, |budget| quantity_cache.solve(&candidate, budget))
                .ok()
                .filter(|opt| {
                    evaluate(opt).is_ok_and(|cost| {
                        evaluate(&candidate).map_or(true, |original| cost + EPS < original)
                    })
                });
            match replacement {
                Some(opt) => (opt, true),
                None => (candidate, false),
            }
        } else {
            (candidate, false)
        };
        let Ok(cost) = evaluate(&candidate) else {
            #[cfg(feature = "lot-sizing-search")]
            {
                rejected += 1;
            }
            continue;
        };
        if cost + EPS < best_cost {
            budget.record(cost);
            #[cfg(feature = "lot-sizing-search")]
            {
                last_change = budget.moves();
                budget.decision(
                    28,
                    if optimized {
                        5
                    } else if trial == 1 {
                        0
                    } else {
                        3
                    },
                    trial - 1,
                );
            }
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
    #[cfg(feature = "lot-sizing-search")]
    {
        let reason = match budget.stop_reason() {
            "work_limit" => 1,
            "time_limit" => 2,
            "cancelled" => 3,
            _ if stagnated => 4,
            _ => 0,
        };
        budget.decision(29, missing_constructions, rejected);
        budget.decision(30, trial, reason);
        budget.decision(31, best_cost.to_bits(), budget.moves() - last_change);
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One machine, two items, three periods, every setup limit one.
    #[cfg(feature = "lot-sizing-search")]
    fn small_class() -> Problem {
        let mut p = example();
        for demands in &mut p.demands {
            demands.push(0.25);
        }
        for limits in &mut p.production_limits {
            limits.push(1.0);
        }
        let period = Period {
            capacity: 2.5,
            processing_times: vec![1.0; 2],
            setup_limits: vec![1; 2],
        };
        p.machines[0].periods = vec![period; 3];
        p
    }

    #[cfg(feature = "lot-sizing-search")]
    #[test]
    fn stagnation_exit_is_limited_to_the_small_class() {
        // One wider setup limit puts the same data outside the class. The
        // walk then uses its whole work budget.
        let mut p = small_class();
        p.machines[0].periods[0].setup_limits = vec![2, 1];
        let mut budget = Budget::new(60.0, 200_000, 41);
        let solution = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &solution).unwrap() > EPS);
        assert_eq!(budget.moves(), 200_000);
    }

    #[cfg(feature = "lot-sizing-search")]
    #[test]
    fn stagnation_requires_completed_path_search() {
        let p = small_class();
        let mut best = None;
        let mut cost = f64::INFINITY;
        let mut expired = Budget::new(0.0, 200_000, 41);
        assert_eq!(
            search::paths(&p, &mut best, &mut cost, &mut expired),
            search::PathSearch::Incomplete
        );
        let mut budget = Budget::new(10.0, 200_000, 41);
        let solution = solve(&p, None, &mut budget).unwrap().unwrap();
        assert!(check(&p, &solution).unwrap() > EPS);
        assert!((STAGNATION_MOVES..200_000).contains(&budget.moves()));
    }

    #[test]
    fn eps_demand_without_a_lot_cannot_prebuild() {
        let mut p = example();
        p.demands = vec![vec![EPS, 0.5], vec![0.5, 0.25], vec![0.0; 2]];
        p.minimum_lots = vec![0.0; 3];
        p.holding_costs.push(0.0);
        p.production_limits.push(vec![0.0; 2]);
        p.machines[0]
            .setup_times
            .iter_mut()
            .for_each(|row| row.push(0.0));
        p.machines[0].setup_times.push(vec![0.0; 3]);
        p.machines[0]
            .setup_costs
            .iter_mut()
            .for_each(|row| row.push(0.0));
        p.machines[0].setup_costs.push(vec![0.0; 3]);
        for period in &mut p.machines[0].periods {
            period.capacity = 8.0;
            period.processing_times.push(0.0);
            period.setup_limits.push(0);
        }
        let budget = Budget::new(1.0, 100, 17);
        let plan = construct(&p, 17, 1, false, &budget).unwrap();
        assert!(plan.machines[0].periods[0].iter().all(|lot| lot.item != 0));
        assert!(plan.machines[0].periods[1].iter().any(|lot| lot.item == 0));
        assert!(check(&p, &plan).is_ok());
    }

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
    fn undo_restores_transfer_between_periods_on_one_machine() {
        let mut s = Solution {
            machines: vec![MachineSchedule {
                initial_item: 0,
                periods: vec![
                    vec![Lot {
                        item: 0,
                        quantity: 0.1,
                    }],
                    vec![Lot {
                        item: 0,
                        quantity: 0.2,
                    }],
                ],
            }],
        };
        let before = serde_json::to_string(&s).unwrap();
        let edit = Edit {
            block: (0, 0),
            action: Action::Transfer {
                at: 0,
                destination: (0, 1),
                position: 0,
                existing: true,
                amount: 0.1,
            },
        };
        let mut undo = Undo::default();
        undo.remember(&s, &edit);
        edit.apply(&mut s);
        assert!(s.machines[0].periods[0].is_empty());
        undo.restore(&mut s, &edit);
        assert_eq!(serde_json::to_string(&s).unwrap(), before);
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
    fn constructs_before_a_shared_deadline_and_keeps_warm_start_on_cancel() {
        let p = Problem {
            demands: vec![vec![0.0, 3.0], vec![0.0, 1.0]],
            holding_costs: vec![2.0, 1.0],
            minimum_lots: vec![0.0; 2],
            production_limits: vec![vec![1.0, 2.0], vec![1.0, 1.0]],
            machines: vec![
                Machine {
                    periods: vec![
                        Period {
                            capacity: 1.0,
                            processing_times: vec![1.0; 2],
                            setup_limits: vec![1, 0],
                        };
                        2
                    ],
                    setup_times: vec![vec![0.0; 2]; 2],
                    setup_costs: vec![vec![0.0; 2]; 2],
                },
                Machine {
                    periods: vec![
                        Period {
                            capacity: 1.0,
                            processing_times: vec![1.0; 2],
                            setup_limits: vec![0, 1],
                        },
                        Period {
                            capacity: 1.0,
                            processing_times: vec![1.0; 2],
                            setup_limits: vec![1, 1],
                        },
                    ],
                    setup_times: vec![vec![0.0; 2]; 2],
                    setup_costs: vec![vec![0.0; 2]; 2],
                },
            ],
        };
        let mut budget = Budget::new(1.0, 100, 7).construction();
        let schedule = solve(&p, None, &mut budget).unwrap().unwrap();
        let objective = check(&p, &schedule).unwrap();
        assert!((objective - 3.0).abs() < EPS);
        let cancellation = crate::Cancellation::default();
        cancellation.cancel();
        let mut budget = Budget::new(1.0, 100, 7).with_cancellation(cancellation);
        let retained = solve(&p, Some(&schedule), &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &retained).unwrap(), objective);
        assert_eq!(budget.moves(), 0);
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
        let mut budget = Budget::new(1.0, 100, 7);
        let solution = search::quantities(&p, &path, &mut budget).unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 3.0);
        assert_eq!(solution.machines[0].periods[1][0].quantity, 0.25);
        p.machines[0].periods[0].capacity -= 0.125;
        assert!(matches!(
            search::quantities(&p, &path, &mut budget),
            Err(search::StartFailure::QuantityInfeasible)
        ));
    }

    #[cfg(feature = "lot-sizing-search")]
    #[test]
    fn repeated_setup_paths_reuse_checked_quantities_within_budget() {
        let mut p = example();
        p.machines[0].periods[0].capacity = 1.75;
        let mut path = Solution {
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
        let mut cache = search::QuantityCache::new(&p);
        let mut cold = Budget::new(1.0, 100, 7);
        let original = cache.solve(&path, &mut cold).unwrap();
        path.machines[0].periods[0].push(Lot {
            item: 1,
            quantity: 0.75,
        });
        let mut warm = Budget::new(1.0, 1, 7);
        let reused = cache.solve(&path, &mut warm).unwrap();
        assert_eq!(warm.moves(), 1);
        assert_eq!(check(&p, &reused).unwrap(), check(&p, &original).unwrap());
        assert!(matches!(
            cache.solve(&path, &mut warm),
            Err(search::StartFailure::WorkLimit)
        ));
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
        let mut budget = Budget::new(1.0, 100, 7);
        let solution = search::quantities(&p, &path, &mut budget).unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 0.5);
        p.production_limits[0][0] = 0.375;
        assert!(matches!(
            search::quantities(&p, &path, &mut budget),
            Err(search::StartFailure::QuantityInfeasible)
        ));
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
        assert_eq!(
            search::paths(&p, &mut none, &mut cost, &mut small),
            search::PathSearch::SkippedWork
        );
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

    #[test]
    fn setup_stamps_restart_cleanly_on_wrap() {
        let mut scratch = CheckScratch {
            epoch: usize::MAX,
            counts: vec![(1, 5), (usize::MAX, 2)],
            produced: Vec::new(),
        };
        scratch.next_epoch();
        assert_eq!(scratch.increment(0), 1);
        assert_eq!(scratch.increment(1), 1);
        assert_eq!(scratch.increment(0), 2);
        scratch.next_epoch();
        assert_eq!(scratch.increment(0), 1);
    }
}
