//! Shared facility assignment with independent cumulative schedules.
use crate::Budget;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub probability: f64,
    pub durations: Vec<Vec<u64>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub capacities: Vec<u64>,
    pub demands: Vec<Vec<u64>>,
    pub release_times: Vec<u64>,
    pub scenarios: Vec<Scenario>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub assignment: Vec<usize>,
    pub starts: Vec<Vec<u64>>,
}

pub fn validate(p: &Problem) -> Result<(), String> {
    let jobs = p.release_times.len();
    let facilities = p.capacities.len();
    let shape =
        |rows: &[Vec<u64>]| rows.len() == facilities && rows.iter().all(|row| row.len() == jobs);
    if facilities == 0 || p.scenarios.is_empty() || !shape(&p.demands) {
        return Err("inconsistent facility or scenario dimensions".into());
    }
    for s in &p.scenarios {
        if !s.probability.is_finite()
            || !(0.0..=1.0).contains(&s.probability)
            || !shape(&s.durations)
        {
            return Err("invalid probability or scenario duration dimensions".into());
        }
        let horizon = p.release_times.iter().copied().max().unwrap_or_default();
        (0..jobs)
            .try_fold(horizon, |max, j| {
                max.checked_add(s.durations.iter().map(|row| row[j]).max().unwrap())
            })
            .ok_or("serial schedule horizon overflows")?;
    }
    if (p.scenarios.iter().map(|s| s.probability).sum::<f64>() - 1.0).abs() > 1e-8 {
        return Err("scenario probabilities must sum to one".into());
    }
    Ok(())
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    let jobs = p.release_times.len();
    if s.assignment.len() != jobs || s.starts.len() != p.scenarios.len() {
        return Err("incomplete shared assignment or scenario schedule".into());
    }
    for (j, &facility) in s.assignment.iter().enumerate() {
        if facility >= p.capacities.len() || p.demands[facility][j] > p.capacities[facility] {
            return Err(format!("ineligible facility for job {j}"));
        }
    }
    let mut expected = 0.0;
    for (scenario, starts) in p.scenarios.iter().zip(&s.starts) {
        if starts.len() != jobs {
            return Err("every scenario must schedule every job".into());
        }
        let mut events = vec![Vec::new(); p.capacities.len()];
        let mut makespan = 0;
        for (j, &start) in starts.iter().enumerate() {
            let facility = s.assignment[j];
            let finish = start
                .checked_add(scenario.durations[facility][j])
                .ok_or("completion time overflows")?;
            if start < p.release_times[j] {
                return Err(format!("job {j} starts before its release"));
            }
            makespan = makespan.max(finish);
            if finish > start {
                let demand = i128::from(p.demands[facility][j]);
                events[facility].push((start, demand));
                events[facility].push((finish, -demand));
            }
        }
        for (f, events) in events.iter_mut().enumerate() {
            events.sort_unstable();
            let mut load = 0;
            for &(_, delta) in events.iter() {
                load += delta;
                if load > i128::from(p.capacities[f]) {
                    return Err(format!("facility {f} exceeds its capacity"));
                }
            }
        }
        expected += scenario.probability * makespan as f64;
    }
    Ok(expected)
}

fn earliest(events: &[(u64, i128)], release: u64, duration: u64, available: i128) -> u64 {
    if duration == 0 {
        return release;
    }
    let mut candidate = release;
    let mut load = 0;
    let mut i = 0;
    while i < events.len() {
        let time = events[i].0;
        if load <= available && time >= candidate + duration {
            return candidate;
        }
        while i < events.len() && events[i].0 == time {
            load += events[i].1;
            i += 1;
        }
        if load > available {
            candidate = candidate.max(events.get(i).map_or(time, |event| event.0));
        }
    }
    candidate
}

fn priority(p: &Problem, s: &Scenario, f: usize, j: usize, rule: usize) -> (u128, u128, usize) {
    let d = s.durations[f][j];
    let area = u128::from(d) * u128::from(p.demands[f][j]);
    let release = p.release_times[j];
    match rule {
        0 => (u128::from(release), u128::MAX - area, j),
        1 => (u128::from(release), u128::from(u64::MAX - d), j),
        2 => (u128::MAX - area, u128::from(release), j),
        _ => (u128::from(u64::MAX - d), u128::from(release), j),
    }
}

