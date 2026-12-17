use super::{check, Budget, Lot, MachineSchedule, Problem, Solution, EPS};

#[path = "linear.rs"]
mod linear;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StartFailure {
    SetupPathsExhausted = 1,
    QuantityInfeasible,
    SizeGuard,
    Numerical,
    Interrupted,
}

const MAX_VARIABLES: usize = 96;
const MAX_CONSTRAINTS: usize = 768;
const PATH_NODES: usize = 4096;
// The enumeration runs before the local search and must not starve it. Start it
// only when it can use at most this fraction of the remaining moves, and stop it
// after the same fraction of the remaining time.
const PATH_SHARE: u64 = 16;

/// Add one production variable for each contiguous item visit in each period.
/// A visit that spans periods has separate variables and shares one minimum.
pub(super) fn quantities(
    p: &Problem,
    path: &Solution,
    budget: &Budget,
) -> Result<Solution, StartFailure> {
    let n = p.demands.len();
    let horizon = p.demands[0].len();
    let machine_periods = p.machines.len() * horizon;
    if 2 * n * horizon + n + machine_periods > MAX_CONSTRAINTS || machine_periods > MAX_VARIABLES {
        return Err(StartFailure::SizeGuard);
    }

    if budget.interrupted() {
        return Err(StartFailure::Interrupted);
    }

    let mut capacity = Vec::with_capacity(machine_periods);
    let mut minimum = Vec::new();
    let mut production = vec![Vec::new(); n * horizon];
    let mut objective = Vec::new();
    let mut route = Solution {
        machines: Vec::new(),
    };
    for (machine, schedule) in p.machines.iter().zip(&path.machines) {
        let mut state = schedule.initial_item;
        let mut run = Vec::new();
        let mut opened = true;
        let mut visits = MachineSchedule {
            initial_item: state,
            periods: Vec::with_capacity(horizon),
        };
        for (t, (period, lots)) in machine.periods.iter().zip(&schedule.periods).enumerate() {
            let mut counts = vec![0; n];
            let mut time_left = period.capacity;
            let mut coefficients = Vec::new();
            let mut period_visits = Vec::new();
            for item in std::iter::once(state).chain(lots.iter().map(|lot| lot.item)) {
                if period_visits
                    .last()
                    .is_some_and(|lot: &Lot| lot.item == item)
                {
                    continue;
                }
                counts[item] += 1;
                if counts[item] > period.setup_limits[item] {
                    return Err(StartFailure::SetupPathsExhausted);
                }
                if item != state {
                    if !opened && p.minimum_lots[state] > 0.0 {
                        minimum.push((std::mem::take(&mut run), p.minimum_lots[state]));
                    } else {
                        run.clear();
                    }
                    time_left -= machine.setup_times[state][item];
                    state = item;
                    opened = false;
                }
                let index = objective.len();
                if index == MAX_VARIABLES {
                    return Err(StartFailure::SizeGuard);
                }
                run.push(index);
                coefficients.push((index, period.processing_times[item]));
                production[item * horizon + t].push(index);
                objective.push(-p.holding_costs[item] * (horizon - t - 1) as f64);
                period_visits.push(Lot {
                    item,
                    quantity: 0.0,
                });
            }
            if time_left < -EPS {
                return Err(StartFailure::SetupPathsExhausted);
            }
            capacity.push((coefficients, time_left.max(0.0)));
            visits.periods.push(period_visits);
        }
        if !opened && p.minimum_lots[state] > 0.0 {
            minimum.push((run, p.minimum_lots[state]));
        }
        route.machines.push(visits);
    }

    let variables = objective.len();
    let mut constraints = Vec::new();
    for (entries, bound) in capacity {
        let mut row = vec![0.0; variables];
        for (index, coefficient) in entries {
            row[index] = coefficient;
        }
        constraints.push((row, bound));
    }
    for (indices, quantity) in minimum {
        let mut row = vec![0.0; variables];
        for index in indices {
            row[index] = -1.0;
        }
        constraints.push((row, -quantity));
    }
    for item in 0..n {
        let mut demand = 0.0;
        let mut prefix = vec![0.0; variables];
        for t in 0..horizon {
            let mut row = vec![0.0; variables];
            for &index in &production[item * horizon + t] {
                row[index] = 1.0;
                prefix[index] = -1.0;
            }
            if !production[item * horizon + t].is_empty() {
                constraints.push((row, p.production_limits[item][t]));
            }
            demand += p.demands[item][t];
            constraints.push((prefix.clone(), -demand));
        }
        constraints.push((prefix.into_iter().map(|a| -a).collect(), demand));
    }
    if constraints.len() > MAX_CONSTRAINTS {
        return Err(StartFailure::SizeGuard);
    }
    let quantities = linear::maximize(constraints, &objective, budget)?;
    for (lot, quantity) in route
        .machines
        .iter_mut()
        .flat_map(|machine| machine.periods.iter_mut().flatten())
        .zip(quantities)
    {
        lot.quantity = quantity;
    }
    check(p, &route).map_err(|_| StartFailure::Numerical)?;
    Ok(route)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum PathSearch {
    SkippedWork,
    Incomplete,
    Exhausted,
}

pub(super) fn paths(
    p: &Problem,
    best: &mut Option<Solution>,
    cost: &mut f64,
    budget: &mut Budget,
) -> PathSearch {
    let n = p.demands.len();
    let horizon = p.demands[0].len();
    // Below the share, skip enumeration and quantity reoptimization alike so that
    // a small work cap keeps the default local-search trajectory.
    if budget.remaining_moves() / PATH_SHARE < PATH_NODES as u64 {
        return PathSearch::SkippedWork;
    }
    // Limit recursion depth and avoid enumerating an unbounded setup alphabet.
    if n * p.machines.len() * horizon > 64 || budget.stopped() {
        return PathSearch::Incomplete;
    }
    let max_visits = p
        .machines
        .iter()
        .flat_map(|machine| &machine.periods)
        .flat_map(|period| &period.setup_limits)
        .fold(0usize, |total, &count| total.saturating_add(count));
    if max_visits > 48 {
        return PathSearch::Incomplete;
    }
    let deadline = budget.elapsed() + budget.remaining() / PATH_SHARE as f64;
    let mut search = Enumeration {
        p,
        horizon,
        best,
        cost,
        budget,
        deadline,
        nodes: 0,
        path: Solution {
            machines: vec![
                MachineSchedule {
                    initial_item: 0,
                    periods: vec![Vec::new(); horizon],
                };
                p.machines.len()
            ],
        },
    };
    search.open(0, 0.0);
    if search.nodes < PATH_NODES && !search.budget.stopped() && search.budget.elapsed() < deadline {
        PathSearch::Exhausted
    } else {
        PathSearch::Incomplete
    }
}

struct Enumeration<'a> {
    p: &'a Problem,
    horizon: usize,
    best: &'a mut Option<Solution>,
    cost: &'a mut f64,
    budget: &'a mut Budget,
    deadline: f64,
    nodes: usize,
    path: Solution,
}

