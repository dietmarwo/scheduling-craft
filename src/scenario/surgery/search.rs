//! Enumerate compact room plans, then select compatible plans across sessions.

use super::{check, Budget, Case, OptionData, Problem, Room, Solution, EPS};
use std::collections::HashMap;

const MAX_PATIENTS: usize = 24;
const MAX_ROOMS: usize = 24;
const MAX_SURGEONS: usize = 64;
const MAX_ROOM_PLANS: usize = 50_000;
const MAX_ENUMERATION_MOVES: u64 = 500_000;
const MAX_PRICE_MOVES: u64 = 120_000;
const MAX_VISITED: usize = 1 << 22;

type Assignment = (usize, OptionData);

#[derive(Clone, Copy, Default)]
struct SurgeonBlock {
    cases: usize,
    total: f64,
    load: f64,
    longest_preparation: f64,
    longest_cleaning: f64,
    outside_span: f64,
}

impl SurgeonBlock {
    fn append(self, preparation: f64, cleaning: f64, option: OptionData) -> Self {
        // The first preparation and last cleaning do not count toward the surgeon's span.
        // In a block of multiple cases they must belong to different patients.
        let outside_span = if self.cases == 0 {
            preparation + cleaning
        } else {
            let new_endpoints =
                (preparation + self.longest_cleaning).max(cleaning + self.longest_preparation);
            if self.cases == 1 {
                new_endpoints
            } else {
                self.outside_span.max(new_endpoints)
            }
        };
        Self {
            cases: self.cases + 1,
            total: self.total + preparation + option.duration + cleaning,
            load: self.load + option.load,
            longest_preparation: self.longest_preparation.max(preparation),
            longest_cleaning: self.longest_cleaning.max(cleaning),
            outside_span,
        }
    }
}

struct Plan {
    patients: u32,
    surgeons: u64,
    cost: f64,
    price: f64,
    assignments: Vec<Assignment>,
}

struct RoomPlans<'a> {
    problem: &'a Problem,
    room: &'a Room,
    choices: Vec<Assignment>,
    required: u32,
    block: Vec<SurgeonBlock>,
    assignments: Vec<Assignment>,
    plans: HashMap<(u32, u64), Plan>,
    start_moves: u64,
    poll: u8,
}

impl RoomPlans<'_> {
    fn enumerate(
        &mut self,
        start: usize,
        patients: u32,
        surgeons: u64,
        occupied: f64,
        base_cost: f64,
        budget: &mut Budget,
    ) -> bool {
        let overtime = (occupied - self.room.regular_time).max(0.0);
        let opening = if patients == 0 {
            0.0
        } else {
            self.room.opening_cost
        };
        let cost = base_cost + opening + overtime * self.room.overtime_cost;
        if patients == 0 || cost < 0.0 || patients & self.required != 0 {
            let key = (patients, surgeons);
            if cost.is_finite() && self.plans.get(&key).is_none_or(|plan| cost < plan.cost) {
                self.plans.insert(
                    key,
                    Plan {
                        patients,
                        surgeons,
                        cost,
                        price: 0.0,
                        assignments: self.assignments.clone(),
                    },
                );
            }
        }
        let mut next_patient = (usize::MAX, start);
        for i in start..self.choices.len() {
            if !budget.tick_small(&mut self.poll)
                || self.plans.len() >= MAX_ROOM_PLANS
                || budget.moves() - self.start_moves >= MAX_ENUMERATION_MOVES
            {
                return false;
            }
            let (j, option) = self.choices[i];
            let patient = &self.problem.patients[j];
            let occupied = occupied + patient.preparation + option.duration + patient.cleaning;
            if occupied > self.room.regular_time + self.room.max_overtime + EPS {
                continue;
            }
            let prior = self.block[option.surgeon];
            let block = prior.append(patient.preparation, patient.cleaning, option);
            let available = self.problem.availability[option.surgeon][self.room.day];
            if block.load > available + EPS || block.total - block.outside_span > available + EPS {
                continue;
            }
            if next_patient.0 != j {
                next_patient = (
                    j,
                    i + self.choices[i..].partition_point(|&(other, _)| other == j),
                );
            }
            let surgeon = 1 << option.surgeon;
            let deployment = if surgeons & surgeon == 0 {
                self.problem.deployment_costs[self.room.hospital][option.surgeon]
            } else {
                0.0
            };
            let reward = if patient.mandatory {
                0.0
            } else {
                patient.reward
            };
            self.block[option.surgeon] = block;
            self.assignments.push((j, option));
            let complete = self.enumerate(
                next_patient.1,
                patients | (1 << j),
                surgeons | surgeon,
                occupied,
                base_cost + deployment - reward,
                budget,
            );
            self.assignments.pop();
            self.block[option.surgeon] = prior;
            if !complete {
                return false;
            }
        }
        true
    }
}

