//! Joint operating-room and surgeon calendars.
use crate::Budget;
use serde::{Deserialize, Serialize};

#[cfg(feature = "surgery-search")]
mod search;

const EPS: f64 = 1e-7;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Room {
    pub hospital: usize,
    pub day: usize,
    pub regular_time: f64,
    pub max_overtime: f64,
    pub opening_cost: f64,
    pub overtime_cost: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Patient {
    pub mandatory: bool,
    pub due_day: usize,
    pub preparation: f64,
    pub cleaning: f64,
    pub reward: f64,
    pub durations: Vec<Option<f64>>,
    pub eligible_rooms: Vec<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Problem {
    pub days: usize,
    pub rooms: Vec<Room>,
    pub availability: Vec<Vec<f64>>,
    pub deployment_costs: Vec<Vec<f64>>,
    pub patients: Vec<Patient>,
    pub alpha: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub room: usize,
    pub surgeon: usize,
    pub incision: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Solution {
    pub cases: Vec<Option<Case>>,
}

fn nonnegative(x: f64) -> bool {
    x.is_finite() && x >= 0.0
}

pub fn validate(p: &Problem) -> Result<(), String> {
    if p.days == 0 || !(0.0..=1.0).contains(&p.alpha) {
        return Err("invalid horizon or surgeon load parameter".into());
    }
    let surgeons = p.availability.len();
    if surgeons.checked_mul(p.days).is_none()
        || p.availability
            .iter()
            .any(|row| row.len() != p.days || !row.iter().copied().all(nonnegative))
        || p.deployment_costs
            .iter()
            .any(|row| row.len() != surgeons || !row.iter().copied().all(nonnegative))
    {
        return Err("invalid surgeon availability or deployment costs".into());
    }
    for r in &p.rooms {
        if r.hospital >= p.deployment_costs.len()
            || r.day >= p.days
            || ![
                r.regular_time,
                r.max_overtime,
                r.opening_cost,
                r.overtime_cost,
            ]
            .into_iter()
            .all(nonnegative)
            || !(r.regular_time + r.max_overtime).is_finite()
        {
            return Err("invalid operating-room session".into());
        }
    }
    for patient in &p.patients {
        if ![patient.preparation, patient.cleaning, patient.reward]
            .into_iter()
            .all(nonnegative)
            || patient.durations.len() != surgeons
            || patient.durations.iter().flatten().any(|&d| {
                !d.is_finite()
                    || d <= 0.0
                    || !(d + patient.preparation + patient.cleaning).is_finite()
            })
            || patient.eligible_rooms.iter().any(|&r| r >= p.rooms.len())
        {
            return Err("invalid patient timing, reward or eligibility".into());
        }
    }
    Ok(())
}

fn no_overlap(intervals: &mut [(f64, f64)]) -> bool {
    intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    intervals
        .windows(2)
        .all(|pair| pair[0].1 <= pair[1].0 + EPS)
}

pub fn check(p: &Problem, s: &Solution) -> Result<f64, String> {
    validate(p)?;
    if s.cases.len() != p.patients.len() {
        return Err("every patient must have an assignment or a deferral".into());
    }
    let mut rooms = vec![Vec::new(); p.rooms.len()];
    let mut surgeons = vec![(None, 0.0, Vec::new()); p.availability.len() * p.days];
    let mut objective = 0.0;
    for (j, (patient, case)) in p.patients.iter().zip(&s.cases).enumerate() {
        let Some(case) = case else {
            if patient.mandatory {
                return Err(format!("mandatory patient {j} was deferred"));
            }
            continue;
        };
        let r = p.rooms.get(case.room).ok_or("unknown room session")?;
        let duration = patient
            .durations
            .get(case.surgeon)
            .copied()
            .flatten()
            .ok_or("unqualified surgeon")?;
        if !patient.eligible_rooms.contains(&case.room) || r.day > patient.due_day {
            return Err(format!("room or day ineligible for patient {j}"));
        }
        let entry = case.incision - patient.preparation;
        let finish = case.incision + duration;
        let exit = finish + patient.cleaning;
        if !case.incision.is_finite()
            || entry < -EPS
            || exit > r.regular_time + r.max_overtime + EPS
        {
            return Err(format!("invalid room timing for patient {j}"));
        }
        rooms[case.room].push((entry, exit));
        let (hospital, load, intervals) = &mut surgeons[case.surgeon * p.days + r.day];
        if hospital
            .replace(r.hospital)
            .is_some_and(|previous| previous != r.hospital)
        {
            return Err("surgeon deployed to multiple hospitals that day".into());
        }
        *load += duration + (1.0 - p.alpha) * (patient.preparation + patient.cleaning);
        intervals.push((case.incision, finish));
        if !patient.mandatory {
            objective -= patient.reward;
        }
    }
    for (r, intervals) in p.rooms.iter().zip(&mut rooms) {
        if !no_overlap(intervals) {
            return Err("overlapping procedures in a room".into());
        }
        if let Some(&(_, finish)) = intervals.last() {
            objective += r.opening_cost + (finish - r.regular_time).max(0.0) * r.overtime_cost;
        }
    }
    for (i, (hospital, load, intervals)) in surgeons.iter_mut().enumerate() {
        let Some(hospital) = *hospital else { continue };
        let surgeon = i / p.days;
        let available = p.availability[surgeon][i % p.days];
        if !no_overlap(intervals) {
            return Err("overlapping procedures for a surgeon".into());
        }
        let span = intervals.last().unwrap().1 - intervals[0].0;
        if *load > available + EPS || span > available + EPS {
            return Err("surgeon availability exceeded".into());
        }
        objective += p.deployment_costs[hospital][surgeon];
    }
    objective
        .is_finite()
        .then_some(objective)
        .ok_or_else(|| "nonfinite surgery cost".into())
}

#[derive(Clone, Copy)]
struct OptionData {
    room: usize,
    surgeon: usize,
    duration: f64,
    load: f64,
}

fn options(p: &Problem) -> Vec<Vec<OptionData>> {
    p.patients
        .iter()
        .map(|patient| {
            let mut choices = Vec::new();
            for &room in &patient.eligible_rooms {
                let r = &p.rooms[room];
                if r.day > patient.due_day {
                    continue;
                }
                for (surgeon, duration) in patient.durations.iter().enumerate() {
                    if let Some(duration) = *duration {
                        let load =
                            duration + (1.0 - p.alpha) * (patient.preparation + patient.cleaning);
                        if load <= p.availability[surgeon][r.day] + EPS
                            && patient.preparation + duration + patient.cleaning
                                <= r.regular_time + r.max_overtime + EPS
                        {
                            choices.push(OptionData {
                                room,
                                surgeon,
                                duration,
                                load,
                            });
                        }
                    }
                }
            }
            choices
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct Deployment {
    hospital: Option<usize>,
    load: f64,
    first: f64,
    last: f64,
}

struct Calendar {
    room_ends: Vec<Option<f64>>,
    deployments: Vec<Deployment>,
}

impl Calendar {
    fn new(p: &Problem) -> Self {
        Self {
            room_ends: vec![None; p.rooms.len()],
            deployments: vec![Deployment::default(); p.availability.len() * p.days],
        }
    }

    fn placement(&self, p: &Problem, j: usize, option: OptionData) -> Option<(Case, f64)> {
        let patient = &p.patients[j];
        let r = &p.rooms[option.room];
        let deployment = self.deployments[option.surgeon * p.days + r.day];
        let available = p.availability[option.surgeon][r.day];
        if deployment.hospital.is_some_and(|h| h != r.hospital)
            || deployment.load + option.load > available + EPS
        {
            return None;
        }
        let room_end = self.room_ends[option.room];
        let incision = (room_end.unwrap_or_default() + patient.preparation).max(deployment.last);
        let finish = incision + option.duration;
        let exit = finish + patient.cleaning;
        let first = deployment.hospital.map_or(incision, |_| deployment.first);
        if exit > r.regular_time + r.max_overtime + EPS || finish - first > available + EPS {
            return None;
        }
        let overtime = (exit - r.regular_time).max(0.0)
            - (room_end.unwrap_or_default() - r.regular_time).max(0.0);
        let cost = overtime * r.overtime_cost
            + room_end.map_or(r.opening_cost, |_| 0.0)
            + deployment
                .hospital
                .map_or(p.deployment_costs[r.hospital][option.surgeon], |_| 0.0);
        Some((
            Case {
                room: option.room,
                surgeon: option.surgeon,
                incision,
            },
            cost,
        ))
    }

    fn add(&mut self, p: &Problem, j: usize, case: &Case, option: OptionData) {
        let room = &p.rooms[case.room];
        let finish = case.incision + option.duration;
        self.room_ends[case.room] = Some(finish + p.patients[j].cleaning);
        let deployment = &mut self.deployments[case.surgeon * p.days + room.day];
        if deployment.hospital.is_none() {
            deployment.hospital = Some(room.hospital);
            deployment.first = case.incision;
        }
        deployment.last = finish;
        deployment.load += option.load;
    }
}

type OptionRef = (usize, usize);

struct Dependencies {
    rooms: Vec<Vec<OptionRef>>,
    deployments: Vec<Vec<OptionRef>>,
}

impl Dependencies {
    fn new(p: &Problem, choices: &[Vec<OptionData>]) -> Self {
        let mut index = Self {
            rooms: vec![Vec::new(); p.rooms.len()],
            deployments: vec![Vec::new(); p.availability.len() * p.days],
        };
        for (patient, row) in choices.iter().enumerate() {
            if !p.patients[patient].mandatory {
                continue;
            }
            for (i, option) in row.iter().enumerate() {
                index.rooms[option.room].push((patient, i));
                let day = p.rooms[option.room].day;
                index.deployments[option.surgeon * p.days + day].push((patient, i));
            }
        }
        index
    }
}

struct Availability {
    counts: Vec<usize>,
    valid: Vec<Vec<bool>>,
    pending: Vec<bool>,
}

impl Availability {
    fn new(p: &Problem, cal: &Calendar, choices: &[Vec<OptionData>]) -> Self {
        let pending: Vec<_> = p.patients.iter().map(|patient| patient.mandatory).collect();
        let valid: Vec<Vec<bool>> = choices
            .iter()
            .enumerate()
            .map(|(j, row)| {
                if pending[j] {
                    row.iter()
                        .map(|&o| cal.placement(p, j, o).is_some())
                        .collect()
                } else {
                    Vec::new()
                }
            })
            .collect();
        let counts = valid
            .iter()
            .map(|row| row.iter().filter(|&&x| x).count())
            .collect();
        Self {
            counts,
            valid,
            pending,
        }
    }

    fn refresh(
        &mut self,
        p: &Problem,
        cal: &Calendar,
        choices: &[Vec<OptionData>],
        index: &Dependencies,
        placed: usize,
        case: &Case,
    ) {
        self.pending[placed] = false;
        let day = p.rooms[case.room].day;
        let deployment = case.surgeon * p.days + day;
        let mut update = |&(j, i): &OptionRef| {
            if self.pending[j] {
                let valid = cal.placement(p, j, choices[j][i]).is_some();
                let old = &mut self.valid[j][i];
                self.counts[j] = self.counts[j] + usize::from(valid) - usize::from(*old);
                *old = valid;
            }
        };
        index.rooms[case.room].iter().for_each(&mut update);
        index.deployments[deployment]
            .iter()
            .filter(|&&(j, i)| choices[j][i].room != case.room)
            .for_each(update);
    }
}

fn random(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*state >> 32) as f64 / f64::from(u32::MAX)
}

fn place(
    p: &Problem,
    cal: &mut Calendar,
    choices: &[OptionData],
    j: usize,
    attempt: usize,
    state: &mut u64,
) -> Option<Case> {
    let mut best = None;
    for &option in choices {
        if let Some((case, cost)) = cal.placement(p, j, option) {
            if !p.patients[j].mandatory && cost >= p.patients[j].reward {
                continue;
            }
            let room = &p.rooms[case.room];
            let noise = if attempt == 0 {
                0.0
            } else {
                ((attempt % 5 + 1) as f64) * 180.0
            };
            let score = if p.patients[j].mandatory {
                match attempt % 8 {
                    0 => cost + (case.incision + option.duration) * 0.25,
                    1 | 2 => cost * 0.02 + (case.incision + option.duration) * 2.0,
                    3 | 4 => cost * 0.15 + (case.incision + option.duration) * 2.5,
                    5 => {
                        cost * 0.1 + (case.incision + option.duration) * 1.5
                            - room.day as f64 * 50.0
                    }
                    6 => {
                        cost * 0.05
                            + (case.incision + option.duration) * 2.0
                            + room.day as f64 * 35.0
                    }
                    _ => cost + (case.incision + option.duration) * 2.0,
                }
            } else {
                cost + (case.incision + option.duration) * 0.25
            } + if attempt.is_multiple_of(8) {
                noise * random(state)
            } else {
                noise * random(state) * 0.25
            };
            if best.as_ref().is_none_or(|(value, _, _)| score < *value) {
                best = Some((score, case, option));
            }
        }
    }
    best.map(|(_, case, option)| {
        cal.add(p, j, &case, option);
        case
    })
}

pub fn solve(
    p: &Problem,
    start: Option<&Solution>,
    budget: &mut Budget,
) -> Result<Option<Solution>, String> {
    validate(p)?;
    let mut best = start
        .map(|s| check(p, s).map(|cost| (cost, s.clone())))
        .transpose()?;
    let choices = options(p);
    if p.patients
        .iter()
        .zip(&choices)
        .any(|(patient, choices)| patient.mandatory && choices.is_empty())
    {
        return Ok(None);
    }
    let use_index = p
        .patients
        .iter()
        .filter(|patient| patient.mandatory)
        .take(8)
        .count()
        == 8;
    let dependencies = use_index.then(|| Dependencies::new(p, &choices));
    let mut state = budget.seed();
    for attempt in 0usize..4096 {
        if !budget.tick() {
            break;
        }
        let mut calendar = Calendar::new(p);
        let mut solution = Solution {
            cases: vec![None; p.patients.len()],
        };
        let mut order: Vec<_> = p
            .patients
            .iter()
            .enumerate()
            .map(|(j, patient)| {
                let longest_fastest = choices[j]
                    .iter()
                    .map(|c| c.duration)
                    .reduce(f64::min)
                    .unwrap_or_default();
                let scarcity = (choices[j].len() as f64 + 1.0).ln();
                let priority = if patient.mandatory {
                    let jitter = if attempt == 0 {
                        0.0
                    } else {
                        random(&mut state) * (attempt % 5 + 1) as f64
                    };
                    2.0 * patient.due_day as f64 + scarcity - longest_fastest / 200.0 + jitter
                } else {
                    -patient.reward * (1.0 + (attempt != 0) as u8 as f64 * random(&mut state) * 0.3)
                };
                (!patient.mandatory, priority, j)
            })
            .collect();
        order.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut feasible = true;
        if !attempt.is_multiple_of(8) {
            let mut remaining: Vec<_> = order.iter().filter(|x| !x.0).map(|x| (x.1, x.2)).collect();
            let mut availability = dependencies
                .as_ref()
                .map(|_| Availability::new(p, &calendar, &choices));
            while !remaining.is_empty() {
                let (i, available, _) = remaining
                    .iter()
                    .enumerate()
                    .map(|(i, &(priority, j))| {
                        let available = availability.as_ref().map_or_else(
                            || {
                                choices[j]
                                    .iter()
                                    .filter(|&&option| calendar.placement(p, j, option).is_some())
                                    .count()
                            },
                            |cache| cache.counts[j],
                        );
                        (i, available, priority)
                    })
                    .min_by(|a, b| a.1.cmp(&b.1).then(a.2.total_cmp(&b.2)))
                    .unwrap();
                if available == 0 {
                    feasible = false;
                    break;
                }
                let (_, j) = remaining.swap_remove(i);
                let case = place(p, &mut calendar, &choices[j], j, attempt, &mut state);
                if let (Some(cache), Some(index), Some(case)) =
                    (&mut availability, &dependencies, &case)
                {
                    if !remaining.is_empty() {
                        cache.refresh(p, &calendar, &choices, index, j, case);
                    }
                }
                solution.cases[j] = case;
            }
        }
        if feasible {
            for (optional, _, j) in order {
                if optional || attempt.is_multiple_of(8) {
                    solution.cases[j] =
                        place(p, &mut calendar, &choices[j], j, attempt, &mut state);
                    if !optional && solution.cases[j].is_none() {
                        feasible = false;
                        break;
                    }
                }
            }
        }
        if feasible {
            let cost = check(p, &solution)?;
            if best.as_ref().is_none_or(|(value, _)| cost < *value) {
                best = Some((cost, solution));
                budget.record(cost);
            }
            if budget.construct_only() {
                break;
            }
        }
        #[cfg(feature = "surgery-search")]
        if p.patients.len() <= 10
            && attempt == 15
            && !budget.construct_only()
            && search::improve(p, &choices, &mut best, budget)
        {
            break;
        }
    }
    #[cfg(feature = "surgery-search")]
    if p.patients.len() > 10 && !budget.construct_only() {
        search::improve(p, &choices, &mut best, budget);
    }
    Ok(best.map(|(_, solution)| solution))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room() -> Room {
        Room {
            hospital: 0,
            day: 0,
            regular_time: 8.0,
            max_overtime: 5.0,
            opening_cost: 2.0,
            overtime_cost: 1.0,
        }
    }

    fn setup() -> Problem {
        let patient = Patient {
            mandatory: true,
            due_day: 0,
            preparation: 1.0,
            cleaning: 1.0,
            reward: 5.0,
            durations: vec![Some(3.0)],
            eligible_rooms: vec![0, 1],
        };
        Problem {
            rooms: vec![room(), room()],
            days: 1,
            availability: vec![vec![9.0]],
            deployment_costs: vec![vec![1.0]],
            alpha: 0.5,
            patients: vec![
                patient.clone(),
                Patient {
                    mandatory: false,
                    ..patient
                },
            ],
        }
    }

    #[test]
    fn rewards_and_loading_are_recomputed() {
        let p = setup();
        let s = solve(&p, None, &mut Budget::new(1.0, 20, 7))
            .unwrap()
            .unwrap();
        assert_eq!(check(&p, &s).unwrap(), 0.0);
        assert!(check(
            &p,
            &Solution {
                cases: vec![None, None]
            }
        )
        .is_err());
    }

    #[test]
    fn catches_room_and_surgeon_conflicts() {
        let mut p = setup();
        let mut s = Solution {
            cases: vec![
                Some(Case {
                    room: 0,
                    surgeon: 0,
                    incision: 1.0,
                }),
                Some(Case {
                    room: 0,
                    surgeon: 0,
                    incision: 4.0,
                }),
            ],
        };
        assert!(check(&p, &s).is_err());
        s.cases[1] = Some(Case {
            room: 1,
            surgeon: 0,
            incision: 3.0,
        });
        assert!(check(&p, &s).is_err());
        s.cases[1] = Some(Case {
            room: 1,
            surgeon: 0,
            incision: 9.0,
        });
        assert!(check(&p, &s).is_err());
        p.availability[0][0] = 12.0;
        assert!(check(&p, &s).is_ok());
    }
    #[test]
    fn option_counts_track_room_and_surgeon_day_changes() {
        let mut p = setup();
        p.rooms[1].hospital = 1;
        p.deployment_costs.push(vec![2.]);
        p.patients
            .extend((0..3).map(|_| p.patients[0].clone()).collect::<Vec<_>>());
        p.patients[2].durations[0] = Some(5.0);
        p.patients[3].cleaning = 3.0;
        let choices = options(&p);
        let dependencies = Dependencies::new(&p, &choices);
        let mut calendar = Calendar::new(&p);
        let mut availability = Availability::new(&p, &calendar, &choices);
        for j in [0, 3, 4] {
            if let Some(case) = place(&p, &mut calendar, &choices[j], j, 1, &mut 7) {
                availability.refresh(&p, &calendar, &choices, &dependencies, j, &case);
                for (patient, options) in choices.iter().enumerate() {
                    if availability.pending[patient] {
                        let count = options
                            .iter()
                            .filter(|&&o| calendar.placement(&p, patient, o).is_some())
                            .count();
                        assert_eq!(availability.counts[patient], count);
                    }
                }
            }
        }
    }
}
