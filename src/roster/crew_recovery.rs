//! Railway duty recovery through shortest paths in a time-ordered task graph.
use crate::Budget;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[cfg(feature = "crew-recovery-search")]
mod search;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub departure_station: usize,
    pub arrival_station: usize,
    pub departure: u32,
    pub arrival: u32,
    pub required_license: Option<usize>,
    pub cancellation_cost: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Duty {
    pub base: usize,
    pub current_station: usize,
    pub ready: u32,
    pub latest_end: u32,
    pub known_stations: Vec<usize>,
    pub licenses: Vec<usize>,
    pub original_tasks: Vec<usize>,
    #[serde(default)]
    pub allow_relief_release: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Taxi {
    pub from: usize,
    pub to: usize,
    pub minutes: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub stations: usize,
    pub tasks: Vec<Task>,
    pub duties: Vec<Duty>,
    pub taxis: Vec<Taxi>,
    pub minimum_connection: u32,
    pub duty_change_cost: f64,
    pub reassignment_cost: f64,
    pub new_transfer_cost: f64,
    pub taxi_cost: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Completion {
    pub tasks: Vec<usize>,
    pub uses_taxi: bool,
    pub relief_release: bool,
    pub return_station: usize,
    pub return_time: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub completions: Vec<Completion>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let valid_cost = |x: f64| x.is_finite() && x >= 0.0;
    if p.stations == 0
        || ![
            p.duty_change_cost,
            p.reassignment_cost,
            p.new_transfer_cost,
            p.taxi_cost,
        ]
        .into_iter()
        .all(valid_cost)
    {
        return Err("invalid station count or recovery costs".into());
    }
    for (i, t) in p.tasks.iter().enumerate() {
        if t.arrival <= t.departure
            || t.departure_station >= p.stations
            || t.arrival_station >= p.stations
            || !valid_cost(t.cancellation_cost)
        {
            return Err(format!("invalid recovery task {i}"));
        }
    }
    for (i, d) in p.duties.iter().enumerate() {
        if d.base >= p.stations
            || d.current_station >= p.stations
            || d.known_stations.iter().any(|&s| s >= p.stations)
            || d.original_tasks.iter().any(|&j| j >= p.tasks.len())
            || d.original_tasks.iter().collect::<HashSet<_>>().len() != d.original_tasks.len()
        {
            return Err(format!("invalid original duty {i}"));
        }
    }
    let mut arcs = HashSet::new();
    for t in &p.taxis {
        if t.from >= p.stations || t.to >= p.stations || !arcs.insert((t.from, t.to)) {
            return Err("invalid or duplicate taxi connection".into());
        }
    }
    Ok(())
}

fn drive(duty: &Duty, task: &Task) -> bool {
    duty.known_stations.contains(&task.departure_station)
        && duty.known_stations.contains(&task.arrival_station)
        && task
            .required_license
            .is_none_or(|l| duty.licenses.contains(&l))
}

fn taxi_arrival(p: &Problem, from: usize, to: usize, ready: u32) -> Option<u32> {
    p.taxis
        .iter()
        .find(|t| t.from == from && t.to == to)
        .and_then(|t| ready.checked_add(t.minutes))
}

fn connect(p: &Problem, station: usize, ready: u32, task: &Task, gap: u32) -> Option<bool> {
    if station == task.departure_station {
        ready
            .checked_add(gap)
            .filter(|&x| x <= task.departure)
            .map(|_| false)
    } else {
        taxi_arrival(p, station, task.departure_station, ready)
            .filter(|&x| x <= task.departure)
            .map(|_| true)
    }
}

fn finish(p: &Problem, d: &Duty, station: usize, ready: u32) -> Option<(usize, u32, bool, bool)> {
    if station == d.base {
        Some((station, ready, false, false))
    } else if let Some(time) =
        taxi_arrival(p, station, d.base, ready).filter(|&t| t <= d.latest_end)
    {
        Some((d.base, time, true, false))
    } else {
        d.allow_relief_release
            .then_some((station, ready, false, true))
    }
}

fn completion(p: &Problem, d: &Duty, route: &[usize]) -> Option<Completion> {
    let (mut station, mut ready, mut taxi) = (d.current_station, d.ready, false);
    for (position, &id) in route.iter().enumerate() {
        let task = p.tasks.get(id)?;
        if !drive(d, task) || task.arrival > d.latest_end {
            return None;
        }
        let gap = if position == 0 {
            0
        } else {
            p.minimum_connection
        };
        taxi |= connect(p, station, ready, task, gap)?;
        (station, ready) = (task.arrival_station, task.arrival);
    }
    let (return_station, return_time, return_taxi, relief_release) = finish(p, d, station, ready)?;
    Some(Completion {
        tasks: route.to_vec(),
        uses_taxi: taxi || return_taxi,
        relief_release,
        return_station,
        return_time,
    })
}

fn route_cost(p: &Problem, d: &Duty, c: &Completion) -> f64 {
    if c.tasks == d.original_tasks && !c.uses_taxi && !c.relief_release {
        return 0.0;
    }
    let additions = c
        .tasks
        .iter()
        .filter(|id| !d.original_tasks.contains(id))
        .count();
    let transfers = c
        .tasks
        .windows(2)
        .filter(|pair| !d.original_tasks.windows(2).any(|old| old == *pair))
        .count();
    p.duty_change_cost
        + p.reassignment_cost * additions as f64
        + p.new_transfer_cost * transfers as f64
        + if c.uses_taxi { p.taxi_cost } else { 0.0 }
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    if s.completions.len() != p.duties.len() {
        return Err("expected one completion per duty".into());
    }
    let mut covered = vec![false; p.tasks.len()];
    let mut cost = 0.0;
    for (i, (duty, candidate)) in p.duties.iter().zip(&s.completions).enumerate() {
        if completion(p, duty, &candidate.tasks).as_ref() != Some(candidate) {
            return Err(format!(
                "infeasible completion or inconsistent return for duty {i}"
            ));
        }
        cost += route_cost(p, duty, candidate);
        for &id in &candidate.tasks {
            covered[id] = true;
        }
    }
    cost += p
        .tasks
        .iter()
        .zip(covered)
        .filter_map(|(t, c)| (!c).then_some(t.cancellation_cost))
        .sum::<f64>();
    cost.is_finite()
        .then_some(cost)
        .ok_or_else(|| "non-finite recovery objective".into())
}

#[derive(Clone, Copy)]
struct Label {
    cost: f64,
    parent: Option<(usize, usize)>,
}

type Predecessors = Vec<Vec<(usize, bool)>>;

fn predecessors(p: &Problem, ordered: &[usize], budget: &Budget) -> Option<Predecessors> {
    const MAX_ARCS: usize = 1_000_000;
    if budget.stopped() || ordered.len() > 25_000 || p.stations > ordered.len().saturating_mul(8) {
        return None;
    }
    let mut remaining_arcs = MAX_ARCS;
    let mut arrivals = vec![Vec::new(); p.stations];
    let mut incoming = vec![Vec::new(); p.stations];
    for (rank, &id) in ordered.iter().enumerate() {
        let task = &p.tasks[id];
        arrivals[task.arrival_station].push((task.arrival, rank, id));
    }
    for station in &mut arrivals {
        station.sort_unstable();
    }
    for taxi in &p.taxis {
        if taxi.from != taxi.to {
            incoming[taxi.to].push((taxi.from, taxi.minutes));
        }
    }
    let mut graph = vec![Vec::new(); p.tasks.len()];
    for &id in ordered {
        if budget.interrupted() {
            return None;
        }
        let task = &p.tasks[id];
        let station = task.departure_station;
        let mut arcs = Vec::new();
        let direct = (station, p.minimum_connection);
        for (from, delay) in std::iter::once(direct).chain(incoming[station].iter().copied()) {
            if let Some(latest) = task.departure.checked_sub(delay) {
                let ready = &arrivals[from];
                let count = ready.partition_point(|&(time, _, _)| time <= latest);
                remaining_arcs = remaining_arcs.checked_sub(count)?;
                arcs.extend(
                    ready[..count]
                        .iter()
                        .map(|&(_, rank, before)| (rank, before, from != station)),
                );
            }
        }
        arcs.sort_unstable_by_key(|&(rank, _, _)| rank);
        graph[id].extend(arcs.into_iter().map(|(_, before, taxi)| (before, taxi)));
    }
    Some(graph)
}

// The exact original route is compared separately. The ordinary changed-route
// cost has only two future-equivalent states at any task: taxi used or unused.
fn price(
    p: &Problem,
    d: &Duty,
    ordered: &[usize],
    predecessors: Option<&Predecessors>,
    rewards: &[f64],
    budget: &mut Budget,
) -> Option<Completion> {
    let mut best = None;
    let mut best_cost = f64::INFINITY;
    for route in [&[][..], &d.original_tasks] {
        if let Some(c) = completion(p, d, route) {
            let cost = route_cost(p, d, &c) - route.iter().map(|&i| rewards[i]).sum::<f64>();
            if cost < best_cost {
                best_cost = cost;
                best = Some(c);
            }
        }
    }
    let feasible: Vec<_> = ordered
        .iter()
        .copied()
        .filter(|&i| p.tasks[i].arrival <= d.latest_end && drive(d, &p.tasks[i]))
        .collect();
    let feasible_index = predecessors.map(|_| {
        let mut index = vec![usize::MAX; p.tasks.len()];
        for (i, &id) in feasible.iter().enumerate() {
            index[id] = i;
        }
        index
    });
    let mut labels = vec![[None::<Label>; 2]; feasible.len()];
    let mut endpoint = None;
    for (j, &id) in feasible.iter().enumerate() {
        if !budget.tick() {
            break;
        }
        let t = &p.tasks[id];
        let increment = if d.original_tasks.contains(&id) {
            0.0
        } else {
            p.reassignment_cost
        } - rewards[id];
        if let Some(taxi) = connect(p, d.current_station, d.ready, t, 0) {
            labels[j][usize::from(taxi)] = Some(Label {
                cost: increment,
                parent: None,
            });
        }
        let relax = |labels: &mut [[Option<Label>; 2]], i: usize, before: usize, taxi: bool| {
            let transfer = if d.original_tasks.windows(2).any(|pair| pair == [before, id]) {
                0.0
            } else {
                p.new_transfer_cost
            };
            for state in 0..2 {
                if let Some(label) = labels[i][state] {
                    let next_state = state | usize::from(taxi);
                    let cost = label.cost + increment + transfer;
                    if labels[j][next_state].is_none_or(|old| cost < old.cost) {
                        labels[j][next_state] = Some(Label {
                            cost,
                            parent: Some((i, state)),
                        });
                    }
                }
            }
        };
        if let (Some(graph), Some(index)) = (predecessors, &feasible_index) {
            for &(before, taxi) in &graph[id] {
                let i = index[before];
                if i != usize::MAX && labels[i].iter().any(Option::is_some) {
                    relax(&mut labels, i, before, taxi);
                }
            }
        } else {
            for (i, &before) in feasible[..j].iter().enumerate() {
                if labels[i].iter().all(Option::is_none) {
                    continue;
                }
                let prev = &p.tasks[before];
                if let Some(taxi) = connect(
                    p,
                    prev.arrival_station,
                    prev.arrival,
                    t,
                    p.minimum_connection,
                ) {
                    relax(&mut labels, i, before, taxi);
                }
            }
        }
        if let Some((_, _, return_taxi, _)) = finish(p, d, t.arrival_station, t.arrival) {
            for (state, slot) in labels[j].iter().enumerate() {
                if let Some(label) = slot {
                    let cost = label.cost
                        + p.duty_change_cost
                        + if state != 0 || return_taxi {
                            p.taxi_cost
                        } else {
                            0.0
                        };
                    if cost < best_cost {
                        best_cost = cost;
                        endpoint = Some((j, state));
                    }
                }
            }
        }
    }
    if let Some(mut end) = endpoint {
        let mut route = Vec::new();
        loop {
            route.push(feasible[end.0]);
            match labels[end.0][end.1].unwrap().parent {
                Some(parent) => end = parent,
                None => break,
            }
        }
        route.reverse();
        best = completion(p, d, &route);
    }
    best
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    let mut ordered: Vec<_> = (0..p.tasks.len()).collect();
    ordered.sort_by_key(|&i| (p.tasks[i].departure, i));
    let indexed = ordered.len() >= 32;
    let graph = std::cell::OnceCell::new();
    let mut answer = match initial {
        Some(s) => s.clone(),
        None => {
            let mut completions = Vec::with_capacity(p.duties.len());
            let zero_rewards = vec![0.0; p.tasks.len()];
            for duty in &p.duties {
                let original = completion(p, duty, &duty.original_tasks);
                let empty = completion(p, duty, &[]);
                let Some(c) = original.or(empty).or_else(|| {
                    let incoming = indexed
                        .then(|| graph.get_or_init(|| predecessors(p, &ordered, budget)))
                        .and_then(Option::as_ref);
                    price(p, duty, &ordered, incoming, &zero_rewards, budget)
                }) else {
                    return Ok(None);
                };
                completions.push(c);
            }
            Solution { completions }
        }
    };
    let mut objective = check(p, &answer)?;
    budget.record(objective);
    if budget.construct_only() {
        return Ok(Some(answer));
    }
    let incoming = indexed
        .then(|| graph.get_or_init(|| predecessors(p, &ordered, budget)))
        .and_then(Option::as_ref);
    let mut counts = vec![0; p.tasks.len()];
    for c in &answer.completions {
        for &id in &c.tasks {
            counts[id] += 1;
        }
    }
    let mut duty_order: Vec<_> = (0..p.duties.len()).collect();
    // Drivers with longer available windows get first access to uncovered work.
    duty_order.sort_by_key(|&i| {
        std::cmp::Reverse(p.duties[i].latest_end.saturating_sub(p.duties[i].ready))
    });
    let mut rewards = vec![0.0; p.tasks.len()];
    while !budget.stopped() {
        let mut improved = false;
        for &i in &duty_order {
            if !budget.tick() {
                break;
            }
            let duty = &p.duties[i];
            let old = &answer.completions[i];
            for &id in &old.tasks {
                counts[id] -= 1;
            }
            for (j, task) in p.tasks.iter().enumerate() {
                rewards[j] = if counts[j] == 0 {
                    task.cancellation_cost
                } else {
                    0.0
                };
            }
            if let Some(next) = price(p, duty, &ordered, incoming, &rewards, budget) {
                let reduced = |c: &Completion| {
                    route_cost(p, duty, c) - c.tasks.iter().map(|&j| rewards[j]).sum::<f64>()
                };
                let delta = reduced(&next) - reduced(old);
                if delta < -1e-8 {
                    #[cfg(feature = "crew-recovery-search")]
                    {
                        let old = std::mem::replace(&mut answer.completions[i], next);
                        match check(p, &answer) {
                            Ok(value) if value < objective => {
                                objective = value;
                                improved = true;
                                budget.record(value);
                            }
                            _ => answer.completions[i] = old,
                        }
                    }
                    #[cfg(not(feature = "crew-recovery-search"))]
                    {
                        answer.completions[i] = next;
                        objective += delta;
                        improved = true;
                        budget.record(objective);
                    }
                }
            }
            for &id in &answer.completions[i].tasks {
                counts[id] += 1;
            }
        }
        if !improved {
            break;
        }
        duty_order.reverse();
    }
    #[cfg(feature = "crew-recovery-search")]
    search::improve(p, &ordered, &mut answer, objective, budget);
    Ok(Some(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn micro() -> Problem {
        Problem {
            stations: 3,
            tasks: vec![],
            duties: vec![Duty {
                base: 0,
                current_station: 0,
                ready: 0,
                latest_end: 45,
                known_stations: vec![0, 1, 2],
                licenses: vec![0],
                original_tasks: vec![],
                allow_relief_release: true,
            }],
            taxis: vec![Taxi {
                from: 1,
                to: 0,
                minutes: 5,
            }],
            minimum_connection: 2,
            duty_change_cost: 4.0,
            reassignment_cost: 3.0,
            new_transfer_cost: 2.0,
            taxi_cost: 6.0,
        }
    }

    #[test]
    fn terminal_flags_cost_and_licenses_checked() {
        let mut p = micro();
        p.tasks.push(Task {
            departure_station: 0,
            arrival_station: 1,
            departure: 1,
            arrival: 3,
            required_license: Some(0),
            cancellation_cost: 20.0,
        });
        let d = &p.duties[0];
        let c = completion(&p, d, &[0]).unwrap();
        assert!(c.uses_taxi);
        assert_eq!(c.return_time, 8);
        assert_eq!(
            check(
                &p,
                &Solution {
                    completions: vec![c.clone()]
                }
            ),
            Ok(13.0)
        );
        let mut wrong = c;
        wrong.relief_release = true;
        assert!(check(
            &p,
            &Solution {
                completions: vec![wrong]
            }
        )
        .is_err());
        p.taxis.clear();
        assert!(completion(&p, &p.duties[0], &[0]).unwrap().relief_release);
        p.duties[0].allow_relief_release = false;
        assert!(completion(&p, &p.duties[0], &[0]).is_none());
        p.duties[0].allow_relief_release = true;
        p.duties[0].licenses.clear();
        assert!(completion(&p, &p.duties[0], &[0]).is_none());
    }

    #[cfg(feature = "crew-recovery-search")]
    #[test]
    fn joint_search_moves_work_between_duties() {
        let mut p = micro();
        p.duty_change_cost = 0.0;
        p.reassignment_cost = 0.0;
        p.duties[0].licenses = vec![0, 1];
        let mut second = p.duties[0].clone();
        second.licenses = vec![0];
        p.duties.push(second);
        p.tasks = (0..2)
            .map(|license| Task {
                departure_station: 0,
                arrival_station: 0,
                departure: 10,
                arrival: 20,
                required_license: Some(license),
                cancellation_cost: 20.0 - 10.0 * license as f64,
            })
            .collect();
        let initial = Solution {
            completions: vec![
                completion(&p, &p.duties[0], &[0]).unwrap(),
                completion(&p, &p.duties[1], &[]).unwrap(),
            ],
        };
        let mut stopped = Budget::new(10.0, 0, 1);
        let kept = solve(&p, Some(&initial), &mut stopped).unwrap().unwrap();
        assert_eq!(kept.completions, initial.completions);
        assert_eq!(stopped.moves(), 0);
        let mut construction = Budget::new(10.0, 100, 1).construction();
        let kept = solve(&p, Some(&initial), &mut construction)
            .unwrap()
            .unwrap();
        assert_eq!(kept.completions, initial.completions);
        assert_eq!(construction.moves(), 0);

        let mut budget = Budget::new(10.0, 100, 1);
        let result = solve(&p, Some(&initial), &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &result), Ok(0.0));
        assert_eq!(result.completions[0].tasks, vec![1]);
        assert_eq!(result.completions[1].tasks, vec![0]);
    }

    #[cfg(feature = "crew-recovery-search")]
    #[test]
    fn joint_search_preserves_overlapping_original_completions() {
        let mut p = micro();
        p.tasks.push(Task {
            departure_station: 0,
            arrival_station: 0,
            departure: 10,
            arrival: 20,
            required_license: Some(0),
            cancellation_cost: 20.0,
        });
        p.duties[0].original_tasks = vec![0];
        p.duties.push(p.duties[0].clone());
        let mut budget = Budget::new(10.0, 100, 1);
        let result = solve(&p, None, &mut budget).unwrap().unwrap();
        assert_eq!(check(&p, &result), Ok(0.0));
        assert!(result.completions.iter().all(|c| c.tasks == vec![0]));
    }

    #[cfg(feature = "crew-recovery-search")]
    #[test]
    fn joint_search_matches_exhaustive_small_instances() {
        let mut random = 913u64;
        let mut next = || {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            random >> 32
        };
        for trial in 0..80 {
            let mut p = micro();
            p.duties.push(p.duties[0].clone());
            p.duties[0].original_tasks = vec![0, 2];
            p.duties[1].original_tasks = vec![1, 3];
            p.duties[1].allow_relief_release = false;
            p.duties[1].base = 1;
            p.duties[1].current_station = 1;
            p.taxis.push(Taxi {
                from: 0,
                to: 1,
                minutes: (next() % 10) as u32,
            });
            for i in 0..6 {
                let depart = i * 6 + 1;
                p.tasks.push(Task {
                    departure_station: (next() % 2) as usize,
                    arrival_station: (next() % 2) as usize,
                    departure: depart,
                    arrival: depart + (next() % 10) as u32 + 1,
                    required_license: Some((next() % 11 == 0) as usize),
                    cancellation_cost: (next() % 34) as f64 / 3.0,
                });
            }
            let options: Vec<Vec<_>> = p
                .duties
                .iter()
                .map(|duty| {
                    (0..1 << p.tasks.len())
                        .filter_map(|mask| {
                            let route: Vec<_> = (0..p.tasks.len())
                                .filter(|&id| mask & (1 << id) != 0)
                                .collect();
                            completion(&p, duty, &route)
                        })
                        .collect()
                })
                .collect();
            let mut expected = f64::INFINITY;
            for a in &options[0] {
                for b in &options[1] {
                    let candidate = Solution {
                        completions: vec![a.clone(), b.clone()],
                    };
                    expected = expected.min(check(&p, &candidate).unwrap());
                }
            }
            let mut budget = Budget::new(10.0, 100_000, 1);
            let actual = solve(&p, None, &mut budget).unwrap().unwrap();
            let objective = check(&p, &actual).unwrap();
            assert!((expected - objective).abs() < 1e-9, "instance {trial}");
        }
    }

    #[test]
    fn label_prices_match_exhaustive_rotations() {
        let mut random = 413u64;
        let mut next = || {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            random >> 33
        };
        for trial in 0..1_000 {
            let mut p = micro();
            p.duties[0].allow_relief_release = trial % 3 != 0;
            p.duties[0].original_tasks = vec![0, 3, 5];
            let rewards: Vec<_> = (0..7).map(|_| (next() % 25) as f64).collect();
            for i in 0..7 {
                p.tasks.push(Task {
                    departure_station: (next() % 3) as usize,
                    arrival_station: (next() % 3) as usize,
                    departure: i * 5 + 1,
                    arrival: i * 5 + 2 + (next() % 7) as u32,
                    required_license: Some((next() % 6 == 0) as usize),
                    cancellation_cost: rewards[i as usize],
                });
            }
            let duty = &p.duties[0];
            let order: Vec<_> = (0..7).collect();
            let value = |c: Completion| {
                route_cost(&p, duty, &c) - c.tasks.iter().map(|&i| rewards[i]).sum::<f64>()
            };
            let expected = (0..1 << order.len())
                .filter_map(|mask| {
                    let route: Vec<_> = order
                        .iter()
                        .copied()
                        .filter(|i| mask & (1 << i) != 0)
                        .collect();
                    completion(&p, duty, &route).map(value)
                })
                .fold(f64::INFINITY, f64::min);
            let mut budget = Budget::new(1.0, 100, 42);
            let actual = price(&p, duty, &order, None, &rewards, &mut budget)
                .map(value)
                .unwrap_or(f64::INFINITY);
            assert_eq!(expected, actual, "rotation {trial}");
        }
    }
    #[test]
    fn connection_index_preserves_tied_departures_and_pricing_order() {
        let mut p = micro();
        p.tasks = [(0, 1, 1, 3), (0, 1, 1, 3), (1, 2, 5, 7), (0, 2, 8, 10)]
            .into_iter()
            .enumerate()
            .map(|(i, (from, to, departure, arrival))| Task {
                departure_station: from,
                arrival_station: to,
                departure,
                arrival,
                required_license: Some(0),
                cancellation_cost: 20.0 + i as f64,
            })
            .collect();
        p.duties[0].original_tasks = vec![0, 2];
        let mut ordered: Vec<_> = (0..p.tasks.len()).collect();
        ordered.sort_by_key(|&i| (p.tasks[i].departure, i));
        let graph = predecessors(&p, &ordered, &Budget::new(1., 1000, 0)).unwrap();
        for (j, &after) in ordered.iter().enumerate() {
            let expected: Vec<_> = ordered[..j]
                .iter()
                .filter_map(|&before| {
                    let task = &p.tasks[before];
                    connect(
                        &p,
                        task.arrival_station,
                        task.arrival,
                        &p.tasks[after],
                        p.minimum_connection,
                    )
                    .map(|taxi| (before, taxi))
                })
                .collect();
            assert_eq!(graph[after], expected);
        }
        let rewards: Vec<_> = p.tasks.iter().map(|task| task.cancellation_cost).collect();
        for duty in &p.duties {
            for cap in 1..=p.tasks.len() as u64 {
                let plain = price(
                    &p,
                    duty,
                    &ordered,
                    None,
                    &rewards,
                    &mut Budget::new(1., cap, 0),
                );
                let indexed = price(
                    &p,
                    duty,
                    &ordered,
                    Some(&graph),
                    &rewards,
                    &mut Budget::new(1., cap, 0),
                );
                assert_eq!(plain, indexed);
            }
        }
    }
}
