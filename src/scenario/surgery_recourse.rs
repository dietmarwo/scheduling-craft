//! Stochastic suite and room openings with operating-time cancellation recourse.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const EPS: f64 = 1e-8;
/// Largest total number of rooms across all suites.
pub const MAX_ROOMS: usize = 1_000_000;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub day: usize,
    pub rooms: usize,
    pub capacity: f64,
    pub opening_cost: f64,
    pub room_cost: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Patient {
    pub mandatory: bool,
    pub scheduling_costs: Vec<f64>,
    pub postponement_cost: f64,
    pub cancellation_cost: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub days: usize,
    pub suites: Vec<Suite>,
    pub patients: Vec<Patient>,
    pub scenarios: Vec<Vec<f64>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub open_suites: Vec<bool>,
    pub open_rooms: Vec<bool>,
    pub assignment: Vec<Option<usize>>,
    pub performed: Vec<Vec<bool>>,
}

fn nonnegative(x: f64) -> bool {
    x.is_finite() && x >= 0.0
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.days == 0 || p.scenarios.is_empty() {
        return Err("a planning horizon and scenarios are required".into());
    }
    p.suites.iter().try_fold(0usize, |count, suite| {
        if suite.day >= p.days
            || ![suite.capacity, suite.opening_cost, suite.room_cost]
                .into_iter()
                .all(nonnegative)
        {
            return Err("invalid suite capacity, day or opening costs");
        }
        count
            .checked_add(suite.rooms)
            .filter(|&total| total <= MAX_ROOMS)
            .ok_or("the suites may hold at most 1,000,000 rooms in total")
    })?;
    for patient in &p.patients {
        if patient.scheduling_costs.len() != p.days
            || !patient.scheduling_costs.iter().all(|x| x.is_finite())
            || !nonnegative(patient.postponement_cost)
            || !nonnegative(patient.cancellation_cost)
        {
            return Err("invalid patient cost data".into());
        }
    }
    for durations in &p.scenarios {
        if durations.len() != p.patients.len() || !durations.iter().copied().all(nonnegative) {
            return Err("invalid scenario durations".into());
        }
    }
    Ok(())
}

fn room_suites(p: &Problem) -> Vec<usize> {
    p.suites
        .iter()
        .enumerate()
        .flat_map(|(i, s)| std::iter::repeat_n(i, s.rooms))
        .collect()
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    let suites = room_suites(p);
    if s.open_suites.len() != p.suites.len()
        || s.open_rooms.len() != suites.len()
        || s.assignment.len() != p.patients.len()
        || s.performed.len() != p.scenarios.len()
    {
        return Err("incomplete opening, assignment or scenario decisions".into());
    }
    let mut objective = p
        .suites
        .iter()
        .zip(&s.open_suites)
        .filter(|(_, open)| **open)
        .map(|(suite, _)| suite.opening_cost)
        .sum::<f64>();
    for (&suite, &open) in suites.iter().zip(&s.open_rooms) {
        if open {
            if !s.open_suites[suite] {
                return Err("room open inside a closed suite".into());
            }
            objective += p.suites[suite].room_cost;
        }
    }
    for (j, (patient, assigned)) in p.patients.iter().zip(&s.assignment).enumerate() {
        if let Some(room) = assigned {
            if !s.open_rooms.get(*room).copied().unwrap_or(false) {
                return Err(format!("patient {j} assigned to a closed or unknown room"));
            }
            objective += patient.scheduling_costs[p.suites[suites[*room]].day];
        } else if patient.mandatory {
            return Err(format!("mandatory patient {j} postponed"));
        } else {
            objective += patient.postponement_cost;
        }
    }
    let mut cancellations = 0.0;
    for (durations, performed) in p.scenarios.iter().zip(&s.performed) {
        if performed.len() != p.patients.len() {
            return Err("incomplete scenario performance decisions".into());
        }
        let mut load = vec![0.0; suites.len()];
        for (j, (&t, &keep)) in durations.iter().zip(performed).enumerate() {
            if keep {
                let room = s.assignment[j].ok_or("performed patient was postponed")?;
                load[room] += t;
            } else if s.assignment[j].is_some() {
                cancellations += p.patients[j].cancellation_cost;
            }
        }
        for (&used, &suite) in load.iter().zip(&suites) {
            if used > p.suites[suite].capacity + EPS {
                return Err("scenario room capacity exceeded".into());
            }
        }
    }
    objective += cancellations / p.scenarios.len() as f64;
    objective
        .is_finite()
        .then_some(objective)
        .ok_or_else(|| "nonfinite surgery cost".into())
}

#[derive(Clone, Copy)]
struct State {
    duration: f64,
    kept: f64,
    trace: Option<usize>,
}