fn schedule_job(
    p: &Problem,
    s: &Scenario,
    f: usize,
    j: usize,
    events: &mut Vec<(u64, i128)>,
) -> (u64, u64) {
    let duration = s.durations[f][j];
    let demand = i128::from(p.demands[f][j]);
    let start = earliest(
        events,
        p.release_times[j],
        duration,
        i128::from(p.capacities[f]) - demand,
    );
    let finish = start + duration;
    if duration > 0 && demand > 0 {
        events.push((start, demand));
        events.push((finish, -demand));
        events.sort_unstable();
    }
    (start, finish)
}

#[cfg(test)]
fn schedule(p: &Problem, assign: &[usize], rule: usize) -> (f64, Solution) {
    let mut starts = Vec::with_capacity(p.scenarios.len());
    let mut expected = 0.0;
    for s in &p.scenarios {
        let mut events = vec![Vec::new(); p.capacities.len()];
        let mut row = vec![0; assign.len()];
        let mut order: Vec<usize> = (0..assign.len()).collect();
        order.sort_unstable_by_key(|&j| priority(p, s, assign[j], j, rule));
        let mut makespan = 0;
        for j in order {
            let f = assign[j];
            let (start, finish) = schedule_job(p, s, f, j, &mut events[f]);
            row[j] = start;
            makespan = makespan.max(finish);
        }
        starts.push(row);
        expected += s.probability * makespan as f64;
    }
    (
        expected,
        Solution {
            assignment: assign.to_vec(),
            starts,
        },
    )
}

#[derive(Default)]
struct Facility {
    starts: Vec<(usize, u64)>,
    makespan: u64,
}

impl Facility {
    fn replay(
        &mut self,
        p: &Problem,
        scenario: &Scenario,
        facility: usize,
        jobs: impl Iterator<Item = usize>,
        rule: usize,
        events: &mut Vec<(u64, i128)>,
    ) {
        events.clear();
        self.starts.clear();
        self.starts.extend(jobs.map(|j| (j, 0)));
        self.starts
            .sort_unstable_by_key(|&(j, _)| priority(p, scenario, facility, j, rule));
        self.makespan = 0;
        for (j, start) in &mut self.starts {
            let (time, finish) = schedule_job(p, scenario, facility, *j, events);
            *start = time;
            self.makespan = self.makespan.max(finish);
        }
    }
}

struct Schedules {
    removal: Option<(usize, usize, usize)>,
    facilities: Vec<Vec<Facility>>,
    changed: Vec<[Facility; 2]>,
    events: Vec<(u64, i128)>,
}

impl Schedules {
    fn new(p: &Problem, assignment: &[usize], rule: usize) -> Self {
        let mut events = Vec::new();
        let mut jobs = vec![Vec::new(); p.capacities.len()];
        for (j, &f) in assignment.iter().enumerate() {
            jobs[f].push(j);
        }
        let facilities = p
            .scenarios
            .iter()
            .map(|s| {
                jobs.iter()
                    .enumerate()
                    .map(|(f, jobs)| {
                        let mut schedule = Facility::default();
                        schedule.replay(p, s, f, jobs.iter().copied(), rule, &mut events);
                        schedule
                    })
                    .collect()
            })
            .collect();
        Self {
            removal: None,
            facilities,
            changed: p
                .scenarios
                .iter()
                .map(|_| [Facility::default(), Facility::default()])
                .collect(),
            events,
        }
    }

    fn evaluate(
        &mut self,
        p: &Problem,
        job: usize,
        source: usize,
        destination: usize,
        rule: usize,
    ) -> f64 {
        let mut expected = 0.0;
        let replay = self.removal != Some((job, source, rule));
        self.removal = Some((job, source, rule));
        for ((s, facilities), changes) in p
            .scenarios
            .iter()
            .zip(&self.facilities)
            .zip(&mut self.changed)
        {
            let [remove, add] = changes;
            if replay {
                let remaining = facilities[source]
                    .starts
                    .iter()
                    .map(|&(j, _)| j)
                    .filter(|&j| j != job);
                remove.replay(p, s, source, remaining, rule, &mut self.events);
            }
            let expanded = facilities[destination]
                .starts
                .iter()
                .map(|&(j, _)| j)
                .chain([job]);
            add.replay(p, s, destination, expanded, rule, &mut self.events);
            let unchanged = facilities
                .iter()
                .enumerate()
                .filter(|(f, _)| *f != source && *f != destination)
                .map(|(_, schedule)| schedule.makespan)
                .max()
                .unwrap_or(0);
            expected += s.probability * unchanged.max(remove.makespan).max(add.makespan) as f64;
        }
        expected
    }