struct Session {
    day: usize,
    plans: Vec<Plan>,
}

fn patient_price(mut mask: u32, prices: &[f64]) -> f64 {
    let mut total = 0.0;
    while mask != 0 {
        total += prices[mask.trailing_zeros() as usize];
        mask &= mask - 1;
    }
    total
}

fn fit_prices(
    sessions: &[Session],
    patients: usize,
    required: u32,
    incumbent: f64,
    budget: &mut Budget,
) -> Vec<f64> {
    let mut prices = vec![0.0; patients];
    let mut best = prices.clone();
    let mut best_bound = f64::NEG_INFINITY;
    let start_moves = budget.moves();
    let mut poll = 0;
    // Penalize duplicate use of optional patients and price mandatory coverage.
    // The sum of independently minimized adjusted room costs, minus the prices,
    // is a lower bound even when the resulting plans cannot be used together.
    for _ in 0..20 {
        let mut excess = vec![-1_i32; patients];
        let mut bound = -prices.iter().sum::<f64>();
        for session in sessions {
            let mut cheapest = (f64::INFINITY, 0);
            for plan in &session.plans {
                if budget.moves() - start_moves >= MAX_PRICE_MOVES || !budget.tick_small(&mut poll)
                {
                    return best;
                }
                let score = plan.cost + patient_price(plan.patients, &prices);
                if score < cheapest.0 {
                    cheapest = (score, plan.patients);
                }
            }
            bound += cheapest.0;
            let mut mask = cheapest.1;
            while mask != 0 {
                excess[mask.trailing_zeros() as usize] += 1;
                mask &= mask - 1;
            }
        }
        if bound > best_bound {
            best_bound = bound;
            best.clone_from(&prices);
        }
        for (j, count) in excess.iter_mut().enumerate() {
            if required & (1 << j) == 0 && prices[j] == 0.0 && *count < 0 {
                *count = 0;
            }
        }
        let norm = excess
            .iter()
            .map(|&count| f64::from(count).powi(2))
            .sum::<f64>();
        let gap = incumbent - bound;
        if norm == 0.0 || !gap.is_finite() || gap <= 0.0 {
            break;
        }
        for (j, (price, count)) in prices.iter_mut().zip(excess).enumerate() {
            *price += 1.25 * (gap / norm) * f64::from(count);
            if required & (1 << j) == 0 {
                *price = price.max(0.0);
            }
        }
    }
    best
}

struct Selection<'a> {
    problem: &'a Problem,
    sessions: Vec<Session>,
    suffix_patients: Vec<u32>,
    suffix_cost: Vec<f64>,
    visited: Vec<HashMap<(u32, u64), f64>>,
    visited_entries: usize,
    required: u32,
    chosen: Vec<usize>,
    poll: u8,
}

struct SelectionState {
    depth: usize,
    patients: u32,
    surgeons: u64,
    cost: f64,
    remaining_price: f64,
}