#[derive(Default)]
struct Frontier {
    states: Vec<State>,
    next: Vec<State>,
    traces: Vec<(usize, Option<usize>)>,
}

fn knapsack<const WITNESS: bool>(
    p: &Problem,
    assigned: &[usize],
    durations: &[f64],
    capacity: f64,
    scratch: &mut Frontier,
) -> Option<(f64, Vec<usize>)> {
    let total_value = assigned
        .iter()
        .map(|&j| p.patients[j].cancellation_cost)
        .sum::<f64>();
    if assigned.iter().map(|&j| durations[j]).sum::<f64>() <= capacity + EPS {
        let selected = if WITNESS {
            assigned.to_vec()
        } else {
            Vec::new()
        };
        return Some((0.0, selected));
    }
    let Frontier {
        states,
        next,
        traces,
    } = scratch;
    states.clear();
    next.clear();
    traces.clear();
    states.push(State {
        duration: 0.0,
        kept: 0.0,
        trace: None,
    });
    for &j in assigned {
        let duration = durations[j];
        let value = p.patients[j].cancellation_cost;
        if duration > capacity + EPS || value == 0.0 {
            continue;
        }
        let mut additions = states
            .iter()
            .take_while(|state| state.duration + duration <= capacity + EPS)
            .peekable();
        let mut previous = states.iter().peekable();
        next.clear();
        next.reserve(states.len());
        let mut best = -1.0;
        while previous.peek().is_some() || additions.peek().is_some() {
            let take = match (previous.peek(), additions.peek()) {
                (None, _) => true,
                (_, None) => false,
                (Some(a), Some(b)) => {
                    a.duration > b.duration + duration
                        || (a.duration == b.duration + duration && a.kept < b.kept + value)
                }
            };
            let mut state = if take {
                let b = additions.next().unwrap();
                State {
                    duration: b.duration + duration,
                    kept: b.kept + value,
                    trace: b.trace,
                }
            } else {
                *previous.next().unwrap()
            };
            if state.kept > best {
                if WITNESS && take {
                    traces.push((j, state.trace));
                    state.trace = Some(traces.len() - 1);
                }
                best = state.kept;
                next.push(state);
            }
        }
        if next.len() > 100_000 || traces.len() > 1_000_000 {
            return None;
        }
        std::mem::swap(states, next);
    }
    let best = states.last().unwrap();
    let mut selected = Vec::new();
    let mut index = best.trace;
    while let Some(i) = index {
        let (j, parent) = traces[i];
        selected.push(j);
        index = parent;
    }
    Some((total_value - best.kept, selected))
}

fn witness(p: &Problem, suites: &[usize], bins: &[Vec<usize>]) -> Option<Solution> {
    let mut solution = Solution {
        open_suites: vec![false; p.suites.len()],
        open_rooms: vec![false; bins.len()],
        assignment: vec![None; p.patients.len()],
        performed: vec![vec![false; p.patients.len()]; p.scenarios.len()],
    };
    let mut scratch = Frontier::default();
    for (r, patients) in bins.iter().enumerate() {
        if patients.is_empty() {
            continue;
        }
        let suite = suites[r];
        solution.open_suites[suite] = true;
        solution.open_rooms[r] = true;
        for &j in patients {
            solution.assignment[j] = Some(r);
        }
        for (durations, row) in p.scenarios.iter().zip(&mut solution.performed) {
            let (_, keep) = knapsack::<true>(
                p,
                patients,
                durations,
                p.suites[suite].capacity,
                &mut scratch,
            )?;
            for j in keep {
                row[j] = true;
            }
        }
    }
    Some(solution)
}

type Cache = HashMap<(u64, Vec<usize>), f64>;

fn room_cost(p: &Problem, capacity: f64, patients: &[usize], cache: &mut Cache) -> Option<f64> {
    if patients.is_empty() {
        return Some(0.0);
    }
    let key = (capacity.to_bits(), patients.to_vec());
    if let Some(&cached) = cache.get(&key) {
        return Some(cached);
    }
    let mut scratch = Frontier::default();
    let cancellations = p.scenarios.iter().try_fold(0.0, |total, durations| {
        knapsack::<false>(p, patients, durations, capacity, &mut scratch)
            .map(|(cost, _)| total + cost)
    })? / p.scenarios.len() as f64;
    if cache.len() < 50_000 {
        cache.insert(key, cancellations);
    }
    Some(cancellations)
}

fn deterministic_delta(
    p: &Problem,
    j: usize,
    target: usize,
    suites: &[usize],
    bins: &[Vec<usize>],
    occupied: &[usize],
) -> f64 {
    let s = suites[target];
    let suite = &p.suites[s];
    p.patients[j].scheduling_costs[suite.day]
        + if bins[target].is_empty() {
            suite.room_cost
        } else {
            0.0
        }
        + if occupied[s] == 0 {
            suite.opening_cost
        } else {
            0.0
        }
}

