use super::{quantities, Budget, Lot, MachineSchedule, Problem, Solution, StartFailure, EPS};
use crate::project::lot_sizing::{mixed, random_unit};

const START_ATTEMPTS: u64 = 12;
const MAX_TARGETS: usize = 4096;

#[derive(Clone, Copy)]
struct Deficit {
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
fn targets(p: &Problem, key: u64, repair: Option<Repair>) -> Vec<Vec<Vec<f64>>> {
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
    slots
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
        if budget.interrupted() {
            return Err(StartFailure::Interrupted);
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
    let mut failure = StartFailure::SetupPathsExhausted;
    let mut repair = None;
    let mut base_key = key;
    let time_limit = budget.elapsed() + budget.remaining() / 8.0;
    for attempt in 0..START_ATTEMPTS {
        if budget.elapsed() >= time_limit || !budget.tick() {
            return Err(StartFailure::Interrupted);
        }
        let attempt_key = mixed(key.wrapping_add(attempt));
        let proposed = targets(p, base_key, repair);
        match path(p, proposed, repair, budget) {
            Ok((route, deficit)) => match quantities(p, &route, budget) {
                Ok(solution) => return Ok(solution),
                Err(StartFailure::QuantityInfeasible | StartFailure::SetupPathsExhausted) => {
                    failure = StartFailure::QuantityInfeasible;
                    if repair.is_none() {
                        repair = Some(Repair {
                            deficit,
                            key: attempt_key,
                        });
                        continue;
                    }
                }
                Err(reason) => return Err(reason),
            },
            Err(StartFailure::SetupPathsExhausted) => {}
            Err(reason) => return Err(reason),
        }
        base_key = attempt_key;
        repair = None;
    }
    Err(failure)
}