impl Selection<'_> {
    fn search(
        &mut self,
        state: SelectionState,
        best: &mut Option<(f64, Solution)>,
        budget: &mut Budget,
    ) -> bool {
        let SelectionState {
            depth,
            patients,
            surgeons,
            cost,
            remaining_price,
        } = state;
        let required = self.required & !patients;
        if required & !self.suffix_patients[depth] != 0 {
            return true;
        }
        if depth == self.sessions.len() {
            let solution = self.decode();
            if let Ok(score) = check(self.problem, &solution) {
                if best.as_ref().is_none_or(|(value, _)| score < *value) {
                    *best = Some((score, solution));
                    budget.record(score);
                }
            }
            return true;
        }
        let key = (patients, surgeons);
        if self.visited[depth]
            .get(&key)
            .is_some_and(|&previous| previous <= cost)
        {
            return true;
        }
        // The memo only prunes dominated states. Clearing it when full keeps
        // memory bounded on long time-only runs and never prunes a better state.
        if self.visited_entries >= MAX_VISITED {
            self.visited.iter_mut().for_each(HashMap::clear);
            self.visited_entries = 0;
        }
        if self.visited[depth].insert(key, cost).is_none() {
            self.visited_entries += 1;
        }
        let keep_surgeons = self
            .sessions
            .get(depth + 1)
            .is_some_and(|next| next.day == self.sessions[depth].day);
        let needed_here = required & !self.suffix_patients[depth + 1];
        for i in 0..self.sessions[depth].plans.len() {
            if !budget.tick_small(&mut self.poll) {
                return false;
            }
            let plan = &self.sessions[depth].plans[i];
            let cost = cost + plan.cost;
            if best.as_ref().is_some_and(|(value, _)| {
                cost + plan.price + self.suffix_cost[depth + 1] - remaining_price >= *value
            }) {
                break;
            }
            if plan.patients & patients != 0
                || plan.surgeons & surgeons != 0
                || needed_here & !plan.patients != 0
            {
                continue;
            }
            let next_surgeons = if keep_surgeons {
                surgeons | plan.surgeons
            } else {
                0
            };
            self.chosen.push(i);
            let complete = self.search(
                SelectionState {
                    depth: depth + 1,
                    patients: patients | plan.patients,
                    surgeons: next_surgeons,
                    cost,
                    remaining_price: remaining_price - plan.price,
                },
                best,
                budget,
            );
            self.chosen.pop();
            if !complete {
                return false;
            }
        }
        true
    }

    fn decode(&self) -> Solution {
        let p = self.problem;
        let mut cases = vec![None; p.patients.len()];
        for (session, &index) in self.sessions.iter().zip(&self.chosen) {
            let plan = &session.plans[index];
            let mut assignments = plan.assignments.clone();
            assignments.sort_unstable_by_key(|&(j, option)| (option.surgeon, j));
            let mut entry = 0.0;
            for block in assignments.chunk_by_mut(|a, b| a.1.surgeon == b.1.surgeon) {
                if block.len() > 1 {
                    let mut endpoints = (0, block.len() - 1);
                    let mut saved = -1.0;
                    for (i, &(first, _)) in block.iter().enumerate() {
                        for (k, &(last, _)) in block.iter().enumerate() {
                            if i != k {
                                let outside =
                                    p.patients[first].preparation + p.patients[last].cleaning;
                                if outside > saved {
                                    saved = outside;
                                    endpoints = (i, k);
                                }
                            }
                        }
                    }
                    block.swap(0, endpoints.0);
                    let last = if endpoints.1 == 0 {
                        endpoints.0
                    } else {
                        endpoints.1
                    };
                    block.swap(block.len() - 1, last);
                }
                for &(j, option) in block.iter() {
                    let incision = entry + p.patients[j].preparation;
                    cases[j] = Some(Case {
                        room: option.room,
                        surgeon: option.surgeon,
                        incision,
                    });
                    entry = incision + option.duration + p.patients[j].cleaning;
                }
            }
        }
        Solution { cases }
    }
}