impl Enumeration<'_> {
    fn open(&mut self, k: usize, cost: f64) {
        if k == self.p.machines.len() {
            if let Ok(candidate) = quantities(self.p, &self.path, self.budget) {
                if let Ok(candidate_cost) = check(self.p, &candidate) {
                    if candidate_cost + EPS < *self.cost {
                        *self.cost = candidate_cost;
                        *self.best = Some(candidate);
                        self.budget.record(candidate_cost);
                    }
                }
            }
            return;
        }
        for item in 0..self.p.demands.len() {
            self.path.machines[k].initial_item = item;
            self.period(k, 0, item, cost);
            if self.finished() {
                break;
            }
        }
    }

    fn finished(&self) -> bool {
        self.nodes == PATH_NODES
            || self.budget.stopped()
            || *self.cost <= EPS
            || self.budget.elapsed() >= self.deadline
    }

    fn period(&mut self, k: usize, t: usize, state: usize, cost: f64) {
        let period = &self.p.machines[k].periods[t];
        if self.finished() || period.setup_limits[state] == 0 {
            return;
        }
        let mut counts = vec![0; self.p.demands.len()];
        counts[state] = 1;
        self.extend(k, t, state, &mut counts, 0.0, cost);
    }

    fn extend(
        &mut self,
        k: usize,
        t: usize,
        state: usize,
        counts: &mut [usize],
        setup_time: f64,
        cost: f64,
    ) {
        if self.finished() || cost >= *self.cost || !self.budget.tick() {
            return;
        }
        self.nodes += 1;
        if t + 1 == self.horizon {
            self.open(k + 1, cost);
        } else {
            self.period(k, t + 1, state, cost);
        }
        let machine = &self.p.machines[k];
        let period = &machine.periods[t];
        for item in 0..counts.len() {
            if self.finished() {
                break;
            }
            if item == state || counts[item] >= period.setup_limits[item] {
                continue;
            }
            let new_time = setup_time + machine.setup_times[state][item];
            let new_cost = cost + machine.setup_costs[state][item];
            if new_time > period.capacity + EPS || new_cost >= *self.cost {
                continue;
            }
            counts[item] += 1;
            self.path.machines[k].periods[t].push(Lot {
                item,
                quantity: 0.0,
            });
            self.extend(k, t, item, counts, new_time, new_cost);
            self.path.machines[k].periods[t].pop();
            counts[item] -= 1;
        }
    }
}

#[path = "start.rs"]
mod start;
pub(super) use start::feasible_start;
