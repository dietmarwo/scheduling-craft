use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "quay-calls-search")]
#[path = "quay_calls/search.rs"]
mod search;

const TOLERANCE: f64 = 1e-8;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub ports: Vec<Port>,
    pub ships: Vec<Ship>,
    pub position_factor: f64,
    pub waiting_weight: f64,
    pub handling_weight: f64,
    pub delay_weight: f64,
    pub late_weight: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Port {
    pub length: f64,
    pub fixed: Vec<Occupation>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Occupation {
    pub position: f64,
    pub length: f64,
    pub start: f64,
    pub duration: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ship {
    pub length: f64,
    pub calls: Vec<Call>,
    pub sailing: Vec<Vec<SailOption>>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub port: usize,
    pub ideal_position: f64,
    pub minimum_handling: f64,
    pub earliest: f64,
    pub expected_finish: f64,
    pub latest_finish: f64,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SailOption {
    pub duration: f64,
    pub cost: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub routes: Vec<Route>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub visits: Vec<Visit>,
    pub speeds: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Visit {
    pub position: f64,
    pub start: f64,
}

impl Occupation {
    fn end(&self) -> f64 {
        self.start + self.duration
    }

    fn right(&self) -> f64 {
        self.position + self.length
    }

    fn crosses(&self, left: f64, right: f64) -> bool {
        self.position + TOLERANCE < right && left + TOLERANCE < self.right()
    }
}

fn nonnegative(x: f64) -> bool {
    x.is_finite() && x >= 0.
}

fn positive(x: f64) -> bool {
    x.is_finite() && x > TOLERANCE
}

fn check_rectangles(rects: &mut [Occupation]) -> Result<(), String> {
    rects.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut active: Vec<Occupation> = Vec::new();
    for &r in rects.iter() {
        active.retain(|a| a.end() > r.start + TOLERANCE);
        if active.iter().any(|a| a.crosses(r.position, r.right())) {
            return Err("port occupations overlap in space and time".into());
        }
        active.push(r);
    }
    Ok(())
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.ports.is_empty()
        || p.ships.is_empty()
        || [
            p.position_factor,
            p.waiting_weight,
            p.handling_weight,
            p.delay_weight,
            p.late_weight,
        ]
        .into_iter()
        .any(|x| !nonnegative(x))
    {
        return Err("invalid counts or costs".into());
    }
    for port in &p.ports {
        if !positive(port.length)
            || port.fixed.iter().any(|r| {
                !nonnegative(r.position)
                    || !positive(r.length)
                    || !nonnegative(r.start)
                    || !positive(r.duration)
                    || !r.end().is_finite()
                    || r.right() > port.length + TOLERANCE
            })
        {
            return Err("invalid fixed occupation or port length".into());
        }
        check_rectangles(&mut port.fixed.clone())?;
    }
    for ship in &p.ships {
        if !positive(ship.length)
            || ship.calls.is_empty()
            || ship.sailing.len() != ship.calls.len() - 1
        {
            return Err("invalid ship length or number of sailing legs".into());
        }
        for call in &ship.calls {
            let port = p.ports.get(call.port).ok_or("unknown port")?;
            if ship.length > port.length
                || !nonnegative(call.ideal_position)
                || !positive(call.minimum_handling)
                || !nonnegative(call.earliest)
                || !nonnegative(call.expected_finish)
                || !nonnegative(call.latest_finish)
            {
                return Err("invalid call or ship length exceeds quay length".into());
            }
        }
        if ship.sailing.iter().any(|leg| {
            leg.is_empty()
                || leg
                    .iter()
                    .any(|s| !nonnegative(s.duration) || !nonnegative(s.cost))
        }) {
            return Err("invalid sailing option".into());
        }
    }
    Ok(())
}

fn handling(p: &Problem, call: Call, position: f64) -> f64 {
    call.minimum_handling * (1. + p.position_factor * (position - call.ideal_position).abs())
}

fn finish_cost(p: &Problem, call: Call, end: f64) -> f64 {
    p.delay_weight * (end - call.expected_finish).max(0.)
        + p.late_weight * (end - call.latest_finish).max(0.)
}

fn call_cost(p: &Problem, call: Call, start: f64, duration: f64, arrival: f64) -> f64 {
    p.waiting_weight * (start - arrival).max(0.)
        + p.handling_weight * duration
        + finish_cost(p, call, start + duration)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.routes.len() != p.ships.len() {
        return Err("expected one route per ship".into());
    }
    let mut occupancy: Vec<_> = p.ports.iter().map(|port| port.fixed.clone()).collect();
    let mut value = 0.;
    for (ship, route) in p.ships.iter().zip(&s.routes) {
        if route.visits.len() != ship.calls.len() || route.speeds.len() != ship.sailing.len() {
            return Err("missing visits or sailing options".into());
        }
        let mut previous_end = None;
        for (j, (&call, &visit)) in ship.calls.iter().zip(&route.visits).enumerate() {
            let arrival = if let Some(end) = previous_end {
                let speed = ship.sailing[j - 1]
                    .get(route.speeds[j - 1])
                    .ok_or("unknown sailing option")?;
                value += speed.cost;
                end + speed.duration
            } else {
                visit.start
            };
            let duration = handling(p, call, visit.position);
            let rect = Occupation {
                position: visit.position,
                length: ship.length,
                start: visit.start,
                duration,
            };
            if !nonnegative(visit.position)
                || !nonnegative(visit.start)
                || !rect.end().is_finite()
                || rect.right() > p.ports[call.port].length + TOLERANCE
                || visit.start + TOLERANCE < call.earliest
                || visit.start + TOLERANCE < arrival
            {
                return Err("visit outside quay bounds or starts before release or arrival".into());
            }
            value += call_cost(p, call, visit.start, duration, arrival);
            previous_end = Some(rect.end());
            occupancy[call.port].push(rect);
        }
    }
    for per_port in &mut occupancy {
        check_rectangles(per_port)?;
    }
    value
        .is_finite()
        .then_some(value)
        .ok_or_else(|| "objective overflow".into())
}

fn earliest_fit(
    blockers: &[Occupation],
    position: f64,
    length: f64,
    floor: f64,
    duration: f64,
) -> f64 {
    let mut start = floor;
    for r in blockers {
        if start + duration <= r.start + TOLERANCE {
            break;
        }
        if r.end() > start + TOLERANCE && r.crosses(position, position + length) {
            start = r.end();
        }
    }
    start
}

fn positions(p: &Problem, call: Call, length: f64, blockers: &[Occupation]) -> Vec<(f64, f64)> {
    let rightmost = p.ports[call.port].length - length;
    let mut candidates = vec![0., rightmost, call.ideal_position.clamp(0., rightmost)];
    for r in blockers {
        candidates.extend(
            [r.position - length, r.right()]
                .into_iter()
                .filter(|x| *x >= 0. && *x <= rightmost),
        );
    }
    candidates.sort_by(f64::total_cmp);
    candidates.dedup_by(|a, b| (*a - *b).abs() <= TOLERANCE);
    candidates
        .into_iter()
        .map(|x| (x, handling(p, call, x)))
        .collect()
}

fn remaining_delay(p: &Problem, ship: &Ship, end: f64, call_index: usize, fastest: &[f64]) -> f64 {
    let mut end = end;
    let mut value = 0.;
    for (&call, &travel) in ship.calls[call_index + 1..]
        .iter()
        .zip(&fastest[call_index..])
    {
        end = (end + travel).max(call.earliest) + call.minimum_handling;
        value += finish_cost(p, call, end);
    }
    value
}

#[derive(Clone, Default)]
struct PartialRoute {
    route: Route,
    end: f64,
    value: f64,
    sailing_time: f64,
}

fn fastest_legs(ship: &Ship) -> Vec<f64> {
    ship.sailing
        .iter()
        .map(|leg| {
            leg.iter()
                .map(|option| option.duration)
                .fold(f64::INFINITY, f64::min)
        })
        .collect()
}

struct BeamPolicy {
    width: usize,
    sailing_bias: f64,
}

fn extend_route(
    p: &Problem,
    ship: &Ship,
    j: usize,
    blockers: &[Occupation],
    fastest: &[f64],
    beam: &[PartialRoute],
    BeamPolicy {
        width,
        sailing_bias,
    }: BeamPolicy,
) -> Vec<PartialRoute> {
    let call = ship.calls[j];
    let options = positions(p, call, ship.length, blockers);
    struct Proposal {
        parent: usize,
        visit: Visit,
        speed: usize,
        end: f64,
        value: f64,
        rank: f64,
        sailing_time: f64,
    }
    let mut next: Vec<Proposal> = Vec::with_capacity(width + 1);
    for (parent, partial) in beam.iter().enumerate() {
        let first = [SailOption {
            cost: 0.,
            duration: 0.,
        }];
        let speeds = if j == 0 {
            &first[..]
        } else {
            &ship.sailing[j - 1]
        };
        for (speed, option) in speeds.iter().enumerate() {
            let arrival = partial.end + option.duration;
            for &(position, duration) in &options {
                let start = earliest_fit(
                    blockers,
                    position,
                    ship.length,
                    call.earliest.max(arrival),
                    duration,
                );
                let end = start + duration;
                let value = partial.value
                    + option.cost
                    + call_cost(
                        p,
                        call,
                        start,
                        duration,
                        if j == 0 { start } else { arrival },
                    );
                let sailing_time = partial.sailing_time + option.duration;
                let rank =
                    value + remaining_delay(p, ship, end, j, fastest) + sailing_bias * sailing_time;
                if !rank.is_finite() || (next.len() == width && rank >= next[width - 1].rank) {
                    continue;
                }
                // Future arrival and cost depend on this call's departure time.
                if let Some(existing) = next
                    .iter()
                    .position(|candidate| (candidate.end - end).abs() <= TOLERANCE)
                {
                    let incumbent_rank = &next[existing];
                    let dominated = if sailing_bias == 0. {
                        incumbent_rank.value <= value
                    } else {
                        incumbent_rank.rank <= rank
                    };
                    if dominated {
                        continue;
                    }
                    next.remove(existing);
                }
                let index = next.partition_point(|other| other.rank <= rank);
                next.insert(
                    index,
                    Proposal {
                        parent,
                        visit: Visit { position, start },
                        speed,
                        end,
                        value,
                        rank,
                        sailing_time,
                    },
                );
                next.truncate(width);
            }
        }
    }
    next.into_iter()
        .map(|proposal| {
            let mut route = beam[proposal.parent].route.clone();
            route.visits.push(proposal.visit);
            if j > 0 {
                route.speeds.push(proposal.speed);
            }
            PartialRoute {
                route,
                end: proposal.end,
                value: proposal.value,
                sailing_time: proposal.sailing_time,
            }
        })
        .collect()
}

fn insert_ship(
    p: &Problem,
    ship: &Ship,
    occupancy: &[Vec<Occupation>],
    width: usize,
    sailing_bias: f64,
    budget: &mut Budget,
) -> Option<Route> {
    let fastest = fastest_legs(ship);
    let mut beam = vec![PartialRoute::default()];
    for (j, &call) in ship.calls.iter().enumerate() {
        if !budget.tick() {
            return None;
        }
        beam = extend_route(
            p,
            ship,
            j,
            &occupancy[call.port],
            &fastest,
            &beam,
            BeamPolicy {
                width,
                sailing_bias,
            },
        );
        if beam.is_empty() {
            return None;
        }
    }
    Some(beam.swap_remove(0).route)
}

fn add_call(p: &Problem, length: f64, call: Call, visit: Visit, occupied: &mut Vec<Occupation>) {
    let index = occupied.partition_point(|r| r.start <= visit.start);
    occupied.insert(
        index,
        Occupation {
            position: visit.position,
            length,
            start: visit.start,
            duration: handling(p, call, visit.position),
        },
    );
}

fn add_route(p: &Problem, ship: &Ship, route: &Route, resources: &mut [Vec<Occupation>]) {
    for (&call, &visit) in ship.calls.iter().zip(&route.visits) {
        add_call(p, ship.length, call, visit, &mut resources[call.port]);
    }
}

/// Alternate among ships whose next call can be scheduled early.
fn interleave(
    p: &Problem,
    order: &[(f64, usize)],
    routes: &mut [Route],
    occupancy: &mut [Vec<Occupation>],
    sailing_bias: f64,
    budget: &mut Budget,
) -> Option<()> {
    let fastest: Vec<_> = order
        .iter()
        .map(|&(_, i)| fastest_legs(&p.ships[i]))
        .collect();
    let mut partials = vec![PartialRoute::default(); order.len()];
    let mut priority: Vec<_> = order.iter().map(|&(time, _)| time).collect();
    while let Some((k, _)) = priority
        .iter()
        .enumerate()
        .filter(|(_, d)| d.is_finite())
        .min_by(|a, b| a.1.total_cmp(b.1))
    {
        if !budget.tick() {
            return None;
        }
        let (initial_priority, i) = order[k];
        let ship = &p.ships[i];
        let j = partials[k].route.visits.len();
        let call = ship.calls[j];
        let occupancy = &mut occupancy[call.port];
        partials[k] = extend_route(
            p,
            ship,
            j,
            occupancy,
            &fastest[k],
            &partials[k..=k],
            BeamPolicy {
                width: 1,
                sailing_bias,
            },
        )
        .pop()?;
        let visit = partials[k].route.visits[j];
        add_call(p, ship.length, call, visit, occupancy);
        priority[k] = if let Some(next) = ship.calls.get(j + 1) {
            let offset = initial_priority - ship.calls[0].earliest;
            next.earliest.max(partials[k].end + fastest[k][j]) + offset
        } else {
            f64::INFINITY
        };
    }
    for ((_, i), partial) in order.iter().zip(partials) {
        if partial.route.visits.len() != p.ships[*i].calls.len() {
            return None;
        }
        routes[*i] = partial.route;
    }
    Some(())
}

fn random(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e3779b97f4a7c15);
    let mut bits = *state;
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d049bb133111eb);
    bits ^ (bits >> 31)
}

fn fixed_occupancy(p: &Problem) -> Vec<Vec<Occupation>> {
    p.ports
        .iter()
        .map(|port| {
            let mut blockers = port.fixed.clone();
            blockers.sort_by(|a, b| a.start.total_cmp(&b.start));
            blockers
        })
        .collect()
}

fn construct(
    p: &Problem,
    mut routes: Vec<Route>,
    mut resources: Vec<Vec<Occupation>>,
    mut order: Vec<(f64, usize)>,
    interleaved: bool,
    policy: BeamPolicy,
    budget: &mut Budget,
) -> Option<Solution> {
    order.sort_by(|a, b| a.0.total_cmp(&b.0));
    if interleaved {
        interleave(
            p,
            &order,
            &mut routes,
            &mut resources,
            policy.sailing_bias,
            budget,
        )?;
    } else {
        for (_, i) in order {
            let ship = &p.ships[i];
            let route = insert_ship(
                p,
                ship,
                &resources,
                policy.width,
                policy.sailing_bias,
                budget,
            )?;
            add_route(p, ship, &route, &mut resources);
            routes[i] = route;
        }
    }
    Some(Solution { routes })
}

fn rebuild(
    p: &Problem,
    previous: Option<&Solution>,
    iteration: usize,
    adaptation: usize,
    state: &mut u64,
    budget: &mut Budget,
) -> Option<Solution> {
    let n = p.ships.len();
    let mut resources = fixed_occupancy(p);
    let mut rebuild = (0..n).collect::<Vec<_>>();
    let routes =
        if let Some(s) = previous.filter(|_| iteration != 1 && !iteration.is_multiple_of(45)) {
            let anchors = 1 + iteration % 3;
            let anchor_ship = (0..anchors)
                .map(|_| random(state) as usize % n)
                .map(|i| {
                    let penalties = p.ships[i]
                        .calls
                        .iter()
                        .zip(&s.routes[i].visits)
                        .map(|(&c, v)| finish_cost(p, c, v.start + handling(p, c, v.position)))
                        .sum::<f64>();
                    (i, penalties)
                })
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0;
            let anchor_call = random(state) as usize % p.ships[anchor_ship].calls.len();
            let port = p.ships[anchor_ship].calls[anchor_call].port;
            let start = s.routes[anchor_ship].visits[anchor_call].start;
            rebuild.sort_by_cached_key(|&i| {
                let d = p.ships[i]
                    .calls
                    .iter()
                    .zip(&s.routes[i].visits)
                    .filter(|(c, _)| c.port == port)
                    .map(|(_, v)| (v.start - start).abs())
                    .fold(f64::INFINITY, f64::min);
                (
                    i != anchor_ship,
                    (d as u64).saturating_add(random(state) % 23),
                )
            });
            let count = 1 + random(state) as usize % n.min(3 + adaptation);
            for &i in &rebuild[count..] {
                add_route(p, &p.ships[i], &s.routes[i], &mut resources);
            }
            rebuild.truncate(count);
            s.routes.clone()
        } else {
            vec![Route::default(); n]
        };
    let order = rebuild
        .into_iter()
        .map(|i| {
            let noise = if iteration <= 1 {
                0.
            } else {
                (random(state) % 650) as f64 / 10.
            };
            (p.ships[i].calls[0].earliest + noise, i)
        })
        .collect::<Vec<_>>();
    let width = if iteration == 0 { 3 } else { 2 + iteration % 4 };
    construct(
        p,
        routes,
        resources,
        order,
        iteration % 5 == 1,
        BeamPolicy {
            width,
            sailing_bias: 0.,
        },
        budget,
    )
}

#[cfg(feature = "quay-calls-search")]
#[path = "quay_calls/restarts.rs"]
mod restarts;

fn stagnation_window(ships: usize) -> usize {
    1200 + 16 * ships
}

pub fn solve(
    p: &Problem,
    initial: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut incumbent = initial
        .map(|s| check(p, s).map(|v| (v, s.clone())))
        .transpose()?;
    let n = p.ships.len();
    let mut state = budget.seed();
    let mut iteration = 0;
    let mut adaptation = 0;
    let mut last_improvement = 0;
    #[cfg(feature = "quay-calls-search")]
    let mut restart_attempted = initial.is_some() || budget.construct_only();
    #[cfg(feature = "quay-calls-search")]
    let mut alternative = None;
    while iteration - last_improvement < stagnation_window(n) && budget.tick() {
        #[cfg(feature = "quay-calls-search")]
        if !restart_attempted && iteration - last_improvement >= restarts::stagnation(n) {
            restart_attempted = true;
            alternative = restarts::run(p, incumbent.as_ref(), budget);
            if alternative.as_ref().is_some_and(|(score, _)| *score == 0.) {
                break;
            }
        }
        let previous = incumbent.as_ref();
        let candidate = rebuild(
            p,
            previous.map(|(_, solution)| solution),
            iteration,
            adaptation,
            &mut state,
            budget,
        );
        let Some(candidate) = candidate else {
            if budget.stopped() || (budget.construct_only() && iteration > 0) {
                break;
            }
            adaptation = (adaptation + 1).min(10);
            iteration += 1;
            continue;
        };
        let value = check(p, &candidate)?;
        if previous.is_none_or(|(best, _)| value < *best - 1e-7) {
            budget.record(value);
            incumbent = Some((value, candidate));
            adaptation = 0;
            last_improvement = iteration;
        } else {
            adaptation = (adaptation + 1).min(10);
        }
        if (budget.construct_only() && iteration > 0)
            || incumbent.as_ref().is_some_and(|(best, _)| *best == 0.)
        {
            break;
        }
        iteration += 1;
    }
    #[cfg(feature = "quay-calls-search")]
    if let Some((score, candidate)) = alternative {
        if incumbent
            .as_ref()
            .is_none_or(|(best, _)| score < *best - 1e-7)
        {
            incumbent = Some((score, candidate));
        }
    }
    #[cfg(feature = "quay-calls-search")]
    if !budget.construct_only() && !budget.stopped() {
        if initial.is_none() && incumbent.as_ref().is_none_or(|(score, _)| *score > 0.) {
            restarts::replay(p, &mut incumbent, budget);
        }
        search::improve(p, &mut incumbent, budget);
    }
    Ok(incumbent.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_construction_can_be_followed_by_a_feasible_order() {
        let ship = |ideal_position, minimum_handling| Ship {
            length: 50.,
            calls: vec![Call {
                port: 0,
                ideal_position,
                minimum_handling,
                earliest: 0.,
                expected_finish: 0.,
                latest_finish: 0.,
            }],
            sailing: vec![],
        };
        let problem = Problem {
            ports: vec![Port {
                length: 100.,
                fixed: vec![],
            }],
            ships: vec![ship(25., 1e308), ship(0., 8e307)],
            position_factor: 0.01,
            waiting_weight: 0.,
            handling_weight: 1e-308,
            delay_weight: 0.,
            late_weight: 0.,
        };
        // Ship 0's preferred berth blocks both sides. Serial service then
        // overflows the horizon, but ship 1 can berth first with room alongside.
        let mut first = Budget::new(5., 3, 41);
        assert!(solve(&problem, None, &mut first).unwrap().is_none());
        let mut retry = Budget::new(5., 300, 41);
        let solution = solve(&problem, None, &mut retry).unwrap().unwrap();
        assert!((check(&problem, &solution).unwrap() - 2.05).abs() < 1e-8);
        assert!(retry.moves() <= 300);
    }

    #[test]
    fn rectangle_event_sweep_matches_quadratic_check_and_grid() {
        let base = Occupation {
            position: 0.,
            length: 2.,
            start: 1.,
            duration: 2.,
        };
        for x in 0..5 {
            for t in 0..5 {
                let mut rects = [
                    base,
                    Occupation {
                        position: x as f64,
                        start: t as f64,
                        ..base
                    },
                ];
                let pairs = rects.iter().enumerate().all(|(i, a)| {
                    rects[i + 1..].iter().all(|b| {
                        a.end() <= b.start
                            || b.end() <= a.start
                            || a.right() <= b.position
                            || b.right() <= a.position
                    })
                });
                let grid = (0..7).all(|x| {
                    (0..7).all(|t| {
                        rects
                            .iter()
                            .filter(|r| {
                                r.position <= x as f64
                                    && (x as f64) < r.right()
                                    && r.start <= t as f64
                                    && (t as f64) < r.end()
                            })
                            .count()
                            <= 1
                    })
                });
                assert_eq!(pairs, grid);
                assert_eq!(check_rectangles(&mut rects).is_ok(), grid);
            }
        }
    }

    #[test]
    fn late_arrival_propagates_and_fixed_vessels_block_berths() {
        let call = Call {
            port: 0,
            ideal_position: 1.,
            minimum_handling: 3.,
            earliest: 0.,
            expected_finish: 6.,
            latest_finish: 9.,
        };
        let problem = Problem {
            ports: vec![
                Port {
                    length: 4.,
                    fixed: vec![Occupation {
                        position: 0.,
                        length: 4.,
                        start: 0.,
                        duration: 3.,
                    }],
                },
                Port {
                    length: 6.,
                    fixed: vec![],
                },
            ],
            ships: vec![Ship {
                length: 2.,
                calls: vec![call, Call { port: 1, ..call }, call],
                sailing: vec![
                    vec![SailOption {
                        duration: 2.,
                        cost: 1.
                    }];
                    2
                ],
            }],
            position_factor: 0.1,
            waiting_weight: 2.,
            handling_weight: 1.,
            delay_weight: 3.,
            late_weight: 4.,
        };
        let mut solution = solve(&problem, None, &mut Budget::new(1., 100, 2))
            .unwrap()
            .unwrap();
        assert_eq!(check(&problem, &solution).unwrap(), 92.);
        solution.routes[0].visits[2].start = 12.;
        assert!(check(&problem, &solution).is_err());
    }
}