fn random(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 32
}

fn local(
    p: &Problem,
    suites: &[usize],
    bins: &mut [Vec<usize>],
    budget: &mut Budget,
    cache: &mut Cache,
    state: &mut u64,
    best: &mut Option<(f64, Solution)>,
) -> Result<(), String> {
    let mut occupied = vec![0; p.suites.len()];
    let mut sites = vec![None; p.patients.len()];
    for (r, bin) in bins.iter().enumerate() {
        occupied[suites[r]] += usize::from(!bin.is_empty());
        for &j in bin {
            sites[j] = Some(r);
        }
    }
    let mut order: Vec<_> = (0..p.patients.len()).collect();
    order.sort_unstable_by(|&a, &b| {
        let cost = |j: usize| {
            p.patients[j]
                .scheduling_costs
                .iter()
                .copied()
                .fold(f64::INFINITY, f64::min)
                - p.patients[j].postponement_cost
        };
        cost(a).total_cmp(&cost(b)).then(a.cmp(&b))
    });
    for pass in 0..8 {
        if pass > 0 {
            for i in (1..order.len()).rev() {
                order.swap(i, random(state) as usize % (i + 1));
            }
        }
        let mut changed = false;
        for &j in &order {
            let from = sites[j];
            let mut original_cost = p.patients[j].postponement_cost;
            if let Some(r) = from {
                let s = suites[r];
                let capacity = p.suites[s].capacity;
                let Some(previous) = room_cost(p, capacity, &bins[r], cache) else {
                    continue;
                };
                bins[r].retain(|&patient| patient != j);
                occupied[s] -= usize::from(bins[r].is_empty());
                let remainder = room_cost(p, capacity, &bins[r], cache).unwrap_or(previous);
                original_cost =
                    deterministic_delta(p, j, r, suites, bins, &occupied) + previous - remainder;
            }
            let mut selected = from;
            let mut value = original_cost;
            if !p.patients[j].mandatory && p.patients[j].postponement_cost < value - EPS {
                selected = None;
                value = p.patients[j].postponement_cost;
            }
            let mut empty = vec![false; p.suites.len()];
            for r in 0..bins.len() {
                let s = suites[r];
                if Some(r) == from || (bins[r].is_empty() && std::mem::replace(&mut empty[s], true))
                {
                    continue;
                }
                if !budget.tick() {
                    break;
                }
                let fixed = deterministic_delta(p, j, r, suites, bins, &occupied);
                if fixed >= value - EPS {
                    continue;
                }
                let capacity = p.suites[s].capacity;
                let Some(base) = room_cost(p, capacity, &bins[r], cache) else {
                    continue;
                };
                let mut augmented = bins[r].clone();
                augmented.insert(augmented.partition_point(|&x| x < j), j);
                if let Some(cost) = room_cost(p, capacity, &augmented, cache) {
                    let price = fixed + cost - base;
                    if price < value - EPS {
                        selected = Some(r);
                        value = price;
                    }
                }
            }
            sites[j] = selected;
            changed |= selected != from;
            if let Some(r) = selected {
                occupied[suites[r]] += usize::from(bins[r].is_empty());
                let i = bins[r].partition_point(|&x| x < j);
                bins[r].insert(i, j);
            }
            if budget.stopped() {
                break;
            }
        }
        if let Some(solution) = witness(p, suites, bins) {
            let cost = check(p, &solution)?;
            if best.as_ref().is_none_or(|(v, _)| cost < *v) {
                budget.record(cost);
                *best = Some((cost, solution));
            }
        }
        if !changed || budget.stopped() {
            break;
        }
    }
    Ok(())
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let suites = room_suites(p);
    if suites.is_empty() && p.patients.iter().any(|pt| pt.mandatory) {
        return Ok(None);
    }
    let mut best = start
        .map(|s| check(p, s).map(|cost| (cost, s.clone())))
        .transpose()?;
    let mut cache = Cache::new();
    let mut state = budget.seed();
    for attempt in 0..128 {
        if !budget.tick() {
            break;
        }
        let mut bins = vec![Vec::new(); suites.len()];
        if attempt % 2 == 1 && best.is_some() {
            if let Some((_, current)) = &best {
                for (j, &r) in current.assignment.iter().enumerate() {
                    if let Some(r) = r {
                        bins[r].push(j);
                    }
                }
                // Remove a random subset of optional patients before reinsertion.
                for bin in &mut bins {
                    bin.retain(|&j| {
                        p.patients[j].mandatory || !random(&mut state).is_multiple_of(5)
                    });
                }
            }
        } else {
            for (j, patient) in p.patients.iter().enumerate().filter(|(_, x)| x.mandatory) {
                let average =
                    p.scenarios.iter().map(|row| row[j]).sum::<f64>() / p.scenarios.len() as f64;
                let room = (0..suites.len())
                    .map(|r| {
                        let suite = &p.suites[suites[r]];
                        let overhead = suite.opening_cost
                            + suite.room_cost
                            + patient.scheduling_costs[suite.day];
                        let noise = if attempt == 0 {
                            0.0
                        } else {
                            random(&mut state) as f64 / f64::from(u32::MAX) * suite.room_cost
                        };
                        (
                            bins[r].len(),
                            overhead
                                + average * patient.cancellation_cost / suite.capacity.max(1.0)
                                + noise,
                            r,
                        )
                    })
                    .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)))
                    .unwrap()
                    .2;
                bins[room].push(j);
            }
        }
        if attempt == 0 {
            if let Some(solution) = witness(p, &suites, &bins) {
                let cost = check(p, &solution)?;
                if best.as_ref().is_none_or(|(v, _)| cost < *v) {
                    budget.record(cost);
                    best = Some((cost, solution));
                }
            }
            if budget.construct_only() {
                break;
            }
        }
        local(
            p, &suites, &mut bins, budget, &mut cache, &mut state, &mut best,
        )?;
    }
    Ok(best.map(|(_, solution)| solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reused_frontier_resets_witness_trace_and_cost() {
        let mut p = example();
        let mut reused = Frontier::default();
        for zero in [false, true] {
            if zero {
                p.patients[0].cancellation_cost = 0.0;
            }
            for durations in [
                [2.5, 2.5],
                [2.5, 2.5 + EPS / 2.0],
                [2.5, 2.5 + 2.0 * EPS],
                [0.0, 8.0],
            ] {
                for assigned in [&[0, 1][..], &[1, 0][..], &[1][..], &[][..]] {
                    let witness =
                        knapsack::<true>(&p, assigned, &durations, 5.0, &mut Frontier::default());
                    assert_eq!(
                        witness,
                        knapsack::<true>(&p, assigned, &durations, 5.0, &mut reused)
                    );
                    let cost =
                        knapsack::<false>(&p, assigned, &durations, 5.0, &mut Frontier::default());
                    assert_eq!(
                        cost,
                        knapsack::<false>(&p, assigned, &durations, 5.0, &mut reused)
                    );
                }
            }
        }
    }

    fn example() -> Problem {
        Problem {
            days: 1,
            suites: vec![Suite {
                day: 0,
                rooms: 1,
                capacity: 5.0,
                opening_cost: 1.0,
                room_cost: 1.0,
            }],
            patients: vec![
                Patient {
                    mandatory: true,
                    scheduling_costs: vec![-12.0],
                    postponement_cost: 0.0,
                    cancellation_cost: 7.0,
                },
                Patient {
                    mandatory: false,
                    scheduling_costs: vec![-12.0],
                    postponement_cost: 2.0,
                    cancellation_cost: 3.0,
                },
            ],
            scenarios: vec![vec![3.0, 2.0], vec![4.0, 2.0]],
        }
    }

    #[test]
    fn exact_recourse_and_signed_expectation() {
        let p = example();
        let s = solve(&p, None, &mut Budget::new(1.0, 100, 0))
            .unwrap()
            .unwrap();
        assert_eq!(s.assignment, vec![Some(0), Some(0)]);
        assert_eq!(s.performed, vec![vec![true, true], vec![true, false]]);
        assert_eq!(check(&p, &s).unwrap(), -20.5);
    }

    #[test]
    fn rejects_room_counts_that_cannot_be_allocated() {
        let mut p = example();
        p.suites[0].rooms = 1_000_000_000_000_000_000;
        assert!(validate(&p).is_err());
        assert!(solve(&p, None, &mut Budget::new(1.0, 100, 0)).is_err());
        p.suites[0].rooms = MAX_ROOMS;
        assert!(validate(&p).is_ok());
        p.suites.push(p.suites[0].clone());
        p.suites[1].rooms = 1;
        assert!(validate(&p).is_err());
    }

    #[test]
    fn checks_all_shared_decision_links() {
        let p = example();
        let mut s = witness(&p, &[0], &[vec![0, 1]]).unwrap();
        s.open_suites[0] = false;
        assert!(check(&p, &s).is_err());
        s.open_suites[0] = true;
        s.performed[1][1] = true;
        assert!(check(&p, &s).is_err());
        s.assignment[1] = None;
        assert!(check(&p, &s).is_err());
        s.performed = vec![vec![true, false], vec![true, false]];
        assert!(check(&p, &s).is_ok());
        s.assignment[0] = None;
        assert!(check(&p, &s).is_err());
    }
}
