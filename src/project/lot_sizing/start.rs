use super::{quantities, Budget, Lot, MachineSchedule, Problem, Solution, StartFailure, EPS};
use crate::project::lot_sizing::{mixed, random_unit};

const START_ATTEMPTS: u64 = 12;
const MAX_TARGETS: usize = 4096;
const REPAIR_PATHS: usize = 24;
const START_WORK_FLOOR: u64 = 2048;

#[derive(Clone, Copy)]
pub(super) struct Deficit {
    item: usize,
    deadline: usize,
}

#[derive(Clone, Copy)]
struct Repair {
    deficit: Deficit,
    key: u64,
}

// Cover each deadline from its most recent slots backwards. This pass creates
// targets only. Shared limits are tracked here, then enforced by the joint LP.
fn targets(
    p: &Problem,
    key: u64,
    repair: Option<Repair>,
    budget: &Budget,
) -> Result<Vec<Vec<Vec<f64>>>, StartFailure> {
    let n = p.demands.len();
    let horizon = p.demands[0].len();
    let compatible: Vec<Vec<f64>> = (0..n)
        .map(|item| {
            (0..horizon)
                .scan(0.0, |total, t| {
                    let capacity: f64 = p
                        .machines
                        .iter()
                        .filter(|m| m.periods[t].setup_limits[item] > 0)
                        .map(|m| {
                            let period = &m.periods[t];
                            let duration = period.processing_times[item];
                            if duration == 0.0 {
                                p.production_limits[item][t]
                            } else {
                                (period.capacity / duration).min(p.production_limits[item][t])
                            }
                        })
                        .sum();
                    *total += capacity.min(p.production_limits[item][t]);
                    Some(*total)
                })
                .collect()
        })
        .collect();
    let mut slots = vec![vec![vec![0.0; n]; horizon]; p.machines.len()];
    let mut limits = p.production_limits.clone();
    let mut free: Vec<Vec<_>> = p
        .machines
        .iter()
        .map(|m| m.periods.iter().map(|p| p.capacity).collect())
        .collect();
    let mut items: Vec<_> = (0..n).collect();
    for (deadline, _) in p.demands[0].iter().enumerate() {
        if let Some(reason) = StartFailure::limit(budget) {
            return Err(reason);
        }
        items.sort_by(|&a, &b| {
            let rank = |item: usize| {
                let deficit: f64 = p.demands[item][..=deadline].iter().sum();
                let priority = repair.is_some_and(|r| {
                    r.deficit.item == item && r.deficit.deadline.abs_diff(deadline) <= 1
                });
                let scarcity = compatible[item][deadline] / deficit.max(EPS);
                (!priority, scarcity)
            };
            let a = rank(a);
            let b = rank(b);
            a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
        });
        for &item in &items {
            let mut due = p.demands[item][deadline];
            for t in (0..=deadline).rev() {
                if due <= EPS {
                    break;
                }
                let mut machines: Vec<_> = (0..p.machines.len())
                    .filter(|&k| p.machines[k].periods[t].setup_limits[item] > 0)
                    .collect();
                machines.sort_by(|&a, &b| {
                    let rank = |k: usize| {
                        let period = &p.machines[k].periods[t];
                        let already = slots[k][t][item] > EPS;
                        let local_key = repair
                            .filter(|r| r.deficit.deadline.abs_diff(t) <= 1)
                            .map_or(key, |r| r.key);
                        let noise =
                            0.75 + random_unit(local_key ^ ((k as u64) << 32) ^ item as u64);
                        let capacity = free[k][t] / period.processing_times[item];
                        (already, capacity.min(due) * noise)
                    };
                    let a = rank(a);
                    let b = rank(b);
                    b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1))
                });
                for k in machines {
                    let duration = p.machines[k].periods[t].processing_times[item];
                    let capacity = if duration == 0.0 {
                        due
                    } else {
                        free[k][t] / duration
                    };
                    let quantity = capacity.min(limits[item][t]).min(due);
                    free[k][t] = (free[k][t] - duration * quantity).max(0.0);
                    limits[item][t] -= quantity;
                    slots[k][t][item] += quantity;
                    due -= quantity;
                }
            }
        }
    }
    Ok(slots)
}

