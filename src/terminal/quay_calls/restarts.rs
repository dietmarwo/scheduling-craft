use super::*;

const SHARE: u64 = 8;
const MIN_RESTART_WORK: u64 = 4_096;
const ATTEMPTS: usize = 4;
const REBUILDS_PER_START: usize = 96;
const REPLAY_WORK: u64 = 120_000;

pub(super) fn stagnation(ships: usize) -> usize {
    64 + 2 * ships
}

fn same_routes(a: &Solution, b: &Solution) -> bool {
    a.routes.iter().zip(&b.routes).all(|(a, b)| {
        a.speeds == b.speeds
            && a.visits
                .iter()
                .zip(&b.visits)
                .all(|(a, b)| a.position == b.position && a.start == b.start)
    })
}

pub(super) fn run(
    problem: &Problem,
    incumbent: Option<&(f64, Solution)>,
    budget: &mut Budget,
) -> Option<(f64, Solution)> {
    let calls = problem
        .ships
        .iter()
        .map(|ship| ship.calls.len() as u64)
        .sum::<u64>();
    let work = ((calls + 1) * ATTEMPTS as u64).max(MIN_RESTART_WORK);
    if !budget.share_fits(work, SHARE, SHARE) {
        return None;
    }
    budget.within_share(SHARE, |budget| {
        let mut state = budget.seed() ^ 0x589965cc75374cc3;
        let mut starts = Vec::<(f64, Solution)>::new();
        for attempt in 0..ATTEMPTS {
            if !budget.tick() {
                break;
            }
            let Some(candidate) = construct_start(problem, attempt, &mut state, budget) else {
                continue;
            };
            if let Ok(score) = check(problem, &candidate) {
                if incumbent.is_none_or(|(_, s)| !same_routes(s, &candidate))
                    && starts.iter().all(|(_, s)| !same_routes(s, &candidate))
                {
                    starts.push((score, candidate));
                }
            }
        }
        starts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut best: Option<(f64, Solution)> = None;
        for (index, start) in starts.into_iter().take(2).enumerate() {
            let candidate = budget.within_share(2 - index as u64, |budget| {
                let refined = descend(problem, start, &mut state, budget);
                search::polish_start(problem, refined, budget)
            });
            if best.as_ref().is_none_or(|(score, _)| candidate.0 < *score) {
                best = Some(candidate);
            }
        }
        best.filter(|(score, _)| incumbent.is_none_or(|(value, _)| *score < *value - 1e-7))
            .inspect(|(score, _)| budget.record(*score))
    })
}

fn construct_start(
    problem: &Problem,
    attempt: usize,
    state: &mut u64,
    budget: &mut Budget,
) -> Option<Solution> {
    let order = problem
        .ships
        .iter()
        .enumerate()
        .map(|(i, ship)| {
            let first = ship.calls[0];
            let noise = (random(state) % 650) as f64 / 10.;
            let priority = match attempt {
                0 => first.expected_finish - first.minimum_handling,
                1 => -ship.length,
                2 => -first.earliest,
                _ => first.earliest + noise,
            };
            (priority, i)
        })
        .collect();
    construct(
        problem,
        vec![Route::default(); problem.ships.len()],
        fixed_occupancy(problem),
        order,
        attempt == 2,
        BeamPolicy {
            width: [4, 5, 2, 3][attempt],
            sailing_bias: [1., -0.25, 2., -1.][attempt],
        },
        budget,
    )
}

// Retain the cold portfolio trajectory when it fits after the primary search.
pub(super) fn replay(
    problem: &Problem,
    incumbent: &mut Option<(f64, Solution)>,
    budget: &mut Budget,
) {
    if !budget.share_fits(REPLAY_WORK, SHARE, SHARE) {
        return;
    }
    let alternative = budget.within_share(SHARE, |budget| {
        let start_moves = budget.moves();
        let mut best: Option<(f64, Solution)> = None;
        let mut state = budget.seed();
        let mut iteration = 0;
        let mut last_improvement = 0;
        let mut adaptation = 0;
        while iteration - last_improvement < stagnation_window(problem.ships.len())
            && budget.moves() - start_moves < REPLAY_WORK
            && budget.tick()
        {
            let candidate = if (2..2 + ATTEMPTS).contains(&iteration) {
                construct_start(problem, iteration - 2, &mut state, budget)
            } else {
                rebuild(
                    problem,
                    best.as_ref().map(|(_, solution)| solution),
                    iteration,
                    adaptation,
                    &mut state,
                    budget,
                )
            };
            if let Some((score, candidate)) = candidate
                .and_then(|candidate| {
                    check(problem, &candidate)
                        .ok()
                        .map(|score| (score, candidate))
                })
                .filter(|(score, _)| {
                    best.as_ref()
                        .is_none_or(|(value, _)| *score < *value - 1e-7)
                })
            {
                best = Some((score, candidate));
                adaptation = 0;
                last_improvement = iteration;
                if score == 0. {
                    break;
                }
            } else {
                adaptation = (adaptation + 1).min(10);
            }
            iteration += 1;
        }
        best
    });
    if let Some((score, solution)) = alternative {
        if incumbent
            .as_ref()
            .is_none_or(|(best, _)| score < *best - 1e-7)
        {
            budget.record(score);
            *incumbent = Some((score, solution));
        }
    }
}

fn descend(
    problem: &Problem,
    mut best: (f64, Solution),
    state: &mut u64,
    budget: &mut Budget,
) -> (f64, Solution) {
    let mut adaptation = 0;
    for iteration in 2..2 + REBUILDS_PER_START {
        if best.0 == 0. || !budget.tick() {
            break;
        }
        let candidate = rebuild(problem, Some(&best.1), iteration, adaptation, state, budget);
        if let Some(candidate) = candidate {
            if let Ok(score) = check(problem, &candidate) {
                if score < best.0 - 1e-7 {
                    best = (score, candidate);
                    adaptation = 0;
                    continue;
                }
            }
        }
        adaptation = (adaptation + 1).min(10);
    }
    best
}
