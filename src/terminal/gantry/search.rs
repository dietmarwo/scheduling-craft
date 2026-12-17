use super::{check, Problem, SeasideEvent, Solution, Transfer};
use crate::Budget;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct Service {
    slot: usize,
    start: usize,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
enum RightJob {
    Relay(usize),
    Land(usize),
}

#[derive(Clone, Copy, Debug)]
enum Action {
    Left,
    Lift(RightJob),
    Drop(RightJob),
}

#[derive(Clone, Copy, Debug)]
struct Choice {
    service: Service,
    action: Action,
}

#[derive(Clone, Copy, Default, Eq, Hash, PartialEq)]
struct Progress {
    pending: u32,
    relay_slots: u128,
    landside: u32,
    makespan: usize,
}

#[derive(Eq, Hash, PartialEq)]
struct State {
    left_count: usize,
    left_stop: Option<Service>,
    right_stop: Option<Service>,
    active: Option<RightJob>,
    progress: Progress,
}

struct Search<'a> {
    problem: &'a Problem,
    budget: &'a mut Budget,
    left: Vec<Service>,
    right: Vec<(Service, RightJob)>,
    due: Vec<(usize, u32)>,
    limit: usize,
    best: Option<Solution>,
    seen: HashSet<State>,
    poll: u8,
}

pub(super) fn improve(problem: &Problem, budget: &mut Budget, score: f64) -> Option<Solution> {
    // Keep work inside a node and recursion depth bounded. Larger inputs
    // still use the general path constructor and retiming search.
    if problem.end_slot > 64 || problem.targets.len() > 16 || problem.landside.len() > 16 {
        return None;
    }
    let mut due = Vec::<(usize, u32)>::new();
    let mut jobs: Vec<_> = problem.landside.iter().enumerate().collect();
    jobs.sort_by_key(|(_, job)| job.deadline);
    for (index, job) in jobs {
        if let Some((last, mask)) = due.last_mut() {
            if *last == job.deadline {
                *mask |= 1 << index;
                continue;
            }
        }
        due.push((job.deadline, 1 << index));
    }
    let mut search = Search {
        problem,
        budget,
        left: Vec::with_capacity(2 * problem.targets.len()),
        right: Vec::with_capacity(2 * (problem.targets.len() + problem.landside.len())),
        due,
        limit: score as usize,
        best: None,
        seen: HashSet::new(),
        poll: 0,
    };
    search.visit(0, Progress::default());
    search.best
}