fn path(
    p: &Problem,
    targets: Vec<Vec<Vec<f64>>>,
    repair: Option<Repair>,
    budget: &Budget,
) -> Result<(Solution, Deficit), StartFailure> {
    let horizon = p.demands[0].len();
    let n = p.demands.len();
    let mut machines = Vec::with_capacity(p.machines.len());
    let mut proposed = vec![vec![0.0; horizon]; n];
    for (machine, targets) in p.machines.iter().zip(targets) {
        if let Some(reason) = StartFailure::limit(budget) {
            return Err(reason);
        }
        let opening = (0..n)
            .filter(|&item| machine.periods[0].setup_limits[item] > 0)
            .max_by(|&a, &b| {
                let score = |item: usize| {
                    targets
                        .iter()
                        .enumerate()
                        .map(|(t, q)| q[item] / (t + 1) as f64)
                        .sum::<f64>()
                };
                score(a).total_cmp(&score(b))
            })
            .ok_or(StartFailure::SetupPathsExhausted)?;
        let mut state = opening;
        let mut periods = Vec::with_capacity(horizon);
        for (t, desired) in targets.iter().enumerate() {
            let period = &machine.periods[t];
            let mut time = period.capacity;
            let previous = state;
            let mut visits = Vec::new();
            let can_carry =
                |item: usize| t + 1 == horizon || machine.periods[t + 1].setup_limits[item] > 0;
            let mut items: Vec<_> = (0..n)
                .filter(|&item| item != state && desired[item] > EPS)
                .collect();
            items.sort_by(|&a, &b| {
                let rank = |item: usize| {
                    let priority = repair.is_some_and(|r| {
                        r.deficit.deadline.abs_diff(t) <= 1 && r.deficit.item == item
                    });
                    (priority, desired[item])
                };
                let a = rank(a);
                let b = rank(b);
                b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1))
            });
            let mut seen = vec![false; n];
            seen[state] = true;
            for item in items {
                let setup = machine.setup_times[state][item];
                if period.setup_limits[item] == 0 || setup > time {
                    continue;
                }
                if !can_carry(item)
                    && !(0..n).any(|exit| {
                        exit != item
                            && can_carry(exit)
                            && period.setup_limits[exit] > usize::from(seen[exit])
                            && setup + machine.setup_times[item][exit] <= time
                    })
                {
                    continue;
                }
                time -= setup;
                state = item;
                seen[item] = true;
                visits.push(Lot {
                    item,
                    quantity: 0.0,
                });
            }
            if !can_carry(state) {
                let exit = (0..n)
                    .filter(|&item| {
                        can_carry(item)
                            && period.setup_limits[item] > usize::from(seen[item])
                            && machine.setup_times[state][item] <= time
                    })
                    .min_by(|&a, &b| {
                        machine.setup_times[state][a].total_cmp(&machine.setup_times[state][b])
                    })
                    .ok_or(StartFailure::SetupPathsExhausted)?;
                time -= machine.setup_times[state][exit];
                state = exit;
                visits.push(Lot {
                    item: exit,
                    quantity: 0.0,
                });
            }
            // Estimate unmet deadlines after setup reservations. The estimates
            // nominate a period for repair and never constrain the quantity LP.
            let mut left = time;
            for item in std::iter::once(previous).chain(visits.iter().map(|lot| lot.item)) {
                let duration = period.processing_times[item];
                let quantity = if duration == 0.0 {
                    desired[item]
                } else {
                    desired[item].min(left / duration)
                };
                proposed[item][t] +=
                    quantity.min((p.production_limits[item][t] - proposed[item][t]).max(0.0));
                left = (left - quantity * duration).max(0.0);
            }
            periods.push(visits);
        }
        machines.push(MachineSchedule {
            initial_item: opening,
            periods,
        });
    }
    let mut tightest = Deficit {
        item: 0,
        deadline: 0,
    };
    let mut largest = f64::NEG_INFINITY;
    for (item, row) in proposed.iter().enumerate() {
        let mut deficit = 0.0;
        for (deadline, (&due, &quantity)) in p.demands[item].iter().zip(row).enumerate() {
            deficit += due - quantity;
            if deficit > largest {
                largest = deficit;
                tightest = Deficit { item, deadline };
            }
        }
    }
    Ok((Solution { machines }, tightest))
}