pub(super) fn improve(
    p: &Problem,
    choices: &[Vec<OptionData>],
    best: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) -> bool {
    if p.patients.len() > MAX_PATIENTS
        || p.rooms.len() > MAX_ROOMS
        || p.availability.len() > MAX_SURGEONS
        || budget.stopped()
    {
        return false;
    }
    let required = p
        .patients
        .iter()
        .enumerate()
        .filter(|(_, patient)| patient.mandatory)
        .fold(0, |mask, (j, _)| mask | (1 << j));
    let mut sessions = Vec::new();
    let start_moves = budget.moves();
    for (r, room) in p.rooms.iter().enumerate() {
        let mut eligible = Vec::new();
        for (j, row) in choices.iter().enumerate() {
            let mut seen = 0_u64;
            for &option in row.iter().filter(|o| o.room == r) {
                let bit = 1 << option.surgeon;
                if seen & bit == 0 {
                    eligible.push((j, option));
                    seen |= bit;
                }
            }
        }
        let mut enumeration = RoomPlans {
            problem: p,
            room,
            choices: eligible,
            required,
            block: vec![SurgeonBlock::default(); p.availability.len()],
            assignments: Vec::new(),
            plans: HashMap::new(),
            start_moves,
            poll: 0,
        };
        if !enumeration.enumerate(0, 0, 0, 0.0, 0.0, budget) {
            return false;
        }
        let mut plans: Vec<_> = enumeration.plans.into_values().collect();
        plans.sort_unstable_by(|a, b| {
            a.cost
                .total_cmp(&b.cost)
                .then(a.patients.cmp(&b.patients))
                .then(a.surgeons.cmp(&b.surgeons))
        });
        sessions.push(Session {
            day: room.day,
            plans,
        });
    }
    let prices = if p.patients.len() > 10 {
        best.as_ref().map_or_else(
            || vec![0.0; p.patients.len()],
            |(cost, _)| fit_prices(&sessions, p.patients.len(), required, *cost, budget),
        )
    } else {
        vec![0.0; p.patients.len()]
    };
    if prices.iter().any(|&price| price != 0.0) {
        for session in &mut sessions {
            for plan in &mut session.plans {
                plan.price = patient_price(plan.patients, &prices);
            }
            session.plans.sort_unstable_by(|a, b| {
                (a.cost + a.price)
                    .total_cmp(&(b.cost + b.price))
                    .then(a.patients.cmp(&b.patients))
                    .then(a.surgeons.cmp(&b.surgeons))
            });
        }
    }
    sessions.sort_by_key(|s| (s.day, s.plans.len()));
    let mut suffix_patients = vec![0; sessions.len() + 1];
    let mut suffix_cost = vec![0.0; sessions.len() + 1];
    for (i, session) in sessions.iter().enumerate().rev() {
        suffix_patients[i] = session
            .plans
            .iter()
            .fold(suffix_patients[i + 1], |mask, plan| mask | plan.patients);
        suffix_cost[i] = suffix_cost[i + 1] + session.plans[0].cost + session.plans[0].price;
    }
    let mut selection = Selection {
        problem: p,
        sessions,
        suffix_patients,
        suffix_cost,
        visited: vec![HashMap::new(); p.rooms.len()],
        visited_entries: 0,
        required,
        chosen: Vec::new(),
        poll: 0,
    };
    let finished = selection.search(
        SelectionState {
            depth: 0,
            patients: 0,
            surgeons: 0,
            cost: 0.0,
            remaining_price: prices.iter().sum(),
        },
        best,
        budget,
    );
    // The room plans reserve each surgeon for one session per day.
    // If a hospital has concurrent rooms, leave room for additional baseline attempts.
    finished
        && p.rooms.iter().enumerate().all(|(i, room)| {
            p.rooms[..i]
                .iter()
                .all(|other| (other.day, other.hospital) != (room.day, room.hospital))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::surgery::{options, solve, Patient};
    use crate::Cancellation;

    fn problem() -> Problem {
        Problem {
            days: 1,
            rooms: vec![Room {
                hospital: 0,
                day: 0,
                regular_time: 24.0,
                max_overtime: 5.0,
                opening_cost: 7.0,
                overtime_cost: 2.0,
            }],
            availability: vec![vec![6.0]],
            deployment_costs: vec![vec![3.0]],
            alpha: 1.0,
            patients: vec![
                Patient {
                    mandatory: false,
                    due_day: 0,
                    preparation: 1.0,
                    cleaning: 9.0,
                    reward: 6.0,
                    durations: vec![Some(2.0)],
                    eligible_rooms: vec![0, 0],
                },
                Patient {
                    mandatory: false,
                    due_day: 0,
                    preparation: 9.0,
                    cleaning: 1.0,
                    reward: 6.0,
                    durations: vec![Some(2.0)],
                    eligible_rooms: vec![0],
                },
            ],
        }
    }

    #[test]
    fn jointly_accepts_cases_and_orders_surgeon_span_endpoints() {
        let p = problem();
        let mut construct = Budget::new(5.0, 1000, 41).construction();
        let initial = solve(&p, None, &mut construct).unwrap().unwrap();
        assert_eq!(construct.moves(), 1);
        assert_eq!(check(&p, &initial).unwrap(), 0.0);

        let mut traces = Vec::new();
        for _ in 0..2 {
            let mut budget = Budget::new(5.0, 10_000, 41);
            let solution = solve(&p, Some(&initial), &mut budget).unwrap().unwrap();
            assert_eq!(check(&p, &solution).unwrap(), -2.0);
            assert_eq!(solution.cases[0].as_ref().unwrap().incision, 13.0);
            assert_eq!(solution.cases[1].as_ref().unwrap().incision, 9.0);
            traces.push((budget.moves(), budget.trace_hash()));
        }
        assert_eq!(traces[0], traces[1]);
    }

    #[test]
    fn enforces_daily_hospital_deployment_and_resets_it_the_next_day() {
        let mut p = problem();
        p.days = 2;
        p.availability[0].push(6.0);
        p.deployment_costs.push(vec![4.0]);
        p.rooms.push(Room {
            hospital: 1,
            ..p.rooms[0].clone()
        });
        p.rooms.push(Room {
            day: 1,
            overtime_cost: 1.0,
            regular_time: 10.0,
            ..p.rooms[1].clone()
        });
        p.patients[0].mandatory = true;
        p.patients[1].mandatory = true;
        p.patients[1].due_day = 1;
        p.patients[1].eligible_rooms = vec![1, 2];

        let mut best = None;
        assert!(improve(
            &p,
            &options(&p),
            &mut best,
            &mut Budget::new(5.0, 1000, 41)
        ));
        let (score, solution) = best.unwrap();
        assert_eq!(check(&p, &solution).unwrap(), 23.0);
        assert_eq!(score, 23.0);
        assert_eq!(solution.cases[1].as_ref().unwrap().room, 2);
    }

    #[test]
    fn incomplete_search_keeps_checked_incumbent_and_respects_budget() {
        let p = problem();
        let start = Solution {
            cases: vec![None, None],
        };
        let cancelled = Cancellation::default();
        cancelled.cancel();
        for (seconds, limit, token, moves) in [
            (0.0, 1000, Cancellation::default(), 0),
            (5.0, 17, Cancellation::default(), 17),
            (5.0, 1000, cancelled, 0),
        ] {
            let mut budget = Budget::new(seconds, limit, 41).with_cancellation(token);
            let result = solve(&p, Some(&start), &mut budget).unwrap().unwrap();
            assert_eq!(check(&p, &result).unwrap(), 0.0);
            assert_eq!(budget.moves(), moves);
        }
        let invalid = Solution { cases: vec![] };
        assert!(solve(&p, Some(&invalid), &mut Budget::new(0.0, 0, 41)).is_err());
    }
}