    fn accept(&mut self, source: usize, destination: usize) {
        self.removal = None;
        for (facilities, [remove, add]) in self.facilities.iter_mut().zip(&mut self.changed) {
            std::mem::swap(&mut facilities[source], remove);
            std::mem::swap(&mut facilities[destination], add);
        }
    }

    fn expected(&self, p: &Problem) -> f64 {
        p.scenarios
            .iter()
            .zip(&self.facilities)
            .map(|(s, facilities)| {
                let makespan = facilities.iter().map(|f| f.makespan).max().unwrap_or(0);
                s.probability * makespan as f64
            })
            .sum()
    }

    fn solution(&self, assignment: &[usize]) -> Solution {
        let starts = self
            .facilities
            .iter()
            .map(|facilities| {
                let mut row = vec![0; assignment.len()];
                for facility in facilities {
                    for &(j, start) in &facility.starts {
                        row[j] = start;
                    }
                }
                row
            })
            .collect();
        Solution {
            assignment: assignment.to_vec(),
            starts,
        }
    }
}

fn greedy(p: &Problem, eligible: &[Vec<usize>], attempt: usize, seed: u64) -> Vec<usize> {
    let jobs = p.release_times.len();
    let mut order: Vec<_> = (0..jobs).collect();
    let mut state = seed.wrapping_add(attempt as u64);
    if attempt > 1 {
        for i in (1..jobs).rev() {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            order.swap(i, ((state >> 32) as usize) % (i + 1));
        }
    } else {
        order.sort_unstable_by_key(|&j| {
            (
                eligible[j].len(),
                if attempt == 0 {
                    p.release_times[j]
                } else {
                    u64::MAX - p.release_times[j]
                },
                j,
            )
        });
    }
    let mut loads = vec![vec![0.0; p.capacities.len()]; p.scenarios.len()];
    let mut assign = vec![0; jobs];
    for j in order {
        let choose = |f: usize| {
            p.scenarios
                .iter()
                .zip(&loads)
                .map(|(s, load)| {
                    let duration = s.durations[f][j] as f64;
                    let rate = p.demands[f][j] as f64 / p.capacities[f].max(1) as f64;
                    s.probability
                        * (load[f] + duration * rate).max(p.release_times[j] as f64 + duration)
                })
                .sum::<f64>()
        };
        let f = *eligible[j]
            .iter()
            .min_by(|&&a, &&b| choose(a).total_cmp(&choose(b)))
            .unwrap();
        assign[j] = f;
        for (s, load) in p.scenarios.iter().zip(&mut loads) {
            load[f] +=
                s.durations[f][j] as f64 * p.demands[f][j] as f64 / p.capacities[f].max(1) as f64;
        }
    }
    assign
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let eligible: Vec<Vec<usize>> = (0..p.release_times.len())
        .map(|j| {
            (0..p.capacities.len())
                .filter(|&f| p.demands[f][j] <= p.capacities[f])
                .collect()
        })
        .collect();
    if eligible.iter().any(Vec::is_empty) {
        return Ok(None);
    }
    let mut best = start
        .map(|s| check(p, s).map(|cost| (cost, s.clone())))
        .transpose()?;
    for attempt in 0..64 {
        if !budget.tick() {
            break;
        }
        let mut trial = if attempt % 4 == 1 {
            best.as_ref()
                .map(|(_, s)| s.assignment.clone())
                .unwrap_or_else(|| greedy(p, &eligible, attempt, budget.seed()))
        } else {
            greedy(p, &eligible, attempt, budget.seed())
        };
        let rule = attempt % 4;
        let mut schedules = Schedules::new(p, &trial, rule);
        let mut cost = schedules.expected(p);
        if best.as_ref().is_none_or(|(value, _)| cost < *value) {
            budget.record(cost);
            best = Some((cost, schedules.solution(&trial)));
        }
        if budget.construct_only() {
            break;
        }
        for _ in 0..4 {
            let mut changed = false;
            for j in 0..trial.len() {
                let mut chosen = trial[j];
                for &f in &eligible[j] {
                    if f == chosen || !budget.tick() {
                        continue;
                    }
                    let value = schedules.evaluate(p, j, chosen, f, rule);
                    if value < cost {
                        schedules.accept(chosen, f);
                        trial[j] = f;
                        cost = value;
                        chosen = f;
                        changed = true;
                        if best.as_ref().is_none_or(|(value, _)| cost < *value) {
                            budget.record(cost);
                            best = Some((cost, schedules.solution(&trial)));
                        }
                    }
                }
                if budget.stopped() {
                    break;
                }
            }
            if !changed || budget.stopped() {
                break;
            }
        }
    }
    Ok(best.map(|(_, s)| s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenario_conflicts_use_one_assignment() {
        let mut p = Problem {
            capacities: vec![1, 1],
            demands: vec![vec![1], vec![1]],
            release_times: vec![0],
            scenarios: vec![
                Scenario {
                    probability: 0.5,
                    durations: vec![vec![1], vec![9]],
                },
                Scenario {
                    probability: 0.5,
                    durations: vec![vec![9], vec![1]],
                },
            ],
        };
        let s = solve(&p, None, &mut Budget::new(1.0, 30, 0))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 5.0);
        p.scenarios.reverse();
        assert_eq!(check(&p, &s).unwrap(), 5.0);
        assert!(check(
            &p,
            &Solution {
                starts: vec![vec![0]],
                ..s
            }
        )
        .is_err());
        p.scenarios[0].probability = 0.2;
        assert!(validate(&p).is_err());
    }

    #[test]
    fn capacity_events_allow_adjacent_intervals() {
        let p = Problem {
            capacities: vec![2],
            demands: vec![vec![2, 1, 1]],
            release_times: vec![0, 0, 0],
            scenarios: vec![Scenario {
                probability: 1.0,
                durations: vec![vec![4, 3, 2]],
            }],
        };
        let mut s = Solution {
            assignment: vec![0; 3],
            starts: vec![vec![0, 4, 4]],
        };
        assert_eq!(check(&p, &s).unwrap(), 7.0);
        s.starts[0][2] = 3;
        assert!(check(&p, &s).is_err());
    }
    #[test]
    fn two_facility_replay_matches_full_schedule_for_each_priority() {
        let p = Problem {
            capacities: vec![3, 4, 5],
            demands: vec![
                vec![2, 1, 0, 1, 2],
                vec![1, 1, 2, 0, 1],
                vec![1, 2, 0, 2, 3],
            ],
            release_times: vec![0, 2, 2, 1, 0],
            scenarios: vec![
                Scenario {
                    probability: 0.25,
                    durations: vec![vec![2, 3, 3, 2, 0]; 3],
                },
                Scenario {
                    probability: 0.75,
                    durations: vec![vec![3, 0, 4, 2, 6]; 3],
                },
            ],
        };
        for rule in 0..4 {
            let mut assignment = vec![0, 0, 1, 1, 2];
            let mut cache = Schedules::new(&p, &assignment, rule);
            for (job, destination, accept) in
                [(0, 1, false), (0, 2, true), (1, 1, true), (0, 0, false)]
            {
                let source = assignment[job];
                let mut trial = assignment.clone();
                trial[job] = destination;
                let expected = schedule(&p, &trial, rule).0;
                assert_eq!(cache.evaluate(&p, job, source, destination, rule), expected);
                if accept {
                    cache.accept(source, destination);
                    assignment = trial;
                }
                let (objective, full) = schedule(&p, &assignment, rule);
                let partial = cache.solution(&assignment);
                assert_eq!(cache.expected(&p), objective);
                assert_eq!(partial.starts, full.starts);
                assert_eq!(check(&p, &partial), Ok(objective));
            }
        }
    }
}