impl Search<'_> {
    fn end(&self, service: Service) -> usize {
        service.start + self.problem.service
    }

    fn bounds(&self, clock: usize, progress: Progress) -> usize {
        let p = self.problem;
        let mut lower = progress.makespan;
        let mut relay_work = 0;
        let filled = self.left.len() / 2;
        if filled < p.targets.len() {
            let stride = 2 * (p.service + 1);
            let mut pickup_end = if !self.left.len().is_multiple_of(2) {
                self.end(*self.left.last().unwrap())
            } else {
                let ready = self
                    .left
                    .last()
                    .map_or(p.initial[0], |&stop| self.end(stop) + stop.slot);
                ready.max(clock) + p.service
            };
            for &target in &p.targets[filled..] {
                let relay = if target == p.end_slot {
                    relay_work += 2 * p.service + 1;
                    2 * p.service + 1
                } else {
                    0
                };
                lower = lower.max(pickup_end + target + p.service + relay);
                pickup_end += stride;
            }
        }

        let active = self.active();
        let mut pending = progress.pending;
        while pending != 0 {
            let index = pending.trailing_zeros() as usize;
            pending &= pending - 1;
            let drop = self.left[2 * index + 1];
            let right_drop =
                clock.max(self.end(drop) + 1) + p.service + p.targets[index] - drop.slot;
            // A lift already underway has paid its service and handoff delay.
            if active == Some(RightJob::Relay(index)) {
                let (lift, _) = *self.right.last().unwrap();
                lower =
                    lower.max(clock.max(self.end(lift) + p.targets[index] - drop.slot) + p.service);
            } else {
                relay_work += 2 * p.service + p.targets[index] - drop.slot;
                lower = lower.max(right_drop + p.service);
            }
        }
        if relay_work > 0 {
            let ready = self.right.last().map_or(clock, |&(stop, _)| {
                let finish = self.end(stop);
                let destination = match active {
                    Some(RightJob::Relay(i)) => p.targets[i],
                    Some(RightJob::Land(_)) => p.end_slot,
                    None => return clock.max(finish),
                };
                clock.max(finish + destination - stop.slot) + p.service
            });
            lower = lower.max(ready + relay_work);
        }
        lower
    }

    fn active(&self) -> Option<RightJob> {
        if !self.right.len().is_multiple_of(2) {
            self.right.last().map(|(_, job)| *job)
        } else {
            None
        }
    }

    // The starts are visited chronologically, with the left crane first
    // in a tie. For this order the earliest feasible next start dominates
    // every later start: all remaining timing constraints are lower bounds.
    fn earliest(&self, clock: usize, crane: usize, slot: usize) -> usize {
        let last = if crane == 0 {
            self.left.last().copied()
        } else {
            self.right.last().map(|x| x.0)
        };
        let ready = last.map_or(self.problem.initial[crane].abs_diff(slot), |stop| {
            self.end(stop) + stop.slot.abs_diff(slot)
        });
        let mut start = clock.max(ready);
        // Among prior conflicting stops, the latest imposes the strongest
        // gap. After the other crane moves to a nonconflicting stop,
        // it has already cleared every earlier gap at this slot.
        if crane == 0 {
            if let Some(&(stop, _)) = self.right.last() {
                if stop.start == clock {
                    start = start.max(clock + 1);
                }
                if slot >= stop.slot {
                    start = start.max(self.end(stop) + slot - stop.slot + 1);
                }
            }
        } else if let Some(&stop) = self.left.last() {
            if stop.slot >= slot {
                start = start.max(self.end(stop) + stop.slot - slot + 1);
            }
        }
        start
    }

    fn visit(&mut self, clock: usize, progress: Progress) {
        if !self.budget.tick_small(&mut self.poll) {
            return;
        }

        let seaside_done =
            self.left.len() == 2 * self.problem.targets.len() && progress.pending == 0;
        let lower = self.bounds(clock, progress);
        if lower >= self.limit {
            return;
        }

        let state = State {
            left_count: self.left.len(),
            left_stop: self.left.last().copied(),
            right_stop: self.right.last().map(|x| x.0),
            active: self.active(),
            progress,
        };
        if self.seen.len() < 120_000 {
            if !self.seen.insert(state) {
                return;
            }
        } else if self.seen.contains(&state) {
            return;
        }

        let mut eligible_land = 0;
        for &(deadline, jobs) in &self.due {
            let remaining = jobs & !progress.landside;
            if deadline <= lower {
                eligible_land |= remaining;
                if remaining != 0 && clock + self.problem.service > deadline {
                    return;
                }
            } else if seaside_done {
                // At the actual makespan, serve one member of the next
                // deadline group, when no member has been served yet.
                if remaining == jobs {
                    eligible_land |= remaining;
                }
                break;
            } else if deadline >= self.limit {
                // This group can only be required as the next deadline. If
                // a member can be appended from any final crane position,
                // its early services never improve the objective.
                if remaining == jobs && !self.can_append(deadline, jobs) {
                    eligible_land |= remaining;
                }
                break;
            } else {
                eligible_land |= remaining;
            }
        }
        if seaside_done && eligible_land == 0 && self.active().is_none() {
            self.accept(progress.makespan);
            return;
        }

        // At most 64 left slots and 32 ready right jobs are supported.
        // Favor early starts and try a direct delivery first on equal starts.
        let mut choices = Vec::new();
        if !seaside_done {
            if let Some(&target) = self.problem.targets.get(self.left.len() / 2) {
                let slots = if self.left.len().is_multiple_of(2) {
                    0..=0
                } else {
                    1..=target.min(self.problem.end_slot - 1)
                };
                for slot in slots.rev() {
                    let start = self.earliest(clock, 0, slot);
                    let finish = start
                        + self.problem.service
                        + if slot != 0 && slot < target {
                            2 * self.problem.service + target - slot + 1
                        } else {
                            0
                        };
                    if finish < self.limit {
                        choices.push(Choice {
                            service: Service { slot, start },
                            action: Action::Left,
                        });
                    }
                }
            }
        }

        if let Some(job) = self.active() {
            self.right_choice(&mut choices, clock, job, true);
        } else {
            let mut pending = progress.pending;
            while pending != 0 {
                let index = pending.trailing_zeros() as usize;
                pending &= pending - 1;
                self.right_choice(&mut choices, clock, RightJob::Relay(index), false);
            }
            while eligible_land != 0 {
                let index = eligible_land.trailing_zeros() as usize;
                eligible_land &= eligible_land - 1;
                self.right_choice(&mut choices, clock, RightJob::Land(index), false);
            }
        }

        choices.sort_by_key(|choice| {
            (
                matches!(choice.action, Action::Lift(RightJob::Land(_))),
                choice.service.start,
            )
        });
        for choice in choices {
            let mut next = progress;
            let index = self.left.len() / 2;
            let (start, finish) = (choice.service.start, self.end(choice.service));
            match choice.action {
                Action::Left => {
                    if !self.left.len().is_multiple_of(2) {
                        if choice.service.slot < self.problem.targets[index] {
                            next.pending |= 1 << index;
                            next.relay_slots |= (choice.service.slot as u128) << (6 * index);
                        } else {
                            next.makespan = next.makespan.max(finish);
                        }
                    }
                    self.left.push(choice.service);
                    self.visit(start, next);
                    self.left.pop();
                }
                Action::Lift(job) | Action::Drop(job) => {
                    if matches!(choice.action, Action::Drop(_)) {
                        match job {
                            RightJob::Relay(index) => {
                                next.pending &= !(1 << index);
                                next.relay_slots &= !(63_u128 << (6 * index));
                                next.makespan = next.makespan.max(finish);
                            }
                            RightJob::Land(index) => next.landside |= 1 << index,
                        }
                    }
                    self.right.push((choice.service, job));
                    self.visit(start, next);
                    self.right.pop();
                }
            }
            if self.budget.stopped() {
                return;
            }
        }
    }

    fn can_append(&self, deadline: usize, mut jobs: u32) -> bool {
        let p = self.problem;
        while jobs != 0 {
            let index = jobs.trailing_zeros() as usize;
            jobs &= jobs - 1;
            let source = p.landside[index].source;
            let approach = (source - 1).max(p.end_slot - source);
            let duration = approach + p.end_slot - source + 2 * p.service;
            if self.limit - 1 + duration <= deadline {
                return true;
            }
        }
        false
    }

    fn right_choice(&self, choices: &mut Vec<Choice>, clock: usize, job: RightJob, drop: bool) {
        let p = self.problem;
        let (source, target, release, finish_limit) = match job {
            RightJob::Relay(i) => (self.left[2 * i + 1].slot, p.targets[i], 0, self.limit),
            RightJob::Land(i) => {
                let job = &p.landside[i];
                (
                    job.source,
                    p.end_slot,
                    job.earliest_finish,
                    job.deadline + 1,
                )
            }
        };
        let slot = if drop { target } else { source };
        let mut start = self.earliest(clock, 1, slot);
        if drop {
            start = start.max(release.saturating_sub(p.service));
        }
        let finish = if drop {
            start + p.service
        } else {
            start + 2 * p.service + target - source
        };
        if finish < finish_limit {
            let action = if drop {
                Action::Drop(job)
            } else {
                Action::Lift(job)
            };
            choices.push(Choice {
                service: Service { slot, start },
                action,
            });
        }
    }

    fn accept(&mut self, makespan: usize) {
        let Some(witness) = self.witness() else {
            return;
        };
        if check(self.problem, &witness).ok() == Some(makespan as f64) {
            self.limit = makespan;
            self.budget.record(makespan as f64);
            self.best = Some(witness);
        }
    }

    fn witness(&self) -> Option<Solution> {
        let p = self.problem;
        let right: Vec<_> = self.right.iter().map(|&(stop, _)| stop).collect();
        let end = [self.left.last(), right.last()]
            .into_iter()
            .flatten()
            .map(|&s| self.end(s))
            .max()
            .unwrap_or(0);
        // Bounding witness materialization also bounds the final checker pass.
        if end > 100_000 {
            return None;
        }
        let mut positions = Vec::new();
        positions.try_reserve_exact(end.checked_add(1)?).ok()?;
        // Use the lowest left path and the highest right path compatible
        // with their service stops. The pairwise timing gaps guarantee
        // that these integer, unit-speed envelopes stay strictly ordered.
        let tracks = [&self.left[..], &right[..]];
        let mut cursor = [0; 2];
        let mut previous = p.initial.map(|slot| (slot, 0));
        for time in 0..=end {
            if time.is_multiple_of(1024) && self.budget.interrupted() {
                return None;
            }
            let mut pair = [0, 0];
            for (crane, track) in tracks.iter().enumerate() {
                while let Some(&stop) = track.get(cursor[crane]) {
                    if self.end(stop) >= time {
                        break;
                    }
                    previous[crane] = (stop.slot, self.end(stop));
                    cursor[crane] += 1;
                }
                let (slot, stop_time) = previous[crane];
                let away = |slot: usize, distance: usize| {
                    if crane == 0 {
                        slot.saturating_sub(distance)
                    } else {
                        (slot + distance).min(p.end_slot)
                    }
                };
                let value = away(slot, time - stop_time);
                pair[crane] = track.get(cursor[crane]).map_or(value, |next| {
                    let from_next = away(next.slot, next.start.saturating_sub(time));
                    if crane == 0 {
                        value.max(from_next)
                    } else {
                        value.min(from_next)
                    }
                });
            }
            positions.push(pair);
        }
        let mut seaside: Vec<_> = self
            .left
            .chunks_exact(2)
            .map(|pair| SeasideEvent {
                lift: pair[0].start,
                drop: pair[1].start,
                slot: pair[1].slot,
                transfer: None,
            })
            .collect();
        let mut landside = vec![None; p.landside.len()];
        for pair in self.right.chunks_exact(2) {
            let event = Transfer {
                lift: pair[0].0.start,
                drop: pair[1].0.start,
            };
            match pair[0].1 {
                RightJob::Relay(i) => seaside[i].transfer = Some(event),
                RightJob::Land(i) => landside[i] = Some(event),
            }
        }
        Some(Solution {
            positions,
            seaside,
            landside,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{terminal::gantry::LandsideJob, Cancellation};

    #[test]
    fn handoff_gap_attains_transport_bound_with_landside_window() {
        let p = Problem {
            end_slot: 5,
            service: 1,
            initial: [0, 2],
            targets: vec![5],
            landside: vec![
                LandsideJob {
                    source: 3,
                    earliest_finish: 12,
                    deadline: 30,
                },
                LandsideJob {
                    source: 1,
                    earliest_finish: 25,
                    deadline: 30,
                },
                LandsideJob {
                    source: 1,
                    earliest_finish: 25,
                    deadline: 40,
                },
            ],
        };
        let mut first_budget = Budget::new(5.0, 100_000, 41);
        let result = improve(&p, &mut first_budget, f64::INFINITY).unwrap();
        // The container moves five slots, needs four one-tick services,
        // and the cranes need one tick between drop and pickup.
        assert_eq!(check(&p, &result), Ok(10.0));
        let sea = &result.seaside[0];
        assert!(sea.transfer.as_ref().unwrap().lift >= sea.drop + 2);
        assert!(result.landside[..2].iter().any(Option::is_some));
        assert!(result.landside[2].is_none());

        let mut repeat_budget = Budget::new(5.0, 100_000, 41);
        let repeat = improve(&p, &mut repeat_budget, f64::INFINITY).unwrap();
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            serde_json::to_value(repeat).unwrap()
        );
        assert_eq!(first_budget.trace_hash(), repeat_budget.trace_hash());
        assert_eq!(first_budget.moves(), repeat_budget.moves());
    }

    #[test]
    fn handles_zero_seaside_jobs_and_bounded_search() {
        let p = Problem {
            end_slot: 5,
            service: 2,
            initial: [2, 5],
            targets: vec![],
            landside: vec![
                LandsideJob {
                    source: 2,
                    earliest_finish: 11,
                    deadline: 12,
                },
                LandsideJob {
                    source: 3,
                    earliest_finish: 20,
                    deadline: 22,
                },
            ],
        };
        let result = improve(&p, &mut Budget::new(5.0, 1000, 41), f64::INFINITY).unwrap();
        assert_eq!(check(&p, &result), Ok(0.0));
        assert!(result.landside[0].is_some());
        assert!(result.landside[1].is_none());
        let cancellation = Cancellation::default();
        cancellation.cancel();
        let mut cancelled = Budget::new(5.0, 1000, 41).with_cancellation(cancellation);
        assert!(improve(&p, &mut cancelled, f64::INFINITY).is_none());
        assert_eq!(cancelled.moves(), 0);
        let mut work_limited = Budget::new(5.0, 1, 41);
        assert!(improve(&p, &mut work_limited, f64::INFINITY).is_none());
        assert_eq!(work_limited.moves(), 1);
    }
}
