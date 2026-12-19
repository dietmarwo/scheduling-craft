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
    WorkLimit,
    TimeLimit,
    Cancelled,
}

impl StartFailure {
    fn limit(budget: &Budget) -> Option<Self> {
        match budget.stop_reason() {
            "work_limit" => Some(Self::WorkLimit),
            "time_limit" => Some(Self::TimeLimit),
            "cancelled" => Some(Self::Cancelled),
            _ => None,
        }
    }

    pub(super) fn event_code(self) -> u64 {
        match self {
            Self::WorkLimit | Self::TimeLimit | Self::Cancelled => Self::Interrupted as u64,
            other => other as u64,
        }
    }
}

const MAX_VARIABLES: usize = 96;
const MAX_CONSTRAINTS: usize = 768;
const PATH_NODES: usize = 4096;
// Bound enumeration by the same fraction of remaining time and work.
const PATH_SHARE: u64 = 16;
const CACHED_PATHS: usize = 16;

type QuantityResult = Result<Solution, StartFailure>;

/// Reuse the exact quantity optimum for a previously solved canonical setup
/// path. Only LP results for this solve's unchanged problem can enter the cache.
pub(super) struct QuantityCache<'a> {
    problem: &'a Problem,
    entries: std::collections::VecDeque<(start::PathKey, QuantityResult)>,
}

impl<'a> QuantityCache<'a> {
    pub(super) fn new(problem: &'a Problem) -> Self {
        Self {
            problem,
            entries: std::collections::VecDeque::new(),
        }
    }

    pub(super) fn solve(&mut self, path: &Solution, budget: &mut Budget) -> QuantityResult {
        let p = self.problem;
        let horizon = p.demands[0].len();
        if !model_fits(p, horizon) || budget.stopped() {
            return quantities(p, path, budget);
        }
        let Some(key) = start::bounded_path_key(path, MAX_VARIABLES) else {
            return quantities(p, path, budget);
        };
        if let Some(index) = self.entries.iter().position(|(stored, _)| *stored == key) {
            if !budget.tick() {
                return Err(StartFailure::limit(budget).unwrap_or(StartFailure::Interrupted));
            }
            let entry = self.entries.remove(index).unwrap();
            let outcome = entry.1.clone();
            self.entries.push_back(entry);
            budget.decision(32, index as u64, 0);
            budget.decision(
                23,
                outcome.as_ref().err().map_or(0, |reason| *reason as u64),
                0,
            );
            return outcome;
        }
        let result = quantities(p, path, budget);
        if matches!(
            result,
            Ok(_) | Err(StartFailure::QuantityInfeasible | StartFailure::SetupPathsExhausted)
        ) {
            if self.entries.len() == CACHED_PATHS {
                self.entries.pop_front();
            }
            self.entries.push_back((key, result.clone()));
        }
        result
    }
}

fn model_fits(p: &Problem, horizon: usize) -> bool {
    let n = p.demands.len();
    let machine_periods = p.machines.len() * horizon;
    2 * n * horizon + n + machine_periods <= MAX_CONSTRAINTS && machine_periods <= MAX_VARIABLES
}

pub(super) fn quantities(
    p: &Problem,
    path: &Solution,
    budget: &mut Budget,
) -> Result<Solution, StartFailure> {
    let result = solve_quantities(p, path, p.demands[0].len(), None, budget);
    budget.decision(
        23,
        result.as_ref().err().map_or(0, |reason| *reason as u64),
        0,
    );
    result
}

/// Add one production variable for each contiguous item visit in each period.
/// A visit that spans periods has separate variables and shares one minimum.
fn solve_quantities(
    p: &Problem,
    path: &Solution,
    horizon: usize,
    prefix_demands: Option<&[Vec<f64>]>,
    budget: &mut Budget,
) -> Result<Solution, StartFailure> {
    let n = p.demands.len();
    let demands = prefix_demands.unwrap_or(&p.demands);
    let machine_periods = p.machines.len() * horizon;
    if !model_fits(p, horizon) {
        return Err(StartFailure::SizeGuard);
    }

    if let Some(reason) = StartFailure::limit(budget) {
        return Err(reason);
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
            for (offset, item) in std::iter::once(state)
                .chain(lots.iter().map(|lot| lot.item))
                .enumerate()
            {
                // Repeated entries compress to one variable. A long warm path
                // can therefore require many visits before the next LP pivot.
                if offset > 0 && offset.is_multiple_of(256) {
                    if let Some(reason) = StartFailure::limit(budget) {
                        return Err(reason);
                    }
                }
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
        // A prefix's final run may meet its minimum in a later period.
        if prefix_demands.is_none() && !opened && p.minimum_lots[state] > 0.0 {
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
            demand += demands[item][t];
            constraints.push((prefix.clone(), -demand));
        }
        // Even a prefix can never produce more than the full horizon needs.
        let total = if prefix_demands.is_some() {
            p.demands[item].iter().sum()
        } else {
            demand
        };
        constraints.push((prefix.into_iter().map(|a| -a).collect(), total));
    }
    if constraints.len() > MAX_CONSTRAINTS {
        return Err(StartFailure::SizeGuard);
    }
    let quantities = linear::solve(constraints, &objective, prefix_demands.is_none(), budget)?;
    for (lot, quantity) in route
        .machines
        .iter_mut()
        .flat_map(|machine| machine.periods.iter_mut().flatten())
        .zip(quantities)
    {
        lot.quantity = quantity;
    }
    if prefix_demands.is_none() {
        check(p, &route).map_err(|_| StartFailure::Numerical)?;
    }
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
    budget.within_share(PATH_SHARE, |budget| enumerate(p, best, cost, budget))
}

fn enumerate(
    p: &Problem,
    best: &mut Option<Solution>,
    cost: &mut f64,
    budget: &mut Budget,
) -> PathSearch {
    let horizon = p.demands[0].len();
    let mut search = Enumeration {
        p,
        horizon,
        best,
        cost,
        budget,
        unresolved: false,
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
    if let Some(reason) = StartFailure::limit(search.budget) {
        search.budget.decision(22, reason as u64, 2);
    }
    if search.nodes < PATH_NODES && !search.budget.stopped() && !search.unresolved {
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
    unresolved: bool,
    nodes: usize,
    path: Solution,
}

impl Enumeration<'_> {
    fn open(&mut self, k: usize, cost: f64) {
        if k == self.p.machines.len() {
            if start::earliest_deficit(self.p, &self.path).is_some() {
                return;
            }
            self.budget.decision(26, 2, 0);
            match quantities(self.p, &self.path, self.budget) {
                Ok(candidate) => match check(self.p, &candidate) {
                    Ok(candidate_cost) if candidate_cost + EPS < *self.cost => {
                        *self.cost = candidate_cost;
                        *self.best = Some(candidate);
                        self.budget.record(candidate_cost);
                    }
                    Ok(_) => {}
                    Err(_) => self.unresolved = true,
                },
                Err(StartFailure::QuantityInfeasible | StartFailure::SetupPathsExhausted) => {}
                Err(_) => self.unresolved = true,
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
        self.nodes == PATH_NODES || self.budget.stopped() || *self.cost <= EPS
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

#[path = "beam.rs"]
mod beam;
pub(super) use beam::recover;