// An upper bound per item and period given the full ordered machine path.
// Reserve minima for other items only when their run starts and ends in
// this period. Runs spanning boundaries can use capacity in either period.
pub(super) fn earliest_deficit(p: &Problem, route: &Solution) -> Option<Deficit> {
    let horizon = p.demands[0].len();
    let mut upper = vec![vec![0.0; p.demands.len()]; horizon];
    for (machine, schedule) in p.machines.iter().zip(&route.machines) {
        let mut state = schedule.initial_item;
        for (t, (period, lots)) in machine.periods.iter().zip(&schedule.periods).enumerate() {
            let opening = state;
            let mut time = period.capacity;
            let mut forced = vec![0.0; p.demands.len()];
            let mut began_here = false;
            for lot in lots {
                if state != lot.item {
                    if began_here {
                        forced[state] +=
                            (p.minimum_lots[state] - EPS).max(0.0) * period.processing_times[state];
                    }
                    time -= machine.setup_times[state][lot.item];
                    state = lot.item;
                    began_here = true;
                }
            }
            let total_forced: f64 = forced.iter().sum();
            for item in std::iter::once(opening).chain(lots.iter().map(|lot| lot.item)) {
                let limit = p.production_limits[item][t] + EPS;
                let relaxed_time = time - (total_forced - forced[item]);
                let rate = period.processing_times[item];
                upper[t][item] += if rate == 0.0 {
                    limit
                } else {
                    ((relaxed_time.max(0.0) + EPS) / rate).min(limit)
                };
            }
        }
    }
    let mut balance = vec![0.0; p.demands.len()];
    for (t, row) in upper.into_iter().enumerate() {
        for (item, available) in row.into_iter().enumerate() {
            balance[item] += available.min(p.production_limits[item][t] + EPS) - p.demands[item][t];
            if balance[item] < -EPS {
                return Some(Deficit { item, deadline: t });
            }
        }
    }
    None
}

pub(super) type PathKey = Vec<Vec<Vec<usize>>>;

fn path_key(route: &Solution) -> PathKey {
    bounded_path_key(route, usize::MAX).unwrap()
}

pub(super) fn bounded_path_key(route: &Solution, mut entries: usize) -> Option<PathKey> {
    let mut key = Vec::with_capacity(route.machines.len());
    for schedule in &route.machines {
        let mut state = schedule.initial_item;
        let mut machine = vec![vec![state]];
        for lots in &schedule.periods {
            let mut visits = Vec::new();
            for lot in lots {
                entries = entries.checked_sub(1)?;
                if std::mem::replace(&mut state, lot.item) != lot.item {
                    visits.push(lot.item);
                }
            }
            machine.push(visits);
        }
        key.push(machine);
    }
    Some(key)
}

fn checked_path(
    p: &Problem,
    route: &Solution,
    passed: &mut Vec<PathKey>,
    budget: &mut Budget,
) -> Result<Solution, StartFailure> {
    let key = path_key(route);
    let duplicate = passed.contains(&key);
    budget.decision(27, u64::from(duplicate), 0);
    if duplicate {
        return Err(StartFailure::QuantityInfeasible);
    }
    let result = if earliest_deficit(p, route).is_some() {
        Err(StartFailure::QuantityInfeasible)
    } else {
        quantities(p, route, budget)
    };
    if matches!(
        result,
        Err(StartFailure::QuantityInfeasible | StartFailure::SetupPathsExhausted)
    ) {
        passed.push(key);
    }
    result
}

fn repair_neighbours(
    p: &Problem,
    base: &Solution,
    deficit: Deficit,
    passed: &mut Vec<PathKey>,
    budget: &mut Budget,
) -> Result<Solution, StartFailure> {
    let mut remaining = REPAIR_PATHS;
    let mut route = base.clone();
    let item = deficit.item;
    // Appending at an earlier slot can carry the setup through idle periods.
    // The quantity solver reconstructs the opening state downstream.
    for t in (deficit.deadline.saturating_sub(1)..=deficit.deadline).rev() {
        for (k, machine) in p.machines.iter().enumerate() {
            if machine.periods[t].setup_limits[item] == 0 {
                continue;
            }
            for position in (0..=base.machines[k].periods[t].len()).rev() {
                if remaining == 0 {
                    return Err(StartFailure::QuantityInfeasible);
                }
                if !budget.tick() {
                    return Err(StartFailure::limit(budget).unwrap_or(StartFailure::Interrupted));
                }
                remaining -= 1;
                route.machines[k].periods[t].insert(
                    position,
                    Lot {
                        item,
                        quantity: 0.0,
                    },
                );
                match checked_path(p, &route, passed, budget) {
                    Ok(solution) => return Ok(solution),
                    Err(
                        StartFailure::QuantityInfeasible
                        | StartFailure::SetupPathsExhausted
                        | StartFailure::Numerical
                        | StartFailure::SizeGuard,
                    ) => {}
                    Err(reason) => return Err(reason),
                }
                route.machines[k].periods[t].remove(position);
            }
        }
    }
    Err(StartFailure::QuantityInfeasible)
}

pub(in crate::project::lot_sizing) fn feasible_start(
    p: &Problem,
    key: u64,
    budget: &mut Budget,
) -> Result<Solution, StartFailure> {
    let horizon = p.demands[0].len();
    if p.machines.len() * horizon * p.demands.len() > MAX_TARGETS
        || p.machines.len() * horizon > super::MAX_VARIABLES
    {
        return Err(StartFailure::SizeGuard);
    }
    // Pivots are charged since accounting version 2. Keep room for one guarded
    // quantity solve at small caps, where an eighth would starve the fallback.
    budget.within_share_floor(8, START_WORK_FLOOR, |budget| attempt_start(p, key, budget))
}

fn attempt_start(p: &Problem, key: u64, budget: &mut Budget) -> Result<Solution, StartFailure> {
    let mut failure = StartFailure::SetupPathsExhausted;
    let mut repair = None;
    let mut base_key = key;
    let mut proven = Vec::new();
    let mut neighbour = None;
    for attempt in 0..START_ATTEMPTS {
        if !budget.tick() {
            return Err(StartFailure::limit(budget).unwrap_or(StartFailure::Interrupted));
        }
        let attempt_key = mixed(key.wrapping_add(attempt));
        let proposed = targets(p, base_key, repair, budget)?;
        match path(p, proposed, repair, budget) {
            Ok((route, estimate)) => match checked_path(p, &route, &mut proven, budget) {
                Ok(solution) => return Ok(solution),
                Err(StartFailure::QuantityInfeasible | StartFailure::SetupPathsExhausted) => {
                    failure = StartFailure::QuantityInfeasible;
                    let deficit = earliest_deficit(p, &route).unwrap_or(estimate);
                    if repair.is_none() {
                        neighbour.get_or_insert((route, deficit));
                        repair = Some(Repair {
                            deficit,
                            key: attempt_key,
                        });
                        continue;
                    }
                }
                Err(reason @ (StartFailure::Numerical | StartFailure::SizeGuard)) => {
                    failure = reason
                }
                Err(reason) => return Err(reason),
            },
            Err(StartFailure::SetupPathsExhausted) => {}
            Err(reason) => return Err(reason),
        }
        base_key = attempt_key;
        repair = None;
    }
    if let Some((route, deficit)) = neighbour {
        match repair_neighbours(p, &route, deficit, &mut proven, budget) {
            Ok(solution) => return Ok(solution),
            Err(StartFailure::QuantityInfeasible) => {}
            Err(reason) => return Err(reason),
        }
    }
    Err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::project::lot_sizing::{check, Machine, Period};

    #[test]
    fn neighbour_repair_can_carry_a_setup_to_a_blocked_deadline() {
        let p = Problem {
            demands: vec![vec![0.0, 0.0], vec![0.0, 1.0]],
            holding_costs: vec![1.0, 1.0],
            minimum_lots: vec![0.0, 1.0],
            production_limits: vec![vec![1.0; 2]; 2],
            machines: vec![Machine {
                periods: vec![
                    Period {
                        capacity: 1.0,
                        processing_times: vec![1.0; 2],
                        setup_limits: vec![1; 2],
                    },
                    Period {
                        capacity: 1.0,
                        processing_times: vec![1.0; 2],
                        setup_limits: vec![1; 2],
                    },
                ],
                setup_times: vec![vec![0.0, 1.0], vec![1.0, 0.0]],
                setup_costs: vec![vec![0.0, 2.0], vec![2.0, 0.0]],
            }],
        };
        let route = Solution {
            machines: vec![MachineSchedule {
                initial_item: 0,
                periods: vec![vec![], vec![]],
            }],
        };
        let deficit = earliest_deficit(&p, &route).unwrap();
        assert_eq!((deficit.item, deficit.deadline), (1, 1));
        let mut budget = Budget::new(60.0, 512, 0);
        let repaired =
            repair_neighbours(&p, &route, deficit, &mut Vec::new(), &mut budget).unwrap();
        assert_eq!(check(&p, &repaired).unwrap(), 2.0);
        assert!(repaired.machines[0].periods[0]
            .iter()
            .any(|lot| lot.item == 1));
    }
}
